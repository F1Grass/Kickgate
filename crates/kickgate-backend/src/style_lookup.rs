//! Looks up an artist's style on Deezer (free, open, no account needed, and
//! not Spotify, so it does not use up Spotify's request limit):
//! - genres: from the artist's albums (Rock, Metal, Classical, ...)
//! - similar artists: Deezer's own "related artists" list
//!
//! Answers are kept on this computer (artist-styles.json), so each artist is
//! looked up once. Artists Deezer doesn't know are asked again after a month.
//! Deezer allows about 50 requests per 5 seconds; Kickgate stays below that.

use crate::Ctx;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};

use crate::radio_build::norm;
use crate::storage;

const USER_AGENT: &str = concat!("Kickgate/", env!("CARGO_PKG_VERSION"), " ( https://github.com/F1Grass/Kickgate )");
/// Ask again about artists Deezer didn't know after this long.
const RETRY_UNKNOWN_S: u64 = 30 * 86_400;
/// Genres rarely change, but refresh them twice a year.
const REFRESH_S: u64 = 180 * 86_400;
/// At most this many artists remembered.
const MAX_CACHED: usize = 6000;

#[derive(Serialize, Deserialize, Clone, Default)]
struct ArtistStyle {
    #[serde(default)]
    deezer_id: Option<u64>,
    #[serde(default)]
    genres: Vec<u32>,
    /// similar artists (simplified names); None = not asked yet
    #[serde(default)]
    related: Option<Vec<String>>,
    at: u64,
}

impl ArtistStyle {
    fn fresh(&self, now: u64) -> bool {
        let age = now.saturating_sub(self.at);
        if self.genres.is_empty() { age < RETRY_UNKNOWN_S } else { age < REFRESH_S }
    }
}

#[derive(Default)]
struct Cache {
    loaded: bool,
    dirty: bool,
    map: HashMap<String, ArtistStyle>,
}

fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn file(app: &Ctx) -> PathBuf {
    app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from(".")).join("artist-styles.json")
}

fn ensure_loaded(app: &Ctx) {
    let mut c = cache().lock().unwrap();
    if !c.loaded {
        c.loaded = true;
        if let Some(map) = std::fs::read_to_string(file(app)).ok().and_then(|s| serde_json::from_str(&s).ok()) {
            c.map = map;
        }
    }
}

