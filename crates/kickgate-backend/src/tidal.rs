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
pub(crate) struct Saved {
    #[serde(default)]
    pub(crate) client_id: String,
    #[serde(default)]
    pub(crate) client_secret: String,
    #[serde(default)]
    pub(crate) access_token: String,
    #[serde(default)]
    pub(crate) refresh_token: String,
    /// unix seconds
    #[serde(default)]
    pub(crate) expires_at: u64,
    #[serde(default)]
    pub(crate) user_id: u64,
    #[serde(default)]
    pub(crate) country: String,
    #[serde(default)]
    pub(crate) username: String,
    /// "official" = a developer.tidal.com key logged in through the browser;
    /// "" = a key that logs in with a code
    #[serde(default)]
    pub(crate) kind: String,
}

static STATE: Mutex<Option<Saved>> = Mutex::new(None);
/// Only one token refresh at a time.
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn file(ctx: &Ctx) -> PathBuf {
    ctx.data_dir().join("tidal.json")
}

pub(crate) fn load(ctx: &Ctx) -> Saved {
    let mut st = STATE.lock().unwrap();
    if st.is_none() {
        let saved = std::fs::read_to_string(file(ctx)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        *st = Some(saved);
    }
    st.clone().unwrap_or_default()
}

pub(crate) fn save(ctx: &Ctx, s: Saved) -> Result<(), String> {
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

pub(crate) fn client() -> reqwest::Client {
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
    /// "official" (browser login: search and playlists) or "code" (plays songs)
    pub kind: String,
}

pub fn status(ctx: &Ctx) -> Status {
    let s = load(ctx);
    Status {
        has_secret: !s.client_secret.is_empty(),
        connected: !s.refresh_token.is_empty() || (!s.access_token.is_empty() && s.expires_at > now()),
        username: s.username,
        country: s.country,
        // known only after a successful login: "official" (browser) or "code"
        kind: if !s.kind.is_empty() {
            s.kind.clone()
        } else if !s.refresh_token.is_empty() {
            "code".into()
        } else {
            String::new()
        },
        client_id: s.client_id,
    }
}

/// Forgets the key and the login.
pub fn remove_key(ctx: &Ctx) -> Result<(), String> {
    save(ctx, Saved::default())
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

/// Returned by [`login_start`] when the key must log in through the browser
/// ([`login_browser`]) instead of with a code.
pub const BROWSER: &str = "BROWSER";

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
        if body.contains("Limited Input Device") {
            // an official developer.tidal.com key: it logs in through the browser instead
            return Err(BROWSER.into());
        }
        return Err(format!("Tidal refused this Client ID ({code}). {}", short(&body)));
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
            let mut s = load(&ctx);
            s.kind = "code".into();
            save(&ctx, s)?;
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

// ---------- login through the browser (official developer.tidal.com keys) ----------

/// Add exactly this as Redirect URI in your app on developer.tidal.com.
pub const REDIRECT: &str = "http://localhost:8899/tidal";
const PORT: u16 = 8899;
const OFFICIAL_SCOPE: &str = "user.read collection.read playlists.read search.read playback entitlements.read";

fn random_text(n: usize) -> Result<String, String> {
    use base64::Engine;
    let mut buf = vec![0u8; n];
    getrandom::getrandom(&mut buf).map_err(|e| e.to_string())?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf))
}

fn pkce_challenge(verifier: &str) -> String {
    use base64::Engine;
    use sha2::Digest;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = || b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match b[i] {
            b'+' => out.push(b' '),
            b'%' => match hex() {
                Some(v) => {
                    out.push(v);
                    i += 2;
                }
                None => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `code` and `state` from "GET /tidal?code=..&state=.. HTTP/1.1".
fn read_redirect(request_line: &str) -> (Option<String>, Option<String>, Option<String>) {
    let path = request_line.split_whitespace().nth(1).unwrap_or("");
    let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut code = None;
    let mut state = None;
    let mut error = None;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        match k {
            "code" => code = Some(percent_decode(v)),
            "state" => state = Some(percent_decode(v)),
            "error_description" => error = Some(percent_decode(v)),
            "error" if error.is_none() => error = Some(percent_decode(v)),
            _ => {}
        }
    }
    (code, state, error)
}

/// Waits (up to 5 minutes) for the browser to come back to localhost:8899
/// with Tidal's answer. Listens on both 127.0.0.1 and ::1, because browsers
/// may turn "localhost" into either.
/// Error of a browser login replaced by a newer press of Connect Tidal.
pub const SUPERSEDED: &str = "A newer Tidal login started";

/// Rises with every browser login; an older one still waiting stops and frees the port.
static LOGIN_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn wait_for_redirect(listeners: Vec<std::net::TcpListener>, generation: u64) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};
    let end = std::time::Instant::now() + Duration::from_secs(300);
    while std::time::Instant::now() < end {
        if LOGIN_GEN.load(std::sync::atomic::Ordering::SeqCst) != generation {
            return Err(SUPERSEDED.into());
        }
        for l in &listeners {
            if let Ok((mut stream, _)) = l.accept() {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut line = String::new();
                let _ = BufReader::new(&stream).read_line(&mut line);
                if !line.contains("/tidal") {
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                    continue;
                }
                let page = "<html><body style=\"font-family:sans-serif;background:#111;color:#eee;padding:40px\"><h2>Kickgate is connected to Tidal.</h2><p>You can close this tab.</p></body></html>";
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len()).as_bytes());
                return Ok(line);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("The Tidal login took too long. Press Connect Tidal again".into())
}

/// Logs in with an official developer.tidal.com key: the browser opens Tidal's
/// login page and comes back to http://localhost:8899/tidal.
pub async fn login_browser(ctx: Ctx) -> Result<Status, String> {
    let s = load(&ctx);
    if s.client_id.is_empty() {
        return Err("Paste a Tidal Client ID first".into());
    }
    // a login still waiting from an earlier press stops and frees the port
    let generation = LOGIN_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let mut listeners = Vec::new();
    for _ in 0..15 {
        for addr in [format!("127.0.0.1:{PORT}"), format!("[::1]:{PORT}")] {
            if let Ok(l) = std::net::TcpListener::bind(&addr) {
                let _ = l.set_nonblocking(true);
                listeners.push(l);
            }
        }
        if !listeners.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if listeners.is_empty() {
        return Err(format!("Port {PORT} is busy. Close the other program using it and try again"));
    }
    let verifier = random_text(48)?;
    let state = random_text(16)?;
    let q = [
        ("response_type", "code"),
        ("client_id", s.client_id.as_str()),
        ("redirect_uri", REDIRECT),
        ("scope", OFFICIAL_SCOPE),
        ("code_challenge_method", "S256"),
        ("code_challenge", &pkce_challenge(&verifier)),
        ("state", state.as_str()),
    ];
    let url = reqwest::Url::parse_with_params("https://login.tidal.com/authorize", &q).map_err(|e| e.to_string())?;
    open::that_detached(url.as_str()).map_err(|e| format!("Could not open the browser: {e}"))?;
    let line = tokio::task::spawn_blocking(move || wait_for_redirect(listeners, generation)).await.map_err(|e| e.to_string())??;
    let (code, got_state, error) = read_redirect(&line);
    if let Some(e) = error {
        return Err(format!("Tidal login failed: {e}"));
    }
    if got_state.as_deref() != Some(state.as_str()) {
        return Err("Tidal login failed (the answer didn't match). Try again".into());
    }
    let code = code.ok_or("Tidal sent no login code")?;
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("client_id", s.client_id.as_str()),
        ("code", code.as_str()),
        ("redirect_uri", REDIRECT),
        ("code_verifier", verifier.as_str()),
    ];
    if !s.client_secret.is_empty() {
        form.push(("client_secret", s.client_secret.as_str()));
    }
    let r = client().post(format!("{AUTH}/token")).form(&form).send().await.map_err(|e| format!("Tidal couldn't be reached: {}", crate::why(&e)))?;
    if !r.status().is_success() {
        let code = r.status().as_u16();
        let body = r.text().await.unwrap_or_default();
        return Err(format!("Tidal login failed ({code}): {}", short(&body)));
    }
    let v: Value = r.json().await.map_err(|e| e.to_string())?;
    let user_id = v.get("user_id").and_then(|u| u.as_u64().or_else(|| u.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
    let t: TokenAnswer = serde_json::from_value(v).map_err(|e| e.to_string())?;
    store_token(&ctx, t)?;
    let mut s = load(&ctx);
    s.kind = "official".into();
    if s.user_id == 0 {
        s.user_id = user_id;
    }
    save(&ctx, s)?;
    official_me(&ctx).await;
    Ok(status(&ctx))
}

/// Name, ID and country from Tidal's official API (best effort).
async fn official_me(ctx: &Ctx) {
    let Ok(s) = token(ctx).await else { return };
    let r = client().get("https://openapi.tidal.com/v2/users/me").bearer_auth(&s.access_token).header("Accept", "application/vnd.api+json").send().await;
    let Ok(r) = r else { return };
    let Ok(v) = r.json::<Value>().await else { return };
    let data = v.get("data").cloned().unwrap_or_default();
    let attr = data.get("attributes").cloned().unwrap_or_default();
    let mut s = load(ctx);
    if let Some(id) = data.get("id").and_then(Value::as_str).and_then(|i| i.parse().ok()) {
        s.user_id = id;
    }
    if let Some(c) = attr.get("country").and_then(Value::as_str) {
        s.country = c.to_string();
    }
    if let Some(n) = attr.get("username").or_else(|| attr.get("firstName")).and_then(Value::as_str) {
        s.username = n.to_string();
    }
    let _ = save(ctx, s);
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
pub(crate) async fn token(ctx: &Ctx) -> Result<Saved, String> {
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
    let scope = if s.kind == "official" { OFFICIAL_SCOPE } else { SCOPE };
    let mut form = vec![
        ("client_id", s.client_id.as_str()),
        ("refresh_token", s.refresh_token.as_str()),
        ("grant_type", "refresh_token"),
        ("scope", scope),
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

pub(crate) fn short(s: &str) -> String {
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
        eprintln!("[tidal] GET {path} -> {code}: {}", short(&body));
        return Err(format!("{code} Tidal: {}", short(&body)));
    }
    r.json().await.map_err(|e| format!("Tidal's answer could not be read: {e}"))
}

pub(crate) fn user_id(ctx: &Ctx) -> Result<u64, String> {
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
    if is_official(ctx) {
        return crate::tidal_v2::playlists(ctx).await;
    }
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
    if is_official(ctx) {
        return crate::tidal_v2::playlist_tracks_paged(ctx, id, on_page).await;
    }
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
    if is_official(ctx) {
        return crate::tidal_v2::search(ctx, q).await;
    }
    let v: Value = get(ctx, "/search", &[("query", q.to_string()), ("types", "TRACKS,PLAYLISTS".into()), ("limit", "25".into())]).await?;
    let items = |kind: &str| v.get(kind).and_then(|k| k.get("items")).and_then(Value::as_array).cloned().unwrap_or_default();
    let tracks = tracks_from(items("tracks"));
    let playlists = items("playlists").into_iter().filter_map(|p| serde_json::from_value::<TdPlaylist>(p).ok()).map(|p| playlist(&p)).collect();
    Ok(SearchResult { tracks, playlists })
}

/// Logged in with an official developer.tidal.com key: uses Tidal's official API.
pub(crate) fn is_official(ctx: &Ctx) -> bool {
    load(ctx).kind == "official"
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

/// Official developer.tidal.com keys: asks Tidal's official API what it gives.
/// Reports show it gives full songs only with protection (Widevine), which
/// Kickgate never decrypts; then this says so clearly instead of a vague error.
async fn official_stream(ctx: &Ctx, track_id: &str) -> Result<(Stream, String), String> {
    let s = token(ctx).await?;
    let country = if s.country.is_empty() { "US".to_string() } else { s.country.clone() };
    let r = client()
        .get(format!("https://openapi.tidal.com/v2/trackManifests/{track_id}"))
        .query(&[
            ("countryCode", country.as_str()),
            ("manifestType", "MPEG_DASH"),
            ("formats", "FLAC"),
            ("uriScheme", "DATA"),
            ("usage", "PLAYBACK"),
            ("adaptive", "false"),
        ])
        .bearer_auth(&s.access_token)
        .header("Accept", "application/vnd.api+json")
        .send()
        .await
        .map_err(|e| format!("Tidal couldn't be reached: {}", crate::why(&e)))?;
    let code = r.status().as_u16();
    let body = r.text().await.unwrap_or_default();
    eprintln!("[tidal] official manifest {code}: {}", short(&body));
    if code != 200 {
        return Err(format!("Tidal doesn't let this official key play songs ({code}). Kickgate needs a key that logs in with a code (see the Tidal guide)"));
    }
    let v: Value = serde_json::from_str(&body).unwrap_or_default();
    let attr = v.get("data").and_then(|d| d.get("attributes")).cloned().unwrap_or_default();
    if attr.get("trackPresentation").and_then(Value::as_str) == Some("PREVIEW") {
        return Err("Tidal gives this official key only 30-second previews".into());
    }
    if attr.get("drmData").is_some_and(|d| !d.is_null()) || body.contains("ContentProtection") {
        return Err("Tidal sends songs to this official key only protected (DRM). Kickgate plays only unprotected audio, natively. Use a key that logs in with a code (see the Tidal guide)".into());
    }
    Err("Tidal sent this official key unprotected audio in a format Kickgate can't play yet (DASH). Please tell the developers: this is good news".into())
}

/// The audio address of a song: lossless FLAC when Tidal gives it unprotected,
/// otherwise the best unprotected quality below it.
pub async fn stream(ctx: &Ctx, track_id: &str) -> Result<(Stream, String), String> {
    if !track_id.chars().all(|c| c.is_ascii_digit()) {
        return Err("unknown Tidal song".into());
    }
    if load(ctx).kind == "official" {
        return official_stream(ctx, track_id).await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_answer_reads() {
        let (code, state, err) = read_redirect("GET /tidal?code=ab%2Fc+d&state=xyz HTTP/1.1\r\n");
        assert_eq!(code.as_deref(), Some("ab/c d"));
        assert_eq!(state.as_deref(), Some("xyz"));
        assert!(err.is_none());
        let (code, _, err) = read_redirect("GET /tidal?error=access_denied&error_description=User%20said%20no HTTP/1.1");
        assert!(code.is_none());
        assert_eq!(err.as_deref(), Some("User said no"));
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn pkce_challenge_matches_the_rfc_example() {
        // RFC 7636 appendix B
        assert_eq!(pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }
}
