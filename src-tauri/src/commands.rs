//! Tauri commands for the web window: each one only passes the call on to
//! `kickgate-backend`, where the real work happens (the native window calls the
//! same functions directly).
#![allow(clippy::too_many_arguments, unused_variables)]

use kickgate_backend::Ctx;
use tauri::State;
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use serde_json::Value;
#[allow(unused_imports)]
use kickgate_core::{model::AudioFeatures, taste::PlayEvent};

pub mod viz {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::viz::*;

    #[tauri::command]
    pub async fn viz_start(ctx: State<'_, Ctx>) -> Result<(), String> {
        kickgate_backend::viz::viz_start(ctx.inner().clone()).await
    }

    #[tauri::command]
    pub fn viz_stop(ctx: State<'_, Ctx>) {
        kickgate_backend::viz::viz_stop()
    }

}

pub mod radio_build {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::radio_build::*;

    #[tauri::command]
    pub async fn radio_build(ctx: State<'_, Ctx>, req: RadioRequest) -> Result<RadioResult, String> {
        kickgate_backend::radio_build::radio_build(ctx.inner().clone(), ctx.player(), ctx.storage(), ctx.features(), req).await
    }

}

pub mod home_load {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::home_load::*;

    #[tauri::command]
    pub async fn home_load(ctx: State<'_, Ctx>, allowlist: Vec<String>) -> Result<HomeData, String> {
        kickgate_backend::home_load::home_load(ctx.inner().clone(), ctx.storage(), allowlist).await
    }

}

pub mod flow_build {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::flow_build::*;

    #[tauri::command]
    pub async fn flow_next(ctx: State<'_, Ctx>, req: FlowRequest) -> Result<FlowResult, String> {
        kickgate_backend::flow_build::flow_next(ctx.inner().clone(), ctx.storage(), ctx.features(), req).await
    }

}

pub mod genres {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::genres::*;

    #[tauri::command]
    pub async fn genre_list(ctx: State<'_, Ctx>) -> Result<Vec<String>, String> {
        Ok(kickgate_backend::genres::genre_list(ctx.inner().clone()).await)
    }

    #[tauri::command]
    pub async fn song_genre(ctx: State<'_, Ctx>, artist_id: String, artist_name: String, isrc: Option<String>) -> Result<Vec<String>, String> {
        Ok(kickgate_backend::genres::song_genre(ctx.inner().clone(), artist_id, artist_name, isrc).await)
    }

}

pub mod world_radio {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::world_radio::*;

    #[tauri::command]
    pub async fn radio_stations(ctx: State<'_, Ctx>, query: StationQuery) -> Result<Vec<Station>, String> {
        kickgate_backend::world_radio::radio_stations(query).await
    }

    #[tauri::command]
    pub async fn radio_countries(ctx: State<'_, Ctx>) -> Result<Vec<Country>, String> {
        kickgate_backend::world_radio::radio_countries().await
    }

    #[tauri::command]
    pub async fn radio_click(ctx: State<'_, Ctx>, id: String) -> Result<(), String> {
        kickgate_backend::world_radio::radio_click(id).await
    }

}

pub mod listenbrainz {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::listenbrainz::*;

    #[tauri::command]
    pub async fn lb_radio(ctx: State<'_, Ctx>, artist: String, mode: Option<String>, kind: Option<String>) -> Result<Vec<LbSong>, String> {
        kickgate_backend::listenbrainz::lb_radio(ctx.inner().clone(), artist, mode, kind).await
    }

    #[tauri::command]
    pub async fn mb_artist_tags(ctx: State<'_, Ctx>, artist: String) -> Result<Vec<String>, String> {
        kickgate_backend::listenbrainz::mb_artist_tags(artist).await
    }

    #[tauri::command]
    pub fn lb_set_token(ctx: State<'_, Ctx>, token: String) -> Result<(), String> {
        kickgate_backend::listenbrainz::lb_set_token(ctx.inner().clone(), token)
    }

    #[tauri::command]
    pub fn lb_has_token(ctx: State<'_, Ctx>) -> bool {
        kickgate_backend::listenbrainz::lb_has_token(ctx.inner().clone())
    }

}

pub mod features {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::features::*;