fn save(app: &Ctx) {
    let json = {
        let mut c = cache().lock().unwrap();
        if !c.dirty {
            return;
        }
        c.dirty = false;
        if c.map.len() > MAX_CACHED {
            // forget the oldest answers
            let mut by_age: Vec<(u64, String)> = c.map.iter().map(|(k, v)| (v.at, k.clone())).collect();
            by_age.sort();
            let extra = c.map.len() - MAX_CACHED;
            by_age.into_iter().take(extra).for_each(|(_, k)| {
                c.map.remove(&k);
            });
        }
        serde_json::to_string(&c.map)
    };
    if let Ok(json) = json {
        let path = file(app);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

fn cached(name: &str) -> Option<ArtistStyle> {
    cache().lock().unwrap().map.get(name).cloned()
}

fn store(name: String, style: ArtistStyle) {
    let mut c = cache().lock().unwrap();
    c.map.insert(name, style);
    c.dirty = true;
}

/// Genres already known on this computer, without asking Deezer.
pub fn known_genres(app: &Ctx, artist_name: &str) -> Option<Vec<u32>> {
    ensure_loaded(app);
    cached(&norm(artist_name)).map(|s| s.genres).filter(|g| !g.is_empty())
}

// ---------- talking to Deezer ----------

fn client() -> reqwest::Client {
    reqwest::Client::builder().user_agent(USER_AGENT).timeout(Duration::from_secs(10)).build().unwrap_or_default()
}

/// Waits so that requests start at most ~8 per second (Deezer allows 10).
async fn pace() {
    static NEXT: OnceLock<Mutex<Instant>> = OnceLock::new();
    let wait = {
        let mut next = NEXT.get_or_init(|| Mutex::new(Instant::now())).lock().unwrap();
        let now = Instant::now();
        let start = (*next).max(now);
        *next = start + Duration::from_millis(125);
        start - now
    };
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
}

async fn get(client: &reqwest::Client, url: &str, query: &[(&str, &str)]) -> Option<serde_json::Value> {
    pace().await;
    let r = client.get(url).query(query).send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    let v: serde_json::Value = r.json().await.ok()?;
    // Deezer answers errors (like "quota exceeded") with 200 and an "error" field
    if v.get("error").is_some() {
        eprintln!("[style] Deezer: {}", v["error"]);
        return None;
    }
    Some(v)
}

/// Finds the artist on Deezer and reads the genres of up to two of their albums.
/// None when Deezer could not be asked (network problem); an empty style when
/// Deezer doesn't know the artist.
async fn fetch_genres(client: &reqwest::Client, name: &str) -> Option<ArtistStyle> {
    let wanted = norm(name);
    let q = format!("artist:\"{}\"", name.replace('"', ""));
    let v = get(client, "https://api.deezer.com/search", &[("q", q.as_str()), ("limit", "10")]).await?;
    let mut style = ArtistStyle { at: storage::now(), ..Default::default() };
    let mut albums: Vec<u64> = Vec::new();
    for t in v["data"].as_array().into_iter().flatten() {
        let artist = &t["artist"];
        if norm(artist["name"].as_str().unwrap_or("")) != wanted {
            continue;
        }
        if style.deezer_id.is_none() {
            style.deezer_id = artist["id"].as_u64();
        }
        if let Some(id) = t["album"]["id"].as_u64() {
            if !albums.contains(&id) && albums.len() < 2 {
                albums.push(id);
            }
        }
    }
    for id in albums {
        let Some(a) = get(client, &format!("https://api.deezer.com/album/{id}"), &[]).await else { continue };
        let mut add = |g: Option<u64>| {
            if let Some(g) = g.filter(|g| *g > 0).map(|g| g as u32) {
                if !style.genres.contains(&g) {
                    style.genres.push(g);
                }
            }
        };
        add(a["genre_id"].as_u64());
        for g in a["genres"]["data"].as_array().into_iter().flatten() {
            add(g["id"].as_u64());
        }
    }
    Some(style)
}

async fn fetch_related(client: &reqwest::Client, deezer_id: u64) -> Option<Vec<String>> {
    let v = get(client, &format!("https://api.deezer.com/artist/{deezer_id}/related"), &[("limit", "50")]).await?;
    Some(v["data"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).map(norm).filter(|n| !n.is_empty()).collect())
}

async fn style_of(app: &Ctx, client: &reqwest::Client, name: &str, with_related: bool) -> Option<ArtistStyle> {
    let key = norm(name);
    if key.is_empty() {
        return None;
    }
    ensure_loaded(app);
    let now = storage::now();
    let mut style = match cached(&key) {
        Some(s) if s.fresh(now) => s,
        _ => {
            let s = fetch_genres(client, name).await?;
            store(key.clone(), s.clone());
            s
        }
    };
    if with_related && style.related.is_none() {
        if let Some(id) = style.deezer_id {
            if let Some(rel) = fetch_related(client, id).await {
                style.related = Some(rel);
                store(key, style.clone());
            }
        }
    }
    Some(style)
}

/// The style a radio starts from: the seed artist's genres and similar artists.
pub struct SeedStyle {
    pub genres: Vec<u32>,
    pub related: HashSet<String>,
}

pub async fn seed_style(app: &Ctx, artist_name: &str) -> SeedStyle {
    let s = style_of(app, &client(), artist_name, true).await.unwrap_or_default();
    save(app);
    SeedStyle { genres: s.genres, related: s.related.unwrap_or_default().into_iter().collect() }
}

/// Genres for many artists (by name), best-first: cached ones at once, the rest
/// from Deezer until `budget` runs out. Returns simplified name -> genres for the
/// artists whose genres are known.
pub async fn genres_for(app: &Ctx, names: Vec<String>, max_lookups: usize, budget: Duration) -> HashMap<String, Vec<u32>> {
    ensure_loaded(app);
    let now = storage::now();
    let mut out = HashMap::new();
    let mut todo = Vec::new();
    let mut seen = HashSet::new();
    for name in names {
        let key = norm(&name);
        if key.is_empty() || !seen.insert(key.clone()) {
            continue;
        }
        match cached(&key) {
            Some(s) if s.fresh(now) => {
                if !s.genres.is_empty() {
                    out.insert(key, s.genres);
                }
            }
            _ => todo.push(name),
        }
    }
    todo.truncate(max_lookups);
    if !todo.is_empty() {
        let client = client();
        let deadline = Instant::now() + budget;
        let found: Vec<(String, Vec<u32>)> = stream::iter(todo)
            .map(|name| {
                let client = client.clone();
                async move {
                    if Instant::now() >= deadline {
                        return None;
                    }
                    let s = tokio::time::timeout(deadline.saturating_duration_since(Instant::now()), style_of(app, &client, &name, false)).await.ok()??;
                    Some((norm(&name), s.genres))
                }
            })
            .buffer_unordered(3)
            .filter_map(|x| async move { x })
            .collect()
            .await;
        let n = found.len();
        for (k, g) in found {
            if !g.is_empty() {
                out.insert(k, g);
            }
        }
        save(app);
        eprintln!("[style] asked Deezer about {n} new artists");
    }
    out
}

/// Deezer's most played songs of an artist (found by name): what the artist is
/// known for. Used by Flow to fill a style from artists who really play it.
pub async fn artist_top_songs(name: &str, n: usize) -> Vec<crate::listenbrainz::LbSong> {
    #[derive(Deserialize)]
    struct List<T> {
        #[serde(default = "Vec::new")]
        data: Vec<T>,
    }
    #[derive(Deserialize)]
    struct DzArtist {
        id: u64,
        #[serde(default)]
        name: String,
    }
    #[derive(Deserialize)]
    struct DzTrack {
        #[serde(default)]
        title: String,
        artist: Option<DzArtist>,
    }
    let c = client();
    let Ok(r) = c.get("https://api.deezer.com/search/artist").query(&[("q", name), ("limit", "1")]).send().await else { return vec![] };
    let Ok(found) = r.json::<List<DzArtist>>().await else { return vec![] };
    let Some(artist) = found.data.into_iter().next() else { return vec![] };
    let Ok(r) = c.get(format!("https://api.deezer.com/artist/{}/top", artist.id)).query(&[("limit", n.to_string())]).send().await else { return vec![] };
    let Ok(top) = r.json::<List<DzTrack>>().await else { return vec![] };
    top.data
        .into_iter()
        .filter(|t| !t.title.is_empty())
        .map(|t| crate::listenbrainz::LbSong { title: t.title, artist: t.artist.map(|a| a.name).filter(|n| !n.is_empty()).unwrap_or_else(|| artist.name.clone()) })
        .collect()
}
