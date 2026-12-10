//! Tidal from Rust: login, your playlists and favorites, search, and where a
//! song's audio is. Playing it is in `tidal_player.rs`.
//!
//! Tidal gives other apps only 30-second previews through its public developer
//! program, so this talks to the same API Tidal's own apps use. That needs a
//! Client ID (and secret) of a Tidal app that may log in with a code. Kickgate
//! does NOT ship one: each user pastes their own in Settings (docs/TIDAL.md).
//! This is against Tidal's developer terms; the user decided to accept that.
//!
//! Login works like on a TV: Kickgate shows a short code, you open
//! link.tidal.com in the browser, log in and type the code.
//!
//! Saved in `tidal.json` in the app's data folder (not in the page store, so
//! the hidden Spotify page never sees it).

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use kickgate_core::model::Artist;
use kickgate_core::source::tidal_uri;
use kickgate_core::tidal::{self as td, Quality, Stream, TdPlaylist, TdTrack};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::library::{Playlist, SearchResult};
use crate::spotify::UiTrack;
use crate::Ctx;

const AUTH: &str = "https://auth.tidal.com/v1/oauth2";
const API: &str = "https://api.tidal.com/v1";
const SCOPE: &str = "r_usr w_usr w_sub";
const MAX_PLAYLISTS: usize = 500;
const MAX_SONGS: usize = 2000;

#[derive(Serialize, Deserialize, Default, Clone)]
struct Saved {
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret: String,
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    /// unix seconds
    #[serde(default)]
    expires_at: u64,
    #[serde(default)]
    user_id: u64,
    #[serde(default)]
    country: String,
    #[serde(default)]
    username: String,
}

static STATE: Mutex<Option<Saved>> = Mutex::new(None);
/// Only one token refresh at a time.
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn file(ctx: &Ctx) -> PathBuf {
    ctx.data_dir().join("tidal.json")
}

