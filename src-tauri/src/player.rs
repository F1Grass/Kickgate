//! Real Spotify playback through librespot.
//!
//! Flow: the user clicks "Log in with Spotify" -> the browser opens Spotify's login
//! page -> we get a token -> connect a librespot session -> check Premium ->
//! create the audio player. After the first login the session credentials are
//! remembered, so the next start logs in without the browser.
//!
//! Rules (see docs/PLAYBACK.md): audio is only played, never written to disk.
//! That is why the librespot cache is created WITHOUT an audio folder.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use librespot::core::authentication::Credentials;
use librespot::core::cache::Cache;
use librespot::core::config::SessionConfig;
use librespot::core::session::Session;
use librespot::core::spotify_id::SpotifyId;
use librespot::core::SpotifyUri;
use librespot::metadata::{Metadata, Track as SpotifyTrack};
use librespot::oauth::OAuthClientBuilder;
use librespot::playback::audio_backend;
use librespot::playback::config::{AudioFormat, PlayerConfig};
use librespot::playback::mixer::{self, Mixer, MixerConfig};
use librespot::playback::player::{Player, PlayerEvent};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;

/// Client ID and scopes librespot uses for its login (the same as Spotify's desktop app).
pub(crate) const LOGIN_CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
const LOGIN_REDIRECT: &str = "http://127.0.0.1:8898/login";
const LOGIN_SCOPES: &[&str] = &[
    "streaming",
    "user-read-private",
    "user-read-email",
    "user-library-read",
    "user-library-modify",
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-read-currently-playing",
    "user-read-recently-played",
    "user-top-read",
    "playlist-read-private",
    "playlist-read-collaborative",
];

struct Engine {
    session: Session,
    player: Arc<Player>,
    mixer: Arc<dyn Mixer>,
}

#[derive(Default)]
pub struct PlayerState(Mutex<Option<Engine>>);

#[derive(Serialize, Clone)]
pub struct Account {
    username: String,
    country: String,
    premium: bool,
}

#[derive(Serialize, Clone)]
pub struct TrackInfo {
    uri: String,
    id: String,
    name: String,
    artists: Vec<String>,
    album: String,
    duration_ms: u32,
    cover_url: Option<String>,
}

/// Sent to the UI as the "player" event.
#[derive(Serialize, Clone)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum UiEvent {
    Playing { uri: String, position_ms: u32 },
    Paused { uri: String, position_ms: u32 },
    Position { uri: String, position_ms: u32 },
    Loading { uri: String },
    EndOfTrack { uri: String },
    Unavailable { uri: String },
    Stopped,
}

fn cache(app: &AppHandle) -> Result<Cache, String> {
    let dir: PathBuf = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("spotify");
    // credentials folder only: no volume file, no audio cache (no downloads)
    Cache::new(Some(dir), None, None, None).map_err(|e| e.to_string())
}

