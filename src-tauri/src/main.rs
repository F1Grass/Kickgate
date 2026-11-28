// Hides the extra console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kickgate_core::ai_filter::{AiFilter, Blocklist};
use kickgate_core::dj::{order_playlist, plan_transitions, Transition};
use kickgate_core::model::{AudioFeatures, CamelotKey, Track};
use serde::Serialize;

const BLOCKLIST: &str = include_str!("../../blocklist/ai-artists.toml");

#[derive(Serialize)]
struct AppInfo {
    version: &'static str,
    blocked_artists: usize,
}

/// Called from the UI (ui/main.js) to show that Rust and the UI talk to each other.
#[tauri::command]
fn app_info() -> AppInfo {
    let filter = AiFilter::new(Blocklist::from_toml(BLOCKLIST).unwrap_or_default());
    AppInfo { version: env!("CARGO_PKG_VERSION"), blocked_artists: filter.blocklist.len() }
}

#[derive(Serialize)]
struct MixPreview {
    order: Vec<String>,
    transitions: Vec<Transition>,
}

/// Demo of the DJ mix planner with made-up songs, until Spotify login is wired up.
#[tauri::command]
fn demo_mix() -> MixPreview {
    let song = |name: &str, bpm: f32, number: u8, major: bool, energy: f32| Track {
        id: name.to_string(),
        name: name.to_string(),
        artists: vec![],
        duration_ms: 200_000,
        features: Some(AudioFeatures { bpm, key: CamelotKey { number, major }, energy }),
    };
    let playlist = vec![
        song("Sunset Drive", 122.0, 8, false, 0.55),
        song("Slow Morning", 88.0, 3, true, 0.25),
        song("Night Run", 126.0, 9, false, 0.75),
        song("Deep Blue", 124.0, 8, true, 0.6),
    ];
    let ordered = order_playlist(&playlist);
    MixPreview {
        order: ordered.iter().map(|t| t.name.clone()).collect(),
        transitions: plan_transitions(&ordered),
    }
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![app_info, demo_mix])
        .run(tauri::generate_context!())
        .expect("error while running Kickgate");
}