fn load(ctx: &Ctx) -> Saved {
    let mut st = STATE.lock().unwrap();
    if st.is_none() {
        let saved = std::fs::read_to_string(file(ctx)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        *st = Some(saved);
    }
    st.clone().unwrap_or_default()
}

fn save(ctx: &Ctx, s: Saved) -> Result<(), String> {
    let json = serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?;
    let path = file(ctx);
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    *STATE.lock().unwrap() = Some(s);
    Ok(())
}

fn now() -> u64 {
    crate::storage::now() / 1000
}

fn client() -> reqwest::Client {
    crate::spotify::shared_client()
}

// ---------- status and settings ----------

#[derive(Serialize, Clone, Debug)]
pub struct Status {
    pub client_id: String,
    pub has_secret: bool,
    pub connected: bool,
    pub username: String,
    pub country: String,
}

pub fn status(ctx: &Ctx) -> Status {
    let s = load(ctx);
    Status {
        has_secret: !s.client_secret.is_empty(),
        connected: !s.refresh_token.is_empty() || (!s.access_token.is_empty() && s.expires_at > now()),
        username: s.username,
        country: s.country,
        client_id: s.client_id,
    }
}

/// Forgets the Tidal login (the Client ID stays).
pub fn log_out(ctx: &Ctx) -> Result<(), String> {
    let s = load(ctx);
    save(ctx, Saved { client_id: s.client_id, client_secret: s.client_secret, ..Default::default() })
}

/// Opens the guide that explains where a Tidal Client ID comes from.
pub fn open_guide() -> Result<(), String> {
    open::that_detached("https://github.com/F1Grass/Kickgate/blob/main/docs/TIDAL.md").map_err(|e| format!("Could not open the browser: {e}"))
}

// ---------- login with a code ----------

#[derive(Serialize, Clone, Debug)]
pub struct LoginCode {
    /// what you type on Tidal's page, e.g. "ABCDE"
    pub user_code: String,
    /// the page to open (the code is already filled in)
    pub url: String,
    device_code: String,
    interval: u64,
    expires_in: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceAuth {
    device_code: String,
    user_code: String,
    #[serde(default)]
    verification_uri: String,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    interval: u64,
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    user: Option<TokenUser>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenUser {
    #[serde(default)]
    user_id: u64,
    #[serde(default)]
    country_code: Option<String>,
    #[serde(default)]
    username: Option<String>,
}

fn with_https(u: &str) -> String {
    if u.starts_with("http") {
        u.to_string()
    } else {
        format!("https://{u}")
    }
}

/// Step 1: saves the Client ID/secret, asks Tidal for a code and opens its login page.
pub async fn login_start(ctx: Ctx, client_id: String, client_secret: String) -> Result<LoginCode, String> {
    let (client_id, client_secret) = (client_id.trim().to_string(), client_secret.trim().to_string());
    if client_id.is_empty() {
        return Err("Paste a Tidal Client ID first (see the Tidal guide)".into());
    }
    let mut s = load(&ctx);
    if s.client_id != client_id {
        s = Saved::default(); // a different app: the old login is no use
    }
    s.client_id = client_id.clone();
    if !client_secret.is_empty() {
        s.client_secret = client_secret;
    }
    save(&ctx, s)?;
    let r = client()
        .post(format!("{AUTH}/device_authorization"))
        .form(&[("client_id", client_id.as_str()), ("scope", SCOPE)])
        .send()
        .await
        .map_err(|e| format!("Tidal couldn't be reached: {}", crate::why(&e)))?;
    if !r.status().is_success() {
        let code = r.status().as_u16();
        let body = r.text().await.unwrap_or_default();
        return Err(format!("Tidal refused this Client ID ({code}). It must be an app that may log in with a code. {}", short(&body)));
    }
    let d: DeviceAuth = r.json().await.map_err(|e| e.to_string())?;
    let url = with_https(d.verification_uri_complete.as_deref().unwrap_or(&d.verification_uri));
    let _ = open::that_detached(&url);
    Ok(LoginCode { user_code: d.user_code, url, device_code: d.device_code, interval: d.interval.max(2), expires_in: d.expires_in.max(60) })
}

/// Step 2: waits until you typed the code on Tidal's page (or it expires).
pub async fn login_wait(ctx: Ctx, code: LoginCode) -> Result<Status, String> {
    let s = load(&ctx);
    let deadline = now() + code.expires_in;
    let mut interval = code.interval;
    while now() < deadline {
        tokio::time::sleep(Duration::from_secs(interval)).await;
        let mut form = vec![
            ("client_id", s.client_id.as_str()),
            ("device_code", code.device_code.as_str()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("scope", SCOPE),
        ];
        if !s.client_secret.is_empty() {
            form.push(("client_secret", s.client_secret.as_str()));
        }
        let r = match client().post(format!("{AUTH}/token")).form(&form).send().await {
            Ok(r) => r,
            Err(_) => continue, // a network blip: ask again
        };
        if r.status().is_success() {
            let t: TokenAnswer = r.json().await.map_err(|e| e.to_string())?;
            store_token(&ctx, t)?;
            return Ok(status(&ctx));
        }
        let body: Value = r.json().await.unwrap_or_default();
        let err = body.get("error").and_then(Value::as_str).unwrap_or("");
        if err == "slow_down" {
            interval += 2;
        }
        if !td::login_pending(err) {
            let desc = body.get("error_description").and_then(Value::as_str).unwrap_or(err);
            return Err(format!("Tidal login failed: {desc}"));
        }
    }
    Err("The Tidal code expired. Press Connect again".into())
}

fn store_token(ctx: &Ctx, t: TokenAnswer) -> Result<(), String> {
    let mut s = load(ctx);
    s.access_token = t.access_token;
    if let Some(r) = t.refresh_token.filter(|r| !r.is_empty()) {
        s.refresh_token = r;
    }
    s.expires_at = now() + t.expires_in.max(60);
    if let Some(u) = t.user {
        if u.user_id != 0 {
            s.user_id = u.user_id;
        }
        if let Some(c) = u.country_code.filter(|c| !c.is_empty()) {
            s.country = c;
        }
        if let Some(n) = u.username.filter(|n| !n.is_empty()) {
            s.username = n;
        }
    }
    save(ctx, s)
}

/// A valid access token, refreshed when it is about to run out.
async fn token(ctx: &Ctx) -> Result<Saved, String> {
    let s = load(ctx);
    if !s.access_token.is_empty() && s.expires_at > now() + 60 {
        return Ok(s);
    }
    let _one = REFRESH.lock().await;
    let s = load(ctx);
    if !s.access_token.is_empty() && s.expires_at > now() + 60 {
        return Ok(s);
    }
    if s.refresh_token.is_empty() {
        return Err("Connect Tidal first (Settings > Account)".into());
    }
    let mut form = vec![
        ("client_id", s.client_id.as_str()),
        ("refresh_token", s.refresh_token.as_str()),
        ("grant_type", "refresh_token"),
        ("scope", SCOPE),
    ];
    if !s.client_secret.is_empty() {
        form.push(("client_secret", s.client_secret.as_str()));
    }
    let r = client()
        .post(format!("{AUTH}/token"))
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("Tidal couldn't be reached: {}", crate::why(&e)))?;
    if !r.status().is_success() {
        let code = r.status().as_u16();
        if code == 400 || code == 401 {
            let _ = log_out(ctx);
            return Err("The Tidal login ran out. Connect Tidal again in Settings".into());
        }
        return Err(format!("Tidal login refresh failed ({code})"));
    }
    let t: TokenAnswer = r.json().await.map_err(|e| e.to_string())?;
    store_token(ctx, t)?;
    Ok(load(ctx))
}

fn short(s: &str) -> String {
    s.chars().take(200).collect()
}

/// GET https://api.tidal.com/v1{path} with your country added.
async fn get<T: DeserializeOwned>(ctx: &Ctx, path: &str, query: &[(&str, String)]) -> Result<T, String> {
    let s = token(ctx).await?;
    let country = if s.country.is_empty() { "US".to_string() } else { s.country.clone() };
    let mut q: Vec<(&str, String)> = vec![("countryCode", country)];
    q.extend(query.iter().cloned());
    let r = client()
        .get(format!("{API}{path}"))
        .query(&q)
        .bearer_auth(&s.access_token)
        .send()
        .await
        .map_err(|e| format!("Tidal couldn't be reached: {}", crate::why(&e)))?;
    let code = r.status().as_u16();
    if code == 401 {
        // token refused early: next call refreshes
        let mut s = load(ctx);
        s.expires_at = 0;
        let _ = save(ctx, s);
    }
    if !r.status().is_success() {
        let body = r.text().await.unwrap_or_default();
        return Err(format!("{code} Tidal: {}", short(&body)));
    }
    r.json().await.map_err(|e| format!("Tidal's answer could not be read: {e}"))
}

fn user_id(ctx: &Ctx) -> Result<u64, String> {
    let s = load(ctx);
    if s.user_id == 0 {
        return Err("Connect Tidal first (Settings > Account)".into());
    }
    Ok(s.user_id)
}

// ---------- songs, playlists, search ----------

/// A Tidal song in the shape the app uses. Tidal artists are matched to the
/// community AI list by name (the list holds Spotify IDs).
pub fn ui_track(t: &TdTrack, ai_names: &std::collections::HashMap<String, String>) -> UiTrack {
    UiTrack {
        id: format!("tidal-{}", t.id),
        uri: tidal_uri(&t.id.to_string()),
        name: t.full_title(),
        artists: t
            .artists
            .iter()
            .map(|a| Artist { id: ai_names.get(&a.name.trim().to_lowercase()).cloned().unwrap_or_else(|| format!("tidal-{}", a.id)), name: a.name.clone() })
            .collect(),
        album: t.album.as_ref().map(|a| a.title.clone()).unwrap_or_default(),
        duration_ms: t.duration.saturating_mul(1000),
        cover_url: t.cover_url(),
        isrc: t.isrc.clone(),
    }
}

fn playlist(p: &TdPlaylist) -> Playlist {
    Playlist {
        id: p.uuid.clone(),
        name: p.title.clone(),
        owner: p.creator.as_ref().and_then(|c| c.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Tidal".into()),
        total: p.number_of_tracks,
        cover_url: p.cover_url(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    #[serde(default = "Vec::new")]
    items: Vec<T>,
    #[serde(default)]
    total_number_of_items: u32,
}

/// Favorites wrap each song: `{ "item": {...} }`.
#[derive(Deserialize)]
struct Fav<T> {
    item: Option<T>,
}

fn tracks_from(values: Vec<Value>) -> Vec<UiTrack> {
    let ai_names = crate::filters::ai_artist_names();
    values
        .into_iter()
        .map(|v| v.get("item").cloned().unwrap_or(v))
        .filter_map(|v| serde_json::from_value::<TdTrack>(v).ok())
        .filter(|t| t.playable())
        .map(|t| ui_track(&t, &ai_names))
        .collect()
}

/// "My favorite songs" first, then your playlists.
pub async fn playlists(ctx: &Ctx) -> Result<Vec<Playlist>, String> {
    let uid = user_id(ctx)?;
    let fav: Page<Value> = get(ctx, &format!("/users/{uid}/favorites/tracks"), &[("limit", "1".into())]).await?;
    let mut out = vec![Playlist { id: "liked".into(), name: "My favorite songs".into(), owner: "You".into(), total: fav.total_number_of_items, cover_url: None }];
    let mut offset = 0;
    loop {
        let page: Page<Value> = get(ctx, &format!("/users/{uid}/playlists"), &[("limit", "50".into()), ("offset", offset.to_string())]).await?;
        let n = page.items.len();
        out.extend(page.items.into_iter().filter_map(|v| serde_json::from_value::<TdPlaylist>(v).ok()).map(|p| playlist(&p)));
        offset += n;
        if n == 0 || offset >= page.total_number_of_items as usize || out.len() >= MAX_PLAYLISTS {
            break;
        }
    }
    // playlists you added from others
    if let Ok(page) = get::<Page<Fav<TdPlaylist>>>(ctx, &format!("/users/{uid}/favorites/playlists"), &[("limit", "50".into())]).await {
        for p in page.items.into_iter().filter_map(|f| f.item) {
            if !out.iter().any(|o| o.id == p.uuid) {
                out.push(playlist(&p));
            }
        }
    }
    Ok(out)
}

/// The songs of a playlist ("liked" = favorites), page by page.
pub async fn playlist_tracks_paged(ctx: &Ctx, id: &str, mut on_page: impl FnMut(Vec<UiTrack>)) -> Result<(), String> {
    let path = if id == "liked" {
        format!("/users/{}/favorites/tracks", user_id(ctx)?)
    } else {
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("unknown playlist".into());
        }
        format!("/playlists/{id}/tracks")
    };
    let mut offset = 0usize;
    loop {
        let mut q = vec![("limit", "100".to_string()), ("offset", offset.to_string())];
        if id == "liked" {
            q.push(("order", "DATE".into()));
            q.push(("orderDirection", "DESC".into()));
        }
        let page: Page<Value> = get(ctx, &path, &q).await?;
        let n = page.items.len();
        on_page(tracks_from(page.items));
        offset += n;
        if n == 0 || offset >= page.total_number_of_items as usize || offset >= MAX_SONGS {
            break;
        }
    }
    Ok(())
}

pub async fn search(ctx: &Ctx, q: &str) -> Result<SearchResult, String> {
    let v: Value = get(ctx, "/search", &[("query", q.to_string()), ("types", "TRACKS,PLAYLISTS".into()), ("limit", "25".into())]).await?;
    let items = |kind: &str| v.get(kind).and_then(|k| k.get("items")).and_then(Value::as_array).cloned().unwrap_or_default();
    let tracks = tracks_from(items("tracks"));
    let playlists = items("playlists").into_iter().filter_map(|p| serde_json::from_value::<TdPlaylist>(p).ok()).map(|p| playlist(&p)).collect();
    Ok(SearchResult { tracks, playlists })
}

/// Your name on Tidal ("" if unknown).
pub fn display_name(ctx: &Ctx) -> String {
    load(ctx).username
}

// ---------- where the audio is ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaybackInfo {
    #[serde(default)]
    asset_presentation: String,
    #[serde(default)]
    audio_quality: String,
    #[serde(default)]
    manifest_mime_type: String,
    #[serde(default)]
    manifest: String,
}

/// The audio address of a song: lossless FLAC when Tidal gives it unprotected,
/// otherwise the best unprotected quality below it.
pub async fn stream(ctx: &Ctx, track_id: &str) -> Result<(Stream, String), String> {
    if !track_id.chars().all(|c| c.is_ascii_digit()) {
        return Err("unknown Tidal song".into());
    }
    let mut last = String::new();
    for q in [Quality::Lossless, Quality::High] {
        let info: PlaybackInfo = get(
            ctx,
            &format!("/tracks/{track_id}/playbackinfopostpaywall"),
            &[("audioquality", q.api_name().into()), ("playbackmode", "STREAM".into()), ("assetpresentation", "FULL".into())],
        )
        .await?;
        if info.asset_presentation == "PREVIEW" {
            return Err("Tidal only allows a 30-second preview here. Check your Tidal subscription, or use a Client ID that may play full songs".into());
        }
        match td::parse_manifest(&info.manifest_mime_type, &info.manifest) {
            Ok(s) => return Ok((s, info.audio_quality)),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}