async fn connect(
    app: &AppHandle,
    state: &PlayerState,
    credentials: Credentials,
) -> Result<Account, String> {
    let session = Session::new(SessionConfig::default(), Some(cache(app)?));
    session
        .connect(credentials, true)
        .await
        .map_err(|e| format!("Could not connect to Spotify: {e}"))?;

    // Spotify sends the account type shortly after connecting.
    let mut account_type = None;
    for _ in 0..50 {
        account_type = session.get_user_attribute("type");
        if account_type.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let premium = account_type.as_deref() == Some("premium");
    let account = Account {
        username: session.username(),
        country: session.country(),
        premium,
    };
    if !premium {
        session.shutdown();
        return Err("Kickgate works only with Spotify Premium.".into());
    }

    let mixer = mixer::find(None).ok_or("no audio mixer")?(MixerConfig::default())
        .map_err(|e| e.to_string())?;
    let backend = audio_backend::find(None).ok_or("no audio output found")?;
    let player = Player::new(
        PlayerConfig {
            // "Normalize volume" setting, off unless the user turned it on
            normalisation: normalize_enabled(app),
            ..PlayerConfig::default()
        },
        session.clone(),
        mixer.get_soft_volume(),
        move || backend(None, AudioFormat::default()),
    );
    mixer.set_volume((0.7 * u16::MAX as f32) as u16);

    forward_events(app.clone(), &player);
    *state.0.lock().await = Some(Engine {
        session,
        player,
        mixer,
    });
    Ok(account)
}

/// Passes librespot's player events on to the UI.
fn forward_events(app: AppHandle, player: &Player) {
    let mut events = player.get_player_event_channel();
    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            let uri = |id: &SpotifyUri| id.to_uri().unwrap_or_default();
            let ui = match event {
                PlayerEvent::Playing {
                    track_id,
                    position_ms,
                    ..
                } => UiEvent::Playing {
                    uri: uri(&track_id),
                    position_ms,
                },
                PlayerEvent::Paused {
                    track_id,
                    position_ms,
                    ..
                } => UiEvent::Paused {
                    uri: uri(&track_id),
                    position_ms,
                },
                PlayerEvent::Seeked {
                    track_id,
                    position_ms,
                    ..
                }
                | PlayerEvent::PositionCorrection {
                    track_id,
                    position_ms,
                    ..
                }
                | PlayerEvent::PositionChanged {
                    track_id,
                    position_ms,
                    ..
                } => UiEvent::Position {
                    uri: uri(&track_id),
                    position_ms,
                },
                PlayerEvent::Loading { track_id, .. } => UiEvent::Loading {
                    uri: uri(&track_id),
                },
                PlayerEvent::EndOfTrack { track_id, .. } => UiEvent::EndOfTrack {
                    uri: uri(&track_id),
                },
                PlayerEvent::Unavailable { track_id, .. } => UiEvent::Unavailable {
                    uri: uri(&track_id),
                },
                PlayerEvent::Stopped { .. } => UiEvent::Stopped,
                _ => continue,
            };
            let _ = app.emit("player", ui);
        }
    });
}

/// Accepts "spotify:track:ID", "https://open.spotify.com/track/ID?si=..." or a bare ID.
pub fn parse_track(input: &str) -> Option<SpotifyUri> {
    let s = input.trim();
    let id = if let Some(rest) = s.strip_prefix("spotify:track:") {
        rest
    } else if let Some(pos) = s.find("/track/") {
        s[pos + 7..].split(['?', '/', '#']).next().unwrap_or("")
    } else {
        s
    };
    if id.len() != 22 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    SpotifyId::from_base62(id)
        .ok()
        .map(|id| SpotifyUri::Track { id })
}

async fn with_engine<T>(state: &PlayerState, f: impl FnOnce(&Engine) -> T) -> Result<T, String> {
    let guard = state.0.lock().await;
    guard
        .as_ref()
        .map(f)
        .ok_or_else(|| "Not logged in to Spotify yet.".to_string())
}

// ---------------- commands called from the UI ----------------

/// Opens the browser for Spotify login, then connects.
#[tauri::command]
pub async fn spotify_login(
    app: AppHandle,
    state: State<'_, PlayerState>,
) -> Result<Account, String> {
    let client = OAuthClientBuilder::new(LOGIN_CLIENT_ID, LOGIN_REDIRECT, LOGIN_SCOPES.to_vec())
        .open_in_browser()
        .with_custom_message(
            "Kickgate is connected. You can close this tab and go back to the app.",
        )
        .build()
        .map_err(|e| e.to_string())?;
    let token = client
        .get_access_token_async()
        .await
        .map_err(|e| format!("Login failed: {e}"))?;
    remember_web_token(&app, LOGIN_CLIENT_ID, &token);
    connect(
        &app,
        &state,
        Credentials::with_access_token(token.access_token),
    )
    .await
}

