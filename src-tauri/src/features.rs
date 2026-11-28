//! Tempo (BPM), key and energy of songs, for DJ mixes.
//!
//! Spotify stopped giving these to new apps, so Kickgate asks open sources:
//! - ReccoBeats (free, looks songs up by Spotify ID): tempo, key, mode, energy
//! - Deezer (free, looks songs up by ISRC, the song's barcode): tempo only,
//!   used when ReccoBeats doesn't know the song
//!
//! Answers are kept in the app's data folder (features.json), so each song is
//! looked up once. Songs nobody knows are asked again after two weeks.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use kickgate_core::dj::camelot;
use kickgate_core::model::AudioFeatures;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tokio::sync::Mutex;

const USER_AGENT: &str = concat!("Kickgate/", env!("CARGO_PKG_VERSION"), " ( https://github.com/F1Grass/Kickgate )");
/// Ask again about unknown songs after this long.
const RETRY_UNKNOWN_S: u64 = 14 * 86_400;

#[derive(Serialize, Deserialize, Clone)]
struct Cached {
    features: Option<AudioFeatures>,
    at: u64,
}

#[derive(Default)]
pub struct FeatureCache {
    loaded: bool,
    map: HashMap<String, Cached>,
}
pub type FeatureState = Mutex<FeatureCache>;

/// A song to look up: Spotify ID (with or without Kickgate's "sp-" prefix) and,
/// if known, its ISRC.
#[derive(Deserialize)]
pub struct SongRef {
    id: String,
    #[serde(default)]
    isrc: Option<String>,
}

fn file(app: &AppHandle) -> PathBuf {
    app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from(".")).join("features.json")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn spotify_id(id: &str) -> &str {
    id.strip_prefix("sp-").unwrap_or(id)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Tempo, key and energy for these songs. Returns only the songs that are known,
/// keyed by the ID as given.
#[tauri::command]
pub async fn track_features(app: AppHandle, cache: State<'_, FeatureState>, songs: Vec<SongRef>) -> Result<HashMap<String, AudioFeatures>, String> {
    let mut cache = cache.lock().await;
    if !cache.loaded {
        cache.loaded = true;
        if let Some(map) = std::fs::read_to_string(file(&app)).ok().and_then(|s| serde_json::from_str(&s).ok()) {
            cache.map = map;
        }
    }
    let t = now();
    let todo: Vec<&SongRef> = songs
        .iter()
        .filter(|s| valid_id(spotify_id(&s.id)))
        .filter(|s| match cache.map.get(spotify_id(&s.id)) {
            Some(c) => c.features.is_none() && t.saturating_sub(c.at) > RETRY_UNKNOWN_S,
            None => true,
        })
        .collect();

    if !todo.is_empty() {
        let client = reqwest::Client::builder().user_agent(USER_AGENT).timeout(Duration::from_secs(20)).build().map_err(|e| e.to_string())?;
        let mut found = reccobeats(&client, &todo.iter().map(|s| spotify_id(&s.id).to_string()).collect::<Vec<_>>()).await;
        // tempo only, from Deezer, for songs ReccoBeats doesn't know
        let missing: Vec<&&SongRef> = todo.iter().filter(|s| !found.contains_key(spotify_id(&s.id))).take(60).collect();
        for s in missing {
            if let Some(isrc) = s.isrc.as_deref().filter(|i| i.len() == 12 && i.chars().all(|c| c.is_ascii_alphanumeric())) {
                if let Some(bpm) = deezer_bpm(&client, isrc).await {
                    found.insert(spotify_id(&s.id).to_string(), AudioFeatures { bpm, key: None, energy: 0.5 });
                }
                tokio::time::sleep(Duration::from_millis(120)).await; // Deezer: max 50 requests / 5 s
            }
        }
        let mut errors = 0;
        for s in &todo {
            let id = spotify_id(&s.id).to_string();
            let features = found.remove(&id);
            if features.is_none() {
                errors += 1;
            }
            cache.map.insert(id, Cached { features, at: t });
        }
        eprintln!("[features] looked up {} songs, {} unknown", todo.len(), errors);
        if let Ok(json) = serde_json::to_string(&cache.map) {
            let path = file(&app);
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }

    Ok(songs
        .iter()
        .filter_map(|s| cache.map.get(spotify_id(&s.id)).and_then(|c| c.features).map(|f| (s.id.clone(), f)))
        .collect())
}

#[derive(Deserialize)]
struct RbResp {
    #[serde(default)]
    content: Vec<RbItem>,
}
#[derive(Deserialize)]
struct RbItem {
    #[serde(default)]
    href: String,
    tempo: Option<f32>,
    key: Option<i32>,
    mode: Option<i32>,
    energy: Option<f32>,
}

/// Spotify ID -> features from ReccoBeats, 40 songs per request.
async fn reccobeats(client: &reqwest::Client, ids: &[String]) -> HashMap<String, AudioFeatures> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(40) {
        let url = format!("https://api.reccobeats.com/v1/audio-features?ids={}", chunk.join(","));
        let resp = match client.get(&url).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                eprintln!("[features] ReccoBeats answered {}", r.status());
                if r.status().as_u16() == 429 {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                }
                continue;
            }
            Err(e) => {
                eprintln!("[features] ReccoBeats: {e}");
                break;
            }
        };
        let Ok(body) = resp.json::<RbResp>().await else { continue };
        for item in body.content {
            // answers come back in any order, so match them by their Spotify link
            let Some(id) = item.href.rsplit('/').next().map(|s| s.split('?').next().unwrap_or(s).to_string()) else { continue };
            let Some(bpm) = item.tempo.filter(|b| *b > 30.0) else { continue };
            let key = match (item.key, item.mode) {
                (Some(k), Some(m)) if (0..12).contains(&k) => Some(camelot(k as u8, m == 1)),
                _ => None,
            };
            out.insert(id, AudioFeatures { bpm, key, energy: item.energy.unwrap_or(0.5).clamp(0.0, 1.0) });
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    out
}

async fn deezer_bpm(client: &reqwest::Client, isrc: &str) -> Option<f32> {
    #[derive(Deserialize)]
    struct Dz {
        bpm: Option<f32>,
    }
    let r = client.get(format!("https://api.deezer.com/track/isrc:{isrc}")).send().await.ok()?;
    r.json::<Dz>().await.ok()?.bpm.filter(|b| *b > 30.0)
}
