//! Spotify Web API from Rust: song types and an authenticated GET.
//! Uses the same token as the web player (the user's own Spotify app).

use crate::Ctx;
use std::time::Duration;

use kickgate_core::model::Artist;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::sp_limit;

/// A song as the page knows it.
#[derive(Serialize, Deserialize, Clone)]
pub struct UiTrack {
    pub id: String,
    #[serde(default)]
    pub uri: String,
    pub name: String,
    pub artists: Vec<Artist>,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub duration_ms: u32,
    #[serde(default, rename = "coverUrl")]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub isrc: Option<String>,
}

#[derive(Deserialize, Clone)]
pub struct SpTrack {
    pub id: String,
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub duration_ms: u32,
    pub artists: Vec<Artist>,
    #[serde(default)]
    pub album: Option<SpAlbum>,
    #[serde(default)]
    pub is_local: bool,
    #[serde(default)]
    pub external_ids: Option<ExternalIds>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
}
#[derive(Deserialize, Clone)]
pub struct ExternalIds {
    #[serde(default)]
    pub isrc: Option<String>,
}
#[derive(Deserialize, Clone)]
pub struct SpAlbum {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub images: Vec<SpImage>,
}
#[derive(Deserialize, Clone)]
pub struct SpImage {
    pub url: String,
    #[serde(default)]
    pub width: Option<u32>,
}

impl SpTrack {
    pub fn ui(&self) -> UiTrack {
        let album = self.album.as_ref();
        let cover = album.and_then(|a| {
            a.images.iter().filter(|i| i.width.unwrap_or(0) <= 320).max_by_key(|i| i.width.unwrap_or(0)).or(a.images.first()).map(|i| i.url.clone())
        });
        UiTrack {
            id: crate::radio_build::ui_id(&self.id, &self.uri),
            uri: self.uri.clone(),
            name: self.name.clone(),
            artists: self.artists.clone(),
            album: album.map(|a| a.name.clone()).unwrap_or_default(),
            duration_ms: self.duration_ms,
            cover_url: cover,
            isrc: self.external_ids.as_ref().and_then(|e| e.isrc.clone()),
        }
    }
}


/// Smallest picture at least 300 px wide (or the biggest there is).
pub fn best_image(images: &[SpImage]) -> Option<String> {
    images.iter().filter(|i| i.width.unwrap_or(640) >= 300).min_by_key(|i| i.width.unwrap_or(640)).or(images.first()).map(|i| i.url.clone())
}

pub struct Api {
    client: reqwest::Client,
    token: String,
}

/// One client for every Spotify call: connections are reused, and ones that sat
/// idle are dropped before Spotify closes them (a closed one gave "error sending request").
pub(crate) fn shared_client() -> reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .pool_idle_timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default()
    })
    .clone()
}

impl Api {
    pub async fn new(app: &Ctx) -> Result<Api, String> {
        let token = crate::player::web_access_token(app).await?;
        Ok(Api { client: shared_client(), token })
    }