/// Logs in silently with remembered credentials, if there are any.
#[tauri::command]
pub async fn spotify_restore(
    app: AppHandle,
    state: State<'_, PlayerState>,
) -> Result<Option<Account>, String> {
    if state.0.lock().await.is_some() {
        return Ok(None);
    }
    match cache(&app)?.credentials() {
        Some(credentials) => connect(&app, &state, credentials).await.map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn spotify_logout(app: AppHandle, state: State<'_, PlayerState>) -> Result<(), String> {
    if let Some(engine) = state.0.lock().await.take() {
        engine.player.stop();
        engine.session.shutdown();
    }
    *WEB_OAUTH.lock().unwrap() = None;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("spotify");
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// Looks up a track (name, artists, cover) without playing it.
#[tauri::command]
pub async fn track_info(input: String, state: State<'_, PlayerState>) -> Result<TrackInfo, String> {
    let uri = parse_track(&input).ok_or("That is not a Spotify track link.")?;
    let id = match &uri {
        SpotifyUri::Track { id } => id.to_base62().map_err(|e| e.to_string())?,
        _ => return Err("That is not a Spotify track link.".into()),
    };
    let session = with_engine(&state, |e| e.session.clone()).await?;
    let t = SpotifyTrack::get(&session, &uri)
        .await
        .map_err(|e| format!("Could not load the track: {e}"))?;
    let cover_url = t
        .album
        .covers
        .iter()
        .max_by_key(|c| c.width)
        .and_then(|c| c.id.to_base16().ok())
        .map(|hex| format!("https://i.scdn.co/image/{hex}"));
    Ok(TrackInfo {
        uri: uri.to_uri().map_err(|e| e.to_string())?,
        id,
        name: t.name,
        artists: t.artists.iter().map(|a| a.name.clone()).collect(),
        album: t.album.name,
        duration_ms: t.duration.max(0) as u32,
        cover_url,
    })
}

#[tauri::command]
pub async fn play_track(
    input: String,
    position_ms: Option<u32>,
    state: State<'_, PlayerState>,
) -> Result<(), String> {
    let uri = parse_track(&input).ok_or("That is not a Spotify track link.")?;
    with_engine(&state, |e| {
        e.player.load(uri, true, position_ms.unwrap_or(0))
    })
    .await
}

#[tauri::command]
pub async fn pause(state: State<'_, PlayerState>) -> Result<(), String> {
    with_engine(&state, |e| e.player.pause()).await
}

#[tauri::command]
pub async fn resume(state: State<'_, PlayerState>) -> Result<(), String> {
    with_engine(&state, |e| e.player.play()).await
}

#[tauri::command]
pub async fn seek(position_ms: u32, state: State<'_, PlayerState>) -> Result<(), String> {
    with_engine(&state, |e| e.player.seek(position_ms)).await
}

/// `volume` from 0.0 to 1.0
#[tauri::command]
pub async fn set_volume(volume: f32, state: State<'_, PlayerState>) -> Result<(), String> {
    let v = (volume.clamp(0.0, 1.0) * u16::MAX as f32) as u16;
    with_engine(&state, |e| e.mixer.set_volume(v)).await
}

/// A short-lived access token for Spotify's official web player (Web Playback SDK),
/// which plays inside the Kickgate window. Spotify refuses librespot's audio keys for
/// many newer accounts, so this is the main way to hear music.
#[derive(Serialize)]
pub struct WebToken {
    access_token: String,
    expires_in_secs: u64,
    source: &'static str,
}

/// The browser-login token works with the web player (it has the "streaming" permission).
/// We keep it in memory and keep its refresh token next to the saved login, so the
/// web player keeps working after restarts without logging in again.
static WEB_OAUTH: std::sync::Mutex<Option<(String, std::time::Instant)>> = std::sync::Mutex::new(None);

fn refresh_file(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("spotify").join("web-refresh"))
}

/// The Client ID saved with the last web player login, if any.
pub(crate) fn saved_web_client_id(app: &AppHandle) -> Option<String> {
    let saved = std::fs::read_to_string(refresh_file(app)?).ok()?;
    let (id, _) = saved.trim().split_once('\n')?;
    Some(id.trim().to_string())
}

/// Saved as two lines: the client ID the token belongs to, then the refresh token.
fn remember_web_token(app: &AppHandle, client_id: &str, token: &librespot::oauth::OAuthToken) {
    *WEB_OAUTH.lock().unwrap() = Some((token.access_token.clone(), token.expires_at));
    if let Some(file) = refresh_file(app) {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Spotify sends a new refresh token with each refresh and the old one stops working,
        // so always keep the newest one (but never overwrite it with an empty one).
        if !token.refresh_token.is_empty() {
            let _ = std::fs::write(file, format!("{client_id}\n{}", token.refresh_token));
        }
    }
}

/// Only one refresh at a time: two refreshes with the same refresh token would make
/// Spotify reject the second one and invalidate the saved login.
static REFRESH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn oauth_web_token(app: &AppHandle) -> Result<WebToken, String> {
    let _guard = REFRESH_LOCK.lock().await;
    if let Some((access, until)) = WEB_OAUTH.lock().unwrap().clone() {
        if until > std::time::Instant::now() + Duration::from_secs(60) {
            return Ok(WebToken {
                expires_in_secs: (until - std::time::Instant::now()).as_secs(),
                access_token: access,
                source: "oauth",
            });
        }
    }
    let file = refresh_file(app).ok_or("no app folder")?;
    let saved = std::fs::read_to_string(&file)
        .map_err(|_| "No web player permission yet: log out and log in again once.".to_string())?;
    let (client_id, refresh) = match saved.trim().split_once('\n') {
        Some((id, r)) => (id.trim().to_string(), r.trim().to_string()),
        None => (LOGIN_CLIENT_ID.to_string(), saved.trim().to_string()),
    };
    let client = OAuthClientBuilder::new(&client_id, LOGIN_REDIRECT, LOGIN_SCOPES.to_vec())
        .build()
        .map_err(|e| e.to_string())?;
    let token = client
        .refresh_token_async(&refresh)
        .await
        .map_err(|e| format!("Could not refresh the web player login: {e}"))?;
    remember_web_token(app, &client_id, &token);
    Ok(WebToken {
        expires_in_secs: token
            .expires_at
            .saturating_duration_since(std::time::Instant::now())
            .as_secs(),
        access_token: token.access_token,
        source: "oauth-refreshed",
    })
}

/// Spotify's web player accepts only the browser-login token (keymaster/login5 tokens
/// make it hang silently), so there is no other fallback here.
/// Logs in for the web player with the user's own Spotify developer app
/// (developer.spotify.com/dashboard, redirect URI http://127.0.0.1:8898/login).
#[tauri::command]
pub async fn web_login(app: AppHandle, client_id: String) -> Result<(), String> {
    let mut client_id = client_id.trim().to_string();
    if client_id.is_empty() {
        // reconnecting: reuse the Client ID saved with the last web player login
        client_id = saved_web_client_id(&app).unwrap_or_default();
    }
    let client_id = kickgate_core::setup::normalize_client_id(&client_id).map_err(|e| e.message())?;
    let client = OAuthClientBuilder::new(&client_id, LOGIN_REDIRECT, WEB_LOGIN_SCOPES.to_vec())
        .open_in_browser()
        .with_custom_message("Kickgate's web player is connected. You can close this tab.")
        .build()
        .map_err(|e| e.to_string())?;
    let token = client
        .get_access_token_async()
        .await
        .map_err(|e| format!("Login failed: {e}"))?;
    remember_web_token(&app, &client_id, &token);
    Ok(())
}

const WEB_LOGIN_SCOPES: &[&str] = &[
    "streaming",
    "user-read-email",
    "user-read-private",
    "user-read-playback-state",
    "user-modify-playback-state",
    "playlist-read-private",
    "playlist-read-collaborative",
    "user-library-read",
    "user-top-read",
    "user-read-recently-played",
    // making and changing playlists, saving songs and other people's playlists
    "playlist-modify-public",
    "playlist-modify-private",
    "user-library-modify",
    "user-follow-modify",
];

/// The web player token, for Spotify Web API calls made from Rust.
pub(crate) async fn web_access_token(app: &AppHandle) -> Result<String, String> {
    Ok(oauth_web_token(app).await?.access_token)
}

#[tauri::command]
pub async fn web_token(app: AppHandle) -> Result<WebToken, String> {
    oauth_web_token(&app).await
}


// ---------------- "Normalize volume" setting ----------------

fn normalize_file(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("normalize-volume"))
}

fn normalize_enabled(app: &AppHandle) -> bool {
    normalize_file(app).map(|f| f.exists()).unwrap_or(false)
}

#[tauri::command]
pub fn get_normalize(app: AppHandle) -> bool {
    normalize_enabled(&app)
}

/// Turns volume normalization on or off. It applies to Kickgate's own player
/// (librespot) from the next start; Spotify's web player has no such option.
#[tauri::command]
pub fn set_normalize(app: AppHandle, on: bool) -> Result<(), String> {
    let file = normalize_file(&app).ok_or("no app folder")?;
    if on {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(file, "on").map_err(|e| e.to_string())
    } else {
        let _ = std::fs::remove_file(file);
        Ok(())
    }
}

// ---------------- Spotify's own radio (via the librespot session) ----------------

/// A song suggested by Spotify's radio, with what the UI needs to show and play it.
#[derive(Serialize)]
pub struct RadioSong {
    pub(crate) uri: String,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) artists: Vec<RadioArtist>,
    pub(crate) album: String,
    pub(crate) duration_ms: u32,
    pub(crate) cover_url: Option<String>,
}

