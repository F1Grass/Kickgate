// Hides the extra console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod features;
mod filters;
mod flow_build;
mod genres;
mod home_load;
mod listenbrainz;
mod native;
mod player;
mod radio_build;
mod setup;
mod sp_limit;
mod spotify;
mod storage;
mod style_lookup;
mod viz;
mod world_radio;

use kickgate_core::dj::{order_playlist, plan_transitions, Transition};
use kickgate_core::model::Track;
use serde::Serialize;

pub(crate) const BLOCKLIST: &str = include_str!("../../blocklist/ai-artists.toml");

#[derive(Serialize)]
struct AppInfo {
    version: &'static str,
    blocked_artists: usize,
}

/// Called from the UI (ui/main.js) to show that Rust and the UI talk to each other.
#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        blocked_artists: filters::ai_filter(Vec::new()).blocklist.len(),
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
    filters::ai_filter(Vec::new())
        .blocklist
        .confirmed()
        .into_iter()
        .map(|e| BlockedArtist { id: e.id, name: e.name, evidence: e.evidence })
        .collect()
}

/// Orders radio candidates (see kickgate-core/src/radio.rs). Returns track IDs.
#[tauri::command]
fn radio_plan(
    candidates: Vec<kickgate_core::radio::Candidate>,
    exclude: Vec<String>,
    allowlist: Vec<String>,
    seed_artist: Option<String>,
    limit: usize,
    storage: tauri::State<storage::Storage>,
) -> Vec<String> {
    let filter = filters::ai_filter(allowlist);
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
    let taste = storage.taste();
    kickgate_core::radio::plan(candidates, &exclude.into_iter().collect(), &filter, &taste, seed_artist.as_deref(), jitter, limit)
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
        .manage(features::FeatureState::default())
        .setup(|app| {
            // The window is made here (not from tauri.conf.json) so that everything
            // Kickgate saved is handed to the page before it starts.
            let boot = storage::install(app);
            filters::install(app.handle());
            let config = app.config().app.windows.iter().find(|w| w.label == "main").cloned().ok_or("no main window in tauri.conf.json")?;
            tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?.initialization_script(&boot).build()?;
            native::setup(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            viz::viz_start,
            viz::viz_stop,
            app_info,
            blocklist,
            radio_plan,
            radio_build::radio_build,
            home_load::home_load,
            flow_build::flow_next,
            genres::genre_list,
            genres::song_genre,
            world_radio::radio_stations,
            world_radio::radio_countries,
            world_radio::radio_click,
            listenbrainz::lb_radio,
            listenbrainz::mb_artist_tags,
            listenbrainz::lb_set_token,
            listenbrainz::lb_has_token,
            plan_mix,
            features::track_features,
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
            setup::setup_status,
            setup::check_client_id,
            setup::open_link,
            setup::web_account,
            storage::store_set,
            storage::rec_event,
            storage::rec_dislike,
            storage::rec_disliked,
            storage::rec_summary,
            storage::rec_forget,
            filters::filter_snapshot,
            filters::filter_settings,
            filters::filter_set,
            filters::filter_report,
            filters::blocklist_refresh,
            filters::open_evidence,
            filters::ai_check_artist,
            filters::shuffle_order,
            filters::stats_note,
            filters::stats,
            filters::stats_spotify,
            native::set_fullscreen,
            native::is_fullscreen,
            spotify::spotify_search,
            sp_limit::spotify_limit_hit,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kickgate");
}
