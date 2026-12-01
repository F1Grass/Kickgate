//! Everything Kickgate remembers lives here, in Rust, as files in the app's data
//! folder (on Windows: %APPDATA%\app.kickgate.desktop), not in the web view's storage:
//!
//! - `store\<name>.json`: settings, the last song and playlist, search history,
//!   songs learned from playlists Spotify won't list... The UI reads them
//!   instantly at start (they are handed to the page before it loads) and saves
//!   through [`store_set`].
//! - `listening.json`: how you listened (finished / skipped / liked / "Not for
//!   me"), which the recommendation algorithm learns from
//!   (kickgate-core/src/taste.rs). Song IDs and times only, never audio.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kickgate_core::taste::{PlayEvent, Taste};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

/// Most listening events kept (older ones are dropped first).
const MAX_EVENTS: usize = 10_000;
/// Biggest value one store entry may hold.
const MAX_VALUE: usize = 8 * 1024 * 1024;

pub struct Storage {
    dir: PathBuf,
    values: Mutex<HashMap<String, String>>,
    events: Mutex<Vec<PlayEvent>>,
}

impl Storage {
    pub fn load(app: &AppHandle) -> Storage {
        let dir = app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from("."));
        let mut values = HashMap::new();
        if let Ok(entries) = std::fs::read_dir(dir.join("store")) {
            for e in entries.flatten() {
                let path = e.path();
                let Some(key) = path.file_stem().and_then(|s| s.to_str()).filter(|k| valid_key(k)) else { continue };
                if path.extension().is_some_and(|x| x == "json") {
                    if let Ok(v) = std::fs::read_to_string(&path) {
                        values.insert(key.to_string(), v);
                    }
                }
            }
        }
        let events = std::fs::read_to_string(dir.join("listening.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Storage { dir, values: Mutex::new(values), events: Mutex::new(events) }
    }

    /// JavaScript that hands every saved value to the page before it starts.
    pub fn boot_script(&self) -> String {
        let values = self.values.lock().unwrap();
        let json = serde_json::to_string(&*values).unwrap_or_else(|_| "{}".into());
        format!("window.__KICKGATE_STORE__ = {json};")
    }

    /// What the algorithm learned from your listening so far.
    pub fn taste(&self) -> Taste {
        Taste::learn(&self.events.lock().unwrap(), now())
    }

    /// Every listening event (for the stats page).
    pub fn events(&self) -> Vec<PlayEvent> {
        self.events.lock().unwrap().clone()
    }

    fn save_events(&self, events: &[PlayEvent]) -> Result<(), String> {
        let json = serde_json::to_string(events).map_err(|e| e.to_string())?;
        write_atomic(&self.dir.join("listening.json"), &json)
    }
}

fn valid_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 64 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Writes to a temporary file first, so a crash never leaves half a file.
fn write_atomic(path: &Path, data: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Saves one value (a JSON string) under `key`; an empty value removes it.
#[tauri::command]
pub fn store_set(storage: State<Storage>, key: String, value: String) -> Result<(), String> {
    if !valid_key(&key) {
        return Err(format!("bad store key {key:?}"));
    }
    if value.len() > MAX_VALUE {
        return Err(format!("{key} is too big to save"));
    }
    let path = storage.dir.join("store").join(format!("{key}.json"));
    let mut values = storage.values.lock().unwrap();
    if value.is_empty() {
        values.remove(&key);
        let _ = std::fs::remove_file(path);
        return Ok(());
    }
    if values.get(&key) == Some(&value) {
        return Ok(());
    }
    write_atomic(&path, &value)?;
    values.insert(key, value);
    Ok(())
}

/// Remembers how you listened to one song (sent by the UI when a song ends or is skipped).
#[tauri::command]
pub fn rec_event(storage: State<Storage>, mut event: PlayEvent) -> Result<(), String> {
    if event.at == 0 {
        event.at = now();
    }
    let mut events = storage.events.lock().unwrap();
    events.push(event);
    if events.len() > MAX_EVENTS {
        let extra = events.len() - MAX_EVENTS;
        events.drain(..extra);
    }
    storage.save_events(&events)
}

/// "Not for this mix" (`on` = true) or undo it. The song leaves the mix/radio
/// built around `mix_artist` only (empty = everywhere); other mixes keep it.
#[tauri::command]
/// Returns true when the song is now hidden everywhere (removed 3 times: 30 days off).
pub fn rec_dislike(storage: State<Storage>, track_id: String, artists: Vec<String>, mix_artist: String, on: bool) -> Result<bool, String> {
    let mut events = storage.events.lock().unwrap();
    events.retain(|e| !(e.ended == "dislike" && e.track_id == track_id && e.source == mix_artist));
    if on {
        events.push(PlayEvent {
            track_id: track_id.clone(),
            artists,
            played_ms: 0,
            duration_ms: 0,
            ended: "dislike".into(),
            liked: false,
            at: now(),
            source: mix_artist,
            signals: None,
        });
    }
    storage.save_events(&events)?;
    Ok(Taste::learn(&events, now()).is_disliked(&track_id, None))
}

#[derive(Serialize)]
pub struct Disliked {
    track_id: String,
    mix_artist: String,
}

/// Songs you removed, and from which mix/radio (by its artist ID).
#[tauri::command]
pub fn rec_disliked(storage: State<Storage>) -> Vec<Disliked> {
    storage
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| e.ended == "dislike")
        .map(|e| Disliked { track_id: e.track_id.clone(), mix_artist: e.source.clone() })
        .collect()
}

#[derive(Serialize)]
pub struct RecSummary {
    listens: usize,
    disliked: usize,
}

/// For Settings: how much Kickgate has learned.
#[tauri::command]
pub fn rec_summary(storage: State<Storage>) -> RecSummary {
    let events = storage.events.lock().unwrap();
    let disliked = events.iter().filter(|e| e.ended == "dislike").count();
    RecSummary { listens: events.len() - disliked, disliked }
}

/// Forgets everything learned from your listening (Settings button).
#[tauri::command]
pub fn rec_forget(storage: State<Storage>) -> Result<(), String> {
    let mut events = storage.events.lock().unwrap();
    events.clear();
    storage.save_events(&events)
}

/// Used by the window set-up in main.rs.
pub fn install(app: &tauri::App) -> String {
    let storage = Storage::load(app.handle());
    let script = storage.boot_script();
    app.manage(storage);
    script
}
