//! Genres: the full list for Flow's style picker, and the genre of a song.
//!
//! Spotify no longer tells new apps an artist's genres, so Kickgate asks open sources:
//! - MusicBrainz (open data): the full list of genres (about 2000, down to niche
//!   subgenres) and the style tags listeners gave each artist
//! - Deezer (free): the album's genre, when MusicBrainz knows nothing
//!
//! Answers are kept in the app's data folder, so each artist is looked up once.

use crate::Ctx;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use kickgate_core::flow::builtin_genres;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

const USER_AGENT: &str = concat!("Kickgate/", env!("CARGO_PKG_VERSION"), " ( https://github.com/F1Grass/Kickgate )");
/// Download MusicBrainz's genre list again after this long.
const LIST_MAX_AGE_S: u64 = 30 * 86_400;
/// Ask again about artists nobody knew after this long.
const RETRY_UNKNOWN_S: u64 = 14 * 86_400;

fn data_file(app: &Ctx, name: &str) -> PathBuf {
    app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from(".")).join(name)
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn write_json<T: Serialize>(path: PathBuf, value: &T) {
    if let Ok(json) = serde_json::to_string(value) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

pub(crate) fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().user_agent(USER_AGENT).timeout(Duration::from_secs(20)).build().map_err(|e| e.to_string())
}

/// MusicBrainz allows one request per second.
async fn musicbrainz_turn() {
    static LAST: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    let mut last = LAST.get_or_init(|| Mutex::new(None)).lock().await;
    if let Some(t) = *last {
        let wait = Duration::from_millis(1100).saturating_sub(t.elapsed());
        tokio::time::sleep(wait).await;
    }
    *last = Some(Instant::now());
}

// ---------- the full genre list ----------

#[derive(Serialize, Deserialize, Default)]
struct SavedList {
    at: u64,
    genres: Vec<String>,
}

fn list_cache() -> &'static Mutex<Option<Vec<String>>> {
    static L: OnceLock<Mutex<Option<Vec<String>>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(None))
}

/// Every genre MusicBrainz knows, one per line.
async fn download_list() -> Result<Vec<String>, String> {
    musicbrainz_turn().await;
    let res = client()?
        .get("https://musicbrainz.org/ws/2/genre/all")
        .query(&[("fmt", "txt")])
        .send()
        .await
        .map_err(|e| format!("MusicBrainz is not reachable: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("MusicBrainz said {}", res.status()));
    }
    let text = res.text().await.map_err(|e| e.to_string())?;
    let list: Vec<String> = text.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty() && l.len() < 60).collect();
    if list.len() < 100 {
        return Err("MusicBrainz sent an unexpected genre list".into());
    }
    Ok(list)
}

/// All genres for the style picker: Kickgate's own list plus MusicBrainz's
/// (downloaded once a month), sorted A to Z.
pub(crate) async fn all_genres(app: &Ctx) -> Vec<String> {
    let mut cache = list_cache().lock().await;
    if let Some(list) = cache.as_ref() {
        return list.clone();
    }
    let file = data_file(app, "genres-all.json");
    let saved: SavedList = std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut downloaded = saved.genres.clone();
    if saved.genres.is_empty() || now().saturating_sub(saved.at) > LIST_MAX_AGE_S {
        match download_list().await {
            Ok(list) => {
                write_json(file, &SavedList { at: now(), genres: list.clone() });
                downloaded = list;
            }
            Err(e) => eprintln!("[genres] {e}; using Kickgate's own list"),
        }
    }
    let mut set: HashSet<String> = builtin_genres().into_iter().map(String::from).collect();
    set.extend(downloaded);
    let mut list: Vec<String> = set.into_iter().collect();
    list.sort();
    *cache = Some(list.clone());
    list
}

/// The style picker's genre list.
pub async fn genre_list(app: Ctx) -> Vec<String> {
    all_genres(&app).await
}

// ---------- the genre of a song ----------

#[derive(Serialize, Deserialize, Clone)]
struct Known {
    genres: Vec<String>,
    at: u64,
}

fn artist_cache() -> &'static Mutex<Option<HashMap<String, Known>>> {
    static C: OnceLock<Mutex<Option<HashMap<String, Known>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

