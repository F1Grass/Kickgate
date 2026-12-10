//! Last.fm scrobbling: tells Last.fm which songs you listened to.
//!
//! Login (no password goes through Kickgate): Kickgate asks Last.fm for a token,
//! opens Last.fm's page where you allow Kickgate, and then asks every few
//! seconds whether you did. The session key it gets is saved on your computer.
//!
//! Last.fm needs an API key and secret for every app. A release build can carry
//! Kickgate's own (KICKGATE_LASTFM_KEY / KICKGATE_LASTFM_SECRET at build time);
//! otherwise you paste your own, made for free at last.fm/api/account/create.

use crate::storage::{self, Storage};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const API: &str = "https://ws.audioscrobbler.com/2.0/";
const STORE_KEY: &str = "kickgate-lastfm";
const AGENT: &str = concat!("Kickgate/", env!("CARGO_PKG_VERSION"), " (https://github.com/F1Grass/Kickgate)");

/// What is saved: your own API key (if any) and the session after login.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Saved {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub session: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug)]
pub struct Keys {
    pub key: String,
    pub secret: String,
}

pub fn saved(storage: &Storage) -> Saved {
    storage.get(STORE_KEY).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
}

pub fn save(storage: &Storage, s: &Saved) -> Result<(), String> {
    storage::store_set(storage, STORE_KEY.into(), serde_json::to_string(s).map_err(|e| e.to_string())?)
}

/// Kickgate's own key, if this build has one.
pub fn built_in() -> Option<Keys> {
    match (option_env!("KICKGATE_LASTFM_KEY"), option_env!("KICKGATE_LASTFM_SECRET")) {
        (Some(k), Some(s)) if !k.is_empty() && !s.is_empty() => Some(Keys { key: k.into(), secret: s.into() }),
        _ => None,
    }
}

/// The keys to use: your own if you pasted them, else the built-in ones.
pub fn keys(s: &Saved) -> Option<Keys> {
    if !s.key.trim().is_empty() && !s.secret.trim().is_empty() {
        return Some(Keys { key: s.key.trim().into(), secret: s.secret.trim().into() });
    }
    built_in()
}

/// Last.fm's signature: md5 of every parameter (sorted, name + value) plus the secret.
pub fn sign(params: &[(&str, String)], secret: &str) -> String {
    let mut p: Vec<&(&str, String)> = params.iter().filter(|(k, _)| *k != "format" && *k != "callback").collect();
    p.sort_by(|a, b| a.0.cmp(b.0));
    let mut text: String = p.iter().map(|(k, v)| format!("{k}{v}")).collect();
    text.push_str(secret);
    format!("{:x}", md5::compute(text.as_bytes()))
}

/// Last.fm counts a song when it is longer than 30 seconds and was played for
/// half its length or 4 minutes, whichever comes first.
pub fn should_scrobble(played_ms: u32, duration_ms: u32) -> bool {
    duration_ms > 30_000 && played_ms >= (duration_ms / 2).min(240_000)
}

async fn call(keys: &Keys, method: &str, mut params: Vec<(&str, String)>, post: bool) -> Result<Value, (i64, String)> {
    params.push(("method", method.into()));
    params.push(("api_key", keys.key.clone()));
    let sig = sign(&params, &keys.secret);
    params.push(("api_sig", sig));
    params.push(("format", "json".into()));
    let c = reqwest::Client::builder()
        .user_agent(AGENT)
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| (0, e.to_string()))?;
    let req = if post { c.post(API).form(&params) } else { c.get(API).query(&params) };
    let r = req.send().await.map_err(|e| (0, e.to_string()))?;
    let v: Value = r.json().await.map_err(|e| (0, e.to_string()))?;
    if let Some(code) = v.get("error").and_then(|e| e.as_i64()) {
        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("Last.fm error").to_string();
        return Err((code, msg));
    }
    Ok(v)
}

/// Step 1 of the login: a token and the page where you allow Kickgate.
pub async fn start_login(keys: &Keys) -> Result<(String, String), String> {
    let v = call(keys, "auth.getToken", vec![], false).await.map_err(|e| e.1)?;
    let token = v.get("token").and_then(|t| t.as_str()).ok_or("Last.fm sent no token")?.to_string();
    let url = format!("https://www.last.fm/api/auth/?api_key={}&token={}", keys.key, token);
    Ok((token, url))
}

/// Step 2: `Ok(None)` while you haven't allowed Kickgate yet, then your name and session key.
pub async fn finish_login(keys: &Keys, token: &str) -> Result<Option<(String, String)>, String> {
    match call(keys, "auth.getSession", vec![("token", token.to_string())], false).await {
        Ok(v) => {
            let s = v.get("session").ok_or("Last.fm sent no session")?;
            let name = s.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string();
            let key = s.get("key").and_then(|n| n.as_str()).ok_or("Last.fm sent no session key")?.to_string();
            Ok(Some((name, key)))
        }
        // 14 = "this token has not been authorized" (yet)
        Err((14, _)) => Ok(None),
        Err((_, m)) => Err(m),
    }
}

/// Opens Last.fm's "allow Kickgate" page in the browser.
pub fn open_page(url: &str) -> Result<(), String> {
    open::that(url).map_err(|e| format!("Could not open the browser: {e}"))
}

/// A song as Last.fm wants it.
#[derive(Clone, Debug)]
pub struct Played {
    pub artist: String,
    pub track: String,
    pub album: String,
    pub duration_ms: u32,
    /// when it started (Unix seconds)
    pub started: u64,
}

fn song_params(p: &Played) -> Vec<(&'static str, String)> {
    let mut v = vec![("artist", p.artist.clone()), ("track", p.track.clone()), ("duration", (p.duration_ms / 1000).to_string())];
    if !p.album.is_empty() {
        v.push(("album", p.album.clone()));
    }
    v
}

pub async fn now_playing(keys: &Keys, session: &str, p: &Played) -> Result<(), String> {
    let mut params = song_params(p);
    params.push(("sk", session.to_string()));
    call(keys, "track.updateNowPlaying", params, true).await.map(|_| ()).map_err(|e| e.1)
}

pub async fn scrobble(keys: &Keys, session: &str, p: &Played) -> Result<(), String> {
    let mut params = song_params(p);
    params.push(("timestamp", p.started.to_string()));
    params.push(("sk", session.to_string()));
    call(keys, "track.scrobble", params, true).await.map(|_| ()).map_err(|e| e.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_sorts_params_and_skips_format() {
        let p = vec![("method", "auth.getToken".to_string()), ("api_key", "abc".to_string()), ("format", "json".to_string())];
        // md5("api_keyabcmethodauth.getTokensecret")
        assert_eq!(sign(&p, "secret"), format!("{:x}", md5::compute(b"api_keyabcmethodauth.getTokensecret")));
    }

    #[test]
    fn scrobbles_after_half_or_four_minutes() {
        assert!(!should_scrobble(20_000, 25_000)); // too short a song
        assert!(!should_scrobble(60_000, 200_000));
        assert!(should_scrobble(100_000, 200_000));
        assert!(should_scrobble(240_000, 900_000)); // 4 minutes of a long mix
    }
}