    #[tauri::command]
    pub async fn track_features(ctx: State<'_, Ctx>, songs: Vec<SongRef>) -> Result<HashMap<String, AudioFeatures>, String> {
        kickgate_backend::features::track_features(ctx.inner().clone(), ctx.features(), songs).await
    }

}

pub mod player {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::player::*;

    #[tauri::command]
    pub async fn spotify_login(ctx: State<'_, Ctx>) -> Result<Account, String> {
        kickgate_backend::player::spotify_login(ctx.inner().clone(), ctx.player()).await
    }

    #[tauri::command]
    pub async fn spotify_restore(ctx: State<'_, Ctx>) -> Result<Option<Account>, String> {
        kickgate_backend::player::spotify_restore(ctx.inner().clone(), ctx.player()).await
    }

    #[tauri::command]
    pub async fn spotify_logout(ctx: State<'_, Ctx>) -> Result<(), String> {
        kickgate_backend::player::spotify_logout(ctx.inner().clone(), ctx.player()).await
    }

    #[tauri::command]
    pub async fn track_info(ctx: State<'_, Ctx>, input: String) -> Result<TrackInfo, String> {
        kickgate_backend::player::track_info(input, ctx.player()).await
    }

    #[tauri::command]
    pub async fn play_track(ctx: State<'_, Ctx>, input: String, position_ms: Option<u32>) -> Result<(), String> {
        kickgate_backend::player::play_track(input, position_ms, ctx.player()).await
    }

    #[tauri::command]
    pub async fn pause(ctx: State<'_, Ctx>) -> Result<(), String> {
        kickgate_backend::player::pause(ctx.player()).await
    }

    #[tauri::command]
    pub async fn resume(ctx: State<'_, Ctx>) -> Result<(), String> {
        kickgate_backend::player::resume(ctx.player()).await
    }

    #[tauri::command]
    pub async fn seek(ctx: State<'_, Ctx>, position_ms: u32) -> Result<(), String> {
        kickgate_backend::player::seek(position_ms, ctx.player()).await
    }

    #[tauri::command]
    pub async fn set_volume(ctx: State<'_, Ctx>, volume: f32) -> Result<(), String> {
        kickgate_backend::player::set_volume(volume, ctx.player()).await
    }

    #[tauri::command]
    pub async fn web_token(ctx: State<'_, Ctx>) -> Result<WebToken, String> {
        kickgate_backend::player::web_token(ctx.inner().clone()).await
    }

    #[tauri::command]
    pub async fn web_login(ctx: State<'_, Ctx>, client_id: String) -> Result<(), String> {
        kickgate_backend::player::web_login(ctx.inner().clone(), client_id).await
    }

    #[tauri::command]
    pub async fn spotify_radio(ctx: State<'_, Ctx>, input: String, count: Option<usize>) -> Result<Vec<RadioSong>, String> {
        kickgate_backend::player::spotify_radio(input, count, ctx.player()).await
    }

    #[tauri::command]
    pub fn get_normalize(ctx: State<'_, Ctx>) -> bool {
        kickgate_backend::player::get_normalize(ctx.inner().clone())
    }

    #[tauri::command]
    pub fn set_normalize(ctx: State<'_, Ctx>, on: bool) -> Result<(), String> {
        kickgate_backend::player::set_normalize(ctx.inner().clone(), on)
    }

}

pub mod setup {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::setup::*;

    #[tauri::command]
    pub fn setup_status(ctx: State<'_, Ctx>) -> SetupStatus {
        kickgate_backend::setup::setup_status(ctx.inner().clone())
    }

    #[tauri::command]
    pub async fn check_client_id(ctx: State<'_, Ctx>, client_id: String) -> Result<ClientIdCheck, String> {
        Ok(kickgate_backend::setup::check_client_id(client_id).await)
    }

    #[tauri::command]
    pub fn open_link(ctx: State<'_, Ctx>, name: String) -> Result<(), String> {
        kickgate_backend::setup::open_link(name)
    }

    #[tauri::command]
    pub async fn web_account(ctx: State<'_, Ctx>) -> Result<WebAccount, String> {
        kickgate_backend::setup::web_account(ctx.inner().clone()).await
    }

}

pub mod storage {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::storage::*;

    #[tauri::command]
    pub fn store_set(ctx: State<'_, Ctx>, key: String, value: String) -> Result<(), String> {
        kickgate_backend::storage::store_set(ctx.storage(), key, value)
    }