    /// GET https://api.spotify.com/v1{path}.
    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        self.get_with(path, &[]).await
    }

    /// GET with query parameters (encoded for you). Follows Spotify's shared
    /// "slow down" clock (sp_limit.rs): a short wait is waited out once, a long one
    /// is reported as "LIMIT:<seconds>" so the page can show a countdown.
    pub async fn get_with<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, String> {
        let short = Duration::from_secs(10);
        for attempt in 0..2 {
            if let Some(wait) = sp_limit::wait_left() {
                if wait > short || attempt > 0 {
                    return Err(format!("LIMIT:{}", sp_limit::secs_left().max(1)));
                }
                tokio::time::sleep(wait).await;
            }
            sp_limit::record();
            let url = format!("https://api.spotify.com/v1{path}");
            let send = || self.client.get(&url).query(query).bearer_auth(&self.token).send();
            // a dropped connection gets one more try on a fresh one
            let r = match send().await {
                Ok(r) => r,
                Err(first) => {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    send().await.map_err(|e| {
                        let msg = crate::why(&e);
                        eprintln!("[spotify] {} failed twice: {} / {msg}", path.split('?').next().unwrap_or(path), crate::why(&first));
                        msg
                    })?
                }
            };
            if r.status().as_u16() == 429 {
                sp_limit::hit(sp_limit::retry_after(r.headers()));
                continue;
            }
            // 502/503: Spotify is briefly overloaded; one more try after a short pause
            if matches!(r.status().as_u16(), 502 | 503) && attempt == 0 {
                tokio::time::sleep(Duration::from_millis(900)).await;
                continue;
            }
            if !r.status().is_success() {
                return Err(format!("{} {}", r.status().as_u16(), path.split('?').next().unwrap_or(path)));
            }
            return r.json().await.map_err(|e| e.to_string());
        }
        Err(format!("LIMIT:{}", sp_limit::secs_left().max(1)))
    }

    /// GET a full URL Spotify gave us (the `next` page of a list).
    pub async fn get_url<T: DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        let path = url.strip_prefix("https://api.spotify.com/v1").unwrap_or(url);
        self.get(path).await
    }

    /// PUT/POST/DELETE to the Web API (start a song on Kickgate's player, save to
    /// Liked Songs...). Returns the answer's JSON, or `null` when there is none.
    /// Errors start with the HTTP status, e.g. "404 /me/player/play".
    pub async fn send(&self, method: reqwest::Method, path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
        let mut req = self.client.request(method, format!("https://api.spotify.com/v1{path}")).bearer_auth(&self.token);
        req = match body {
            Some(b) => req.json(&b),
            None => req.header(reqwest::header::CONTENT_LENGTH, 0),
        };
        let r = req.send().await.map_err(|e| e.to_string())?;
        let status = r.status().as_u16();
        if status == 429 {
            sp_limit::hit(sp_limit::retry_after(r.headers()));
        }
        if !r.status().is_success() {
            return Err(format!("{status} {}", path.split('?').next().unwrap_or(path)));
        }
        let text = r.text().await.unwrap_or_default();
        Ok(serde_json::from_str(&text).unwrap_or(serde_json::Value::Null))
    }
}

// ---------- search (what you type in the search bar) ----------
// Answers are remembered for half an hour, so typing the same thing again, going
// back, or the page re-drawing never asks Spotify twice.

const SEARCH_TTL: Duration = Duration::from_secs(30 * 60);
const SEARCH_CACHE_MAX: usize = 300;

struct Cached {
    at: std::time::Instant,
    answer: serde_json::Value,
}

fn search_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, Cached>> {
    static C: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Cached>>> = std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

/// Songs and playlists for a search. Returns Spotify's answer as it is (the page
/// already knows its shape). On Spotify's limit the error is "LIMIT:<seconds>".
pub async fn spotify_search(app: Ctx, q: String) -> Result<serde_json::Value, String> {
    let q: String = q.trim().chars().take(240).collect(); // Spotify refuses queries over 250 characters
    if q.is_empty() {
        return Ok(serde_json::json!({}));
    }
    let key = q.to_lowercase();
    {
        let cache = search_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.get(&key).filter(|c| c.at.elapsed() < SEARCH_TTL) {
            return Ok(c.answer.clone());
        }
    }
    if sp_limit::wait_left().is_some() {
        return Err(format!("LIMIT:{}", sp_limit::secs_left().max(1)));
    }
    let api = Api::new(&app).await?;
    // Spotify allows at most 10 results per search for new developer apps.
    let answer: serde_json::Value =
        api.get_with("/search", &[("type", "track,playlist"), ("limit", "10"), ("market", "from_token"), ("q", q.as_str())]).await?;
    let mut cache = search_cache().lock().unwrap_or_else(|e| e.into_inner());
    if cache.len() >= SEARCH_CACHE_MAX {
        cache.retain(|_, c| c.at.elapsed() < SEARCH_TTL);
        if cache.len() >= SEARCH_CACHE_MAX {
            if let Some(oldest) = cache.iter().min_by_key(|(_, c)| c.at).map(|(k, _)| k.clone()) {
                cache.remove(&oldest);
            }
        }
    }
    cache.insert(key, Cached { at: std::time::Instant::now(), answer: answer.clone() });
    Ok(answer)
}