#[derive(Serialize)]
pub struct RadioArtist {
    pub(crate) id: String,
    pub(crate) name: String,
}

fn collect_track_uris(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::String(s) if s.starts_with("spotify:track:") => {
            if !out.contains(s) {
                out.push(s.clone());
            }
        }
        serde_json::Value::Array(a) => a.iter().for_each(|x| collect_track_uris(x, out)),
        serde_json::Value::Object(o) => o.values().for_each(|x| collect_track_uris(x, out)),
        _ => {}
    }
}

/// Spotify's own song radio for a track (what the official app plays after it),
/// in Spotify's order. Used as one signal among others by Kickgate's radio.
#[tauri::command]
pub async fn spotify_radio(
    input: String,
    count: Option<usize>,
    state: State<'_, PlayerState>,
) -> Result<Vec<RadioSong>, String> {
    let uri = parse_track(&input).ok_or("That is not a Spotify track link.")?;
    let session = with_engine(&state, |e| e.session.clone()).await?;
    let seed = uri.to_uri().map_err(|e| e.to_string())?;
    let count = count.unwrap_or(40).min(50);
    let body = match session
        .spclient()
        .get_apollo_station("stations", &seed, Some(count), vec![], false)
        .await
    {
        Ok(b) => b,
        Err(first) => session
            .spclient()
            .get_radio_for_track(&uri)
            .await
            .map_err(|second| format!("Spotify radio is not available: {first}; {second}"))?,
    };
    let json: serde_json::Value =
        serde_json::from_slice(&body).map_err(|e| format!("Unexpected Spotify radio answer: {e}"))?;
    let mut uris = Vec::new();
    collect_track_uris(&json, &mut uris);
    uris.retain(|u| u != &seed);
    uris.truncate(count);

    let mut songs = Vec::new();
    for u in uris {
        let Some(track_uri) = parse_track(&u) else { continue };
        let Ok(t) = SpotifyTrack::get(&session, &track_uri).await else { continue };
        let id = match &track_uri {
            SpotifyUri::Track { id } => id.to_base62().unwrap_or_default(),
            _ => continue,
        };
        let artists = t
            .artists
            .iter()
            .filter_map(|a| match &a.id {
                SpotifyUri::Artist { id } => Some(RadioArtist {
                    id: id.to_base62().ok()?,
                    name: a.name.clone(),
                }),
                _ => None,
            })
            .collect();
        let cover_url = t
            .album
            .covers
            .iter()
            .filter(|c| c.width <= 320)
            .max_by_key(|c| c.width)
            .or_else(|| t.album.covers.first())
            .and_then(|c| c.id.to_base16().ok())
            .map(|hex| format!("https://i.scdn.co/image/{hex}"));
        songs.push(RadioSong {
            uri: u,
            id,
            name: t.name,
            artists,
            album: t.album.name,
            duration_ms: t.duration.max(0) as u32,
            cover_url,
        });
    }
    Ok(songs)
}

#[cfg(test)]
mod tests {
    use super::parse_track;

    #[test]
    fn parses_links_uris_and_ids() {
        let id = "4uLU6hMCjMI75M1A2tKUQC";
        assert!(parse_track(&format!("spotify:track:{id}")).is_some());
        assert!(parse_track(&format!("https://open.spotify.com/track/{id}?si=abc123")).is_some());
        assert!(parse_track(&format!("https://open.spotify.com/intl-de/track/{id}")).is_some());
        assert!(parse_track(id).is_some());
        assert!(parse_track("https://open.spotify.com/album/4uLU6hMCjMI75M1A2tKUQC").is_none());
        assert!(parse_track("hello").is_none());
    }
}