    #[tauri::command]
    pub fn rec_event(ctx: State<'_, Ctx>, event: PlayEvent) -> Result<(), String> {
        kickgate_backend::storage::rec_event(ctx.storage(), event)
    }

    #[tauri::command]
    pub fn rec_dislike(ctx: State<'_, Ctx>, track_id: String, artists: Vec<String>, mix_artist: String, on: bool) -> Result<bool, String> {
        kickgate_backend::storage::rec_dislike(ctx.storage(), track_id, artists, mix_artist, on)
    }

    #[tauri::command]
    pub fn rec_disliked(ctx: State<'_, Ctx>) -> Vec<Disliked> {
        kickgate_backend::storage::rec_disliked(ctx.storage())
    }

    #[tauri::command]
    pub fn rec_summary(ctx: State<'_, Ctx>) -> RecSummary {
        kickgate_backend::storage::rec_summary(ctx.storage())
    }

    #[tauri::command]
    pub fn rec_forget(ctx: State<'_, Ctx>) -> Result<(), String> {
        kickgate_backend::storage::rec_forget(ctx.storage())
    }

}

pub mod filters {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::filters::*;

    #[tauri::command]
    pub fn filter_snapshot(ctx: State<'_, Ctx>) -> Snapshot {
        kickgate_backend::filters::filter_snapshot()
    }

    #[tauri::command]
    pub fn filter_settings(ctx: State<'_, Ctx>, enabled: bool, strict: bool) -> Result<Snapshot, String> {
        kickgate_backend::filters::filter_settings(enabled, strict)
    }

    #[tauri::command]
    pub fn filter_set(ctx: State<'_, Ctx>, list: String, id: String, name: String, extra: String, on: bool) -> Result<Snapshot, String> {
        kickgate_backend::filters::filter_set(list, id, name, extra, on)
    }

    #[tauri::command]
    pub fn filter_report(ctx: State<'_, Ctx>, song: ReportSong, artist_id: String, reason: String, open_issue: bool) -> Result<Snapshot, String> {
        kickgate_backend::filters::filter_report(song, artist_id, reason, open_issue)
    }

    #[tauri::command]
    pub async fn blocklist_refresh(ctx: State<'_, Ctx>) -> Result<Snapshot, String> {
        kickgate_backend::filters::blocklist_refresh().await
    }

    #[tauri::command]
    pub fn open_evidence(ctx: State<'_, Ctx>, artist_id: String) -> Result<(), String> {
        kickgate_backend::filters::open_evidence(artist_id)
    }

    #[tauri::command]
    pub async fn ai_check_artist(ctx: State<'_, Ctx>, id: String, name: String) -> Result<Option<Snapshot>, String> {
        kickgate_backend::filters::ai_check_artist(ctx.inner().clone(), id, name).await
    }

    #[tauri::command]
    pub fn shuffle_order(ctx: State<'_, Ctx>, items: Vec<kickgate_core::shuffle::Item>) -> Vec<String> {
        kickgate_backend::filters::shuffle_order(items)
    }

    #[tauri::command]
    pub fn stats_note(ctx: State<'_, Ctx>, song: NoteSong) -> Result<(), String> {
        kickgate_backend::filters::stats_note(song)
    }

    #[tauri::command]
    pub fn stats(ctx: State<'_, Ctx>, days: Option<u32>, utc_offset_min: i32) -> StatsView {
        kickgate_backend::filters::stats(ctx.storage(), days, utc_offset_min)
    }

    #[tauri::command]
    pub async fn stats_spotify(ctx: State<'_, Ctx>, range: String) -> Result<Value, String> {
        kickgate_backend::filters::stats_spotify(ctx.inner().clone(), range).await
    }

}

pub mod spotify {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::spotify::*;

    #[tauri::command]
    pub async fn spotify_search(ctx: State<'_, Ctx>, q: String) -> Result<serde_json::Value, String> {
        kickgate_backend::spotify::spotify_search(ctx.inner().clone(), q).await
    }

}

pub mod sp_limit {
    use super::*;
    #[allow(unused_imports)]
    use kickgate_backend::sp_limit::*;

    #[tauri::command]
    pub fn spotify_limit_hit(ctx: State<'_, Ctx>, secs: Option<u64>) {
        kickgate_backend::sp_limit::spotify_limit_hit(secs)
    }

}