/// The artist's most-voted MusicBrainz tags that are real genres (not "seen live").
async fn musicbrainz_genres(name: &str, genres: &HashSet<String>) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Search {
        #[serde(default)]
        artists: Vec<MbArtist>,
    }
    #[derive(Deserialize)]
    struct MbArtist {
        #[serde(default)]
        name: String,
        #[serde(default)]
        tags: Vec<Tag>,
    }
    #[derive(Deserialize)]
    struct Tag {
        name: String,
        #[serde(default)]
        count: i64,
    }
    let clean: String = name.chars().filter(|c| !"\\\"():[]{}^~*?+-!/&|".contains(*c)).collect();
    musicbrainz_turn().await;
    let res = client()?
        .get("https://musicbrainz.org/ws/2/artist")
        .query(&[("query", format!("artist:\"{}\"", clean.trim()).as_str()), ("fmt", "json"), ("limit", "3")])
        .send()
        .await
        .map_err(|e| format!("MusicBrainz is not reachable: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("MusicBrainz said {}", res.status()));
    }
    let data: Search = res.json().await.map_err(|e| e.to_string())?;
    let wanted = clean.trim().to_lowercase();
    let Some(artist) = data.artists.into_iter().find(|a| a.name.to_lowercase() == wanted) else { return Ok(vec![]) };
    let mut tags = artist.tags;
    tags.sort_by_key(|t| std::cmp::Reverse(t.count));
    Ok(tags.into_iter().filter(|t| t.count > 0).map(|t| t.name.to_lowercase()).filter(|t| genres.contains(t)).take(2).collect())
}

/// The album's genre on Deezer, found by the song's ISRC (its barcode).
async fn deezer_genres(isrc: &str) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct DzTrack {
        album: Option<DzRef>,
    }
    #[derive(Deserialize)]
    struct DzRef {
        id: u64,
    }
    #[derive(Deserialize)]
    struct DzAlbum {
        genres: Option<DzGenres>,
    }
    #[derive(Deserialize)]
    struct DzGenres {
        #[serde(default)]
        data: Vec<DzGenre>,
    }
    #[derive(Deserialize)]
    struct DzGenre {
        name: String,
    }
    let c = client().ok()?;
    let track: DzTrack = c.get(format!("https://api.deezer.com/track/isrc:{isrc}")).send().await.ok()?.json().await.ok()?;
    let album: DzAlbum = c.get(format!("https://api.deezer.com/album/{}", track.album?.id)).send().await.ok()?.json().await.ok()?;
    let list: Vec<String> = album.genres?.data.into_iter().map(|g| g.name.to_lowercase()).take(2).collect();
    (!list.is_empty()).then_some(list)
}

/// The genre(s) of a song, from its main artist: at most two, most fitting
/// first, empty when nobody knows. Shown under the song that is playing.
pub async fn song_genre(app: Ctx, artist_id: String, artist_name: String, isrc: Option<String>) -> Vec<String> {
    let file = data_file(&app, "genres-artists.json");
    {
        let mut cache = artist_cache().lock().await;
        let map = cache.get_or_insert_with(|| std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default());
        if let Some(k) = map.get(&artist_id) {
            if !k.genres.is_empty() || now().saturating_sub(k.at) < RETRY_UNKNOWN_S {
                return k.genres.clone();
            }
        }
    }
    let known: HashSet<String> = all_genres(&app).await.into_iter().collect();
    let mut asked = true;
    let mut found = match musicbrainz_genres(&artist_name, &known).await {
        Ok(g) => g,
        Err(e) => {
            eprintln!("[genres] {e}");
            asked = false;
            vec![]
        }
    };
    if found.is_empty() {
        if let Some(i) = isrc.as_deref().filter(|i| i.len() == 12 && i.chars().all(|c| c.is_ascii_alphanumeric())) {
            found = deezer_genres(i).await.unwrap_or_default();
        }
    }
    if found.is_empty() && !asked {
        return found; // MusicBrainz was busy: ask again next time
    }
    let mut cache = artist_cache().lock().await;
    let map = cache.get_or_insert_with(HashMap::new);
    map.insert(artist_id, Known { genres: found.clone(), at: now() });
    if map.len() > 5000 {
        let old: Vec<String> = map.keys().take(map.len() - 5000).cloned().collect();
        old.iter().for_each(|k| {
            map.remove(k);
        });
    }
    write_json(file, &*map);
    found
}

// ---------- your own styles (for the Flow style picker) ----------

