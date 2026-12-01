//! Genres: the full list for Flow's style picker, and the genre of a song.
//!
//! Spotify no longer tells new apps an artist's genres, so Kickgate asks open sources:
//! - MusicBrainz (open data): the full list of genres (about 2000, down to niche
//!   subgenres) and the style tags listeners gave each artist
//! - Deezer (free): the album's genre, when MusicBrainz knows nothing
//!
//! Answers are kept in the app's data folder, so each artist is looked up once.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use kickgate_core::flow::builtin_genres;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

const USER_AGENT: &str = concat!("Kickgate/", env!("CARGO_PKG_VERSION"), " ( https://github.com/F1Grass/Kickgate )");
/// Download MusicBrainz's genre list again after this long.
const LIST_MAX_AGE_S: u64 = 30 * 86_400;
/// Ask again about artists nobody knew after this long.
const RETRY_UNKNOWN_S: u64 = 14 * 86_400;

fn data_file(app: &AppHandle, name: &str) -> PathBuf {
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
pub(crate) async fn all_genres(app: &AppHandle) -> Vec<String> {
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
#[tauri::command]
pub async fn genre_list(app: AppHandle) -> Vec<String> {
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
#[tauri::command]
pub async fn song_genre(app: AppHandle, artist_id: String, artist_name: String, isrc: Option<String>) -> Vec<String> {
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
