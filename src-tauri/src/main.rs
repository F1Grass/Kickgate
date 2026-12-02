// Hides the extra console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod native;

use commands::*;
use kickgate_backend::Ctx;
use tauri::{Emitter, Manager};

#[tauri::command]
fn app_info() -> kickgate_backend::AppInfo {
    kickgate_backend::app_info()
}

#[tauri::command]
fn blocklist() -> Vec<kickgate_backend::BlockedArtist> {
    kickgate_backend::blocklist()
}

#[tauri::command]
fn radio_plan(
    candidates: Vec<kickgate_core::radio::Candidate>,
    exclude: Vec<String>,
    allowlist: Vec<String>,
    seed_artist: Option<String>,
    limit: usize,
    ctx: tauri::State<Ctx>,
) -> Vec<String> {
    kickgate_backend::radio_plan(&ctx, candidates, exclude, allowlist, seed_artist, limit)
}

#[tauri::command]
fn plan_mix(tracks: Vec<kickgate_core::model::Track>) -> kickgate_backend::MixPlan {
    kickgate_backend::plan_mix(tracks)
}

/// Prints messages from the UI (console warnings, errors, blocked requests) to the terminal,
/// so problems inside the window can be seen while debugging.
#[tauri::command]
fn ui_log(level: String, message: String) {
    eprintln!("[ui {level}] {message}");
}

fn main() {
    // One runtime for Tauri and Kickgate's own background work.
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("could not start the async runtime");
    tauri::async_runtime::set(runtime.handle().clone());
    tauri::Builder::default()
        .setup(move |app| {
            let data_dir = app.path().app_data_dir()?;
            let handle = app.handle().clone();
            let ctx = Ctx::new(data_dir, runtime.handle().clone(), Box::new(move |name, payload| {
                let _ = handle.emit(name, payload);
            }));
            // The window is made here (not from tauri.conf.json) so that everything
            // Kickgate saved is handed to the page before it starts.
            let boot = ctx.storage().boot_script();
            app.manage(ctx);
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