/// Styles worked out from what this person listens to, most played first, plus styles
/// "close to yours" (same family, e.g. bass house next to electro house). Nothing is
/// shared between people: it comes from their own top artists and Liked Songs.
#[derive(Serialize, Default, Clone, Debug)]
pub struct MyStyles {
    pub mine: Vec<String>,
    pub close: Vec<String>,
}

/// `lookups` = how many artists Kickgate doesn't know yet it may ask MusicBrainz about
/// (about one a second); 0 answers at once from what is remembered on this computer.
pub async fn my_styles(app: Ctx, liked: Vec<crate::spotify::UiTrack>, lookups: usize) -> MyStyles {
    // who you listen to, with a weight: your top artists count most, then Liked Songs
    let mut weight: HashMap<String, (String, f32)> = HashMap::new();
    for (i, (id, name)) in crate::flow_build::top_artists(&app).await.into_iter().enumerate() {
        let w = 6.0 - (i as f32 * 0.15).min(4.0);
        weight.entry(id).or_insert((name, 0.0)).1 += w;
    }
    for t in &liked {
        if let Some(a) = t.artists.first() {
            weight.entry(a.id.clone()).or_insert((a.name.clone(), 0.0)).1 += 1.0;
        }
    }
    let mut artists: Vec<(String, String, f32)> = weight.into_iter().map(|(id, (n, w))| (id, n, w)).collect();
    artists.sort_by(|a, b| b.2.total_cmp(&a.2));
    artists.truncate(60);

    // ask about the most important artists Kickgate doesn't know yet (song_genre remembers them)
    let file = data_file(&app, "genres-artists.json");
    let unknown: Vec<(String, String)> = {
        let mut cache = artist_cache().lock().await;
        let map = cache.get_or_insert_with(|| std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default());
        artists.iter().filter(|(id, ..)| !map.contains_key(id)).take(lookups).map(|(id, n, _)| (id.clone(), n.clone())).collect()
    };
    for (id, name) in unknown {
        song_genre(app.clone(), id, name, None).await;
    }

    let all: Vec<String> = all_genres(&app).await;
    let known: HashSet<&str> = all.iter().map(String::as_str).collect();
    let mut score: HashMap<String, f32> = HashMap::new();
    {
        let mut cache = artist_cache().lock().await;
        let map = cache.get_or_insert_with(HashMap::new);
        for (id, _, w) in &artists {
            let Some(k) = map.get(id) else { continue };
            for (j, g) in k.genres.iter().enumerate() {
                let g = g.trim().to_lowercase();
                if known.contains(g.as_str()) {
                    *score.entry(g).or_default() += w * if j == 0 { 1.0 } else { 0.6 };
                }
            }
        }
    }
    let mut mine: Vec<(String, f32)> = score.into_iter().collect();
    mine.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mine: Vec<String> = mine.into_iter().map(|(g, _)| g).take(12).collect();

    // close to yours: same last word as one of your top styles ("electro house" -> "bass house")
    let have: HashSet<&str> = mine.iter().map(String::as_str).collect();
    let builtin = builtin_genres();
    let mut close = Vec::new();
    for g in mine.iter().take(4) {
        let family = g.rsplit(' ').next().unwrap_or(g);
        if family.len() < 3 {
            continue;
        }
        let ends = format!(" {family}");
        // Kickgate's own list first (in its order: the better known styles), then the rest A to Z
        let mut family_of: Vec<&String> = all.iter().filter(|o| o.ends_with(&ends) && o.split(' ').count() <= 3 && !have.contains(o.as_str())).collect();
        family_of.sort_by_key(|o| (builtin.iter().position(|b| b == o).unwrap_or(usize::MAX), (*o).clone()));
        for other in family_of.into_iter().take(5) {
            if !close.contains(other) {
                close.push(other.clone());
            }
        }
    }
    close.truncate(12);
    MyStyles { mine, close }
}

/// The remembered genres of these artists (by Spotify ID), for Home's style mixes.
pub async fn artist_genres(app: &Ctx, ids: &[String]) -> HashMap<String, Vec<String>> {
    let file = data_file(app, "genres-artists.json");
    let mut cache = artist_cache().lock().await;
    let map = cache.get_or_insert_with(|| std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default());
    ids.iter().filter_map(|id| map.get(id).map(|k| (id.clone(), k.genres.iter().map(|g| g.trim().to_lowercase()).collect()))).collect()
}
