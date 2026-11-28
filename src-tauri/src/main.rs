// Hides the extra console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod player;

use kickgate_core::ai_filter::{AiFilter, Blocklist};
use kickgate_core::dj::{order_playlist, plan_transitions, Transition};
use kickgate_core::model::Track;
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
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        blocked_artists: filter.blocklist.len(),
    }
}

/// Spotify artist IDs on the community AI blocklist, used to hide search results.
#[tauri::command]
fn blocked_artist_ids() -> Vec<String> {
    Blocklist::from_toml(BLOCKLIST).unwrap_or_default().ids()
}

#[derive(Serialize)]
struct MixPlan {
    /// Track IDs in mix order.
    order: Vec<String>,
    transitions: Vec<Transition>,
}

/// Orders a playlist DJ-style and plans the blends. Called from the DJ Mix screen.
#[tauri::command]
fn plan_mix(tracks: Vec<Track>) -> MixPlan {
    let ordered = order_playlist(&tracks);
    MixPlan {
        order: ordered.iter().map(|t| t.id.clone()).collect(),
        transitions: plan_transitions(&ordered),
    }
}

/// Prints messages from the UI (console warnings, errors, blocked requests) to the terminal,
/// so problems inside the window can be seen while debugging.
#[tauri::command]
fn ui_log(level: String, message: String) {
    eprintln!("[ui {level}] {message}");
}

fn main() {
    tauri::Builder::default()
        .manage(player::PlayerState::default())
        .invoke_handler(tauri::generate_handler![
            app_info,
            blocked_artist_ids,
            plan_mix,
            player::spotify_login,
            player::spotify_restore,
            player::spotify_logout,
            player::track_info,
            player::play_track,
            player::pause,
            player::resume,
            player::seek,
            player::set_volume,
            player::web_token,
            player::web_login,
            ui_log,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kickgate");
}
