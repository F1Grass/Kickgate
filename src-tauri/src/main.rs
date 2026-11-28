// Hides the extra console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod listenbrainz;
mod native;
mod player;
mod viz;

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

#[derive(Serialize)]
struct BlockedArtist {
    id: String,
    name: String,
    evidence: String,
}

/// The community AI blocklist, used to hide songs and to list it in Settings.
#[tauri::command]
fn blocklist() -> Vec<BlockedArtist> {
    let list = Blocklist::from_toml(BLOCKLIST).unwrap_or_default();
    list.ids()
        .into_iter()
        .filter_map(|id| list.get(&id).cloned())
        .map(|e| BlockedArtist { id: e.id, name: e.name, evidence: e.evidence })
        .collect()
}

/// Orders radio candidates (see kickgate-core/src/radio.rs). Returns track IDs.
#[tauri::command]
fn radio_plan(
    candidates: Vec<kickgate_core::radio::Candidate>,
    exclude: Vec<String>,
    allowlist: Vec<String>,
    limit: usize,
) -> Vec<String> {
    let mut filter = AiFilter::new(Blocklist::from_toml(BLOCKLIST).unwrap_or_default());
    filter.user_allowlist = allowlist.into_iter().collect();
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    // small random nudge per song, so every radio is a bit different
    let jitter = |id: &str| {
        let mut h = seed ^ 0x9E37_79B9_7F4A_7C15;
        for b in id.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01B3);
        }
        (h % 1000) as f32 / 1000.0
    };
    kickgate_core::radio::plan(candidates, &exclude.into_iter().collect(), &filter, jitter, limit)
}

/// The home page's "Made for you" mixes (see kickgate-core/src/home.rs).
#[tauri::command]
fn home_mixes(
    top_artists: Vec<String>,
    pool: Vec<Track>,
    recent: Vec<String>,
    allowlist: Vec<String>,
) -> Vec<kickgate_core::home::Mix> {
    let mut filter = AiFilter::new(Blocklist::from_toml(BLOCKLIST).unwrap_or_default());
    filter.user_allowlist = allowlist.into_iter().collect();
    kickgate_core::home::mixes(&top_artists, &pool, &recent.into_iter().collect(), &filter, 6, 30)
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
        .setup(|app| {
            native::setup(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            viz::viz_start,
            viz::viz_stop,
            app_info,
            blocklist,
            radio_plan,
            home_mixes,
            listenbrainz::lb_radio,
            listenbrainz::mb_artist_tags,
            listenbrainz::lb_set_token,
            listenbrainz::lb_has_token,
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
            player::spotify_radio,
            player::get_normalize,
            player::set_normalize,
            ui_log,
            native::set_fullscreen,
            native::is_fullscreen,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kickgate");
}
