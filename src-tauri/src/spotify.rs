//! Spotify Web API from Rust: song types and an authenticated GET.
//! Uses the same token as the web player (the user's own Spotify app).

use std::time::Duration;

use kickgate_core::model::Artist;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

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
            id: format!("sp-{}", self.id),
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

impl Api {
    pub async fn new(app: &AppHandle) -> Result<Api, String> {
        let token = crate::player::web_access_token(app).await?;
        let client = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().map_err(|e| e.to_string())?;
        Ok(Api { client, token })
    }

    /// GET https://api.spotify.com/v1{path}. One retry after a 429 ("too many requests").
    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        for attempt in 0..2 {
            let r = self.client.get(format!("https://api.spotify.com/v1{path}")).bearer_auth(&self.token).send().await.map_err(|e| e.to_string())?;
            if r.status().as_u16() == 429 && attempt == 0 {
                let wait = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(2u64).min(10);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }
            if !r.status().is_success() {
                return Err(format!("{} {}", r.status().as_u16(), path.split('?').next().unwrap_or(path)));
            }
            return r.json().await.map_err(|e| e.to_string());
        }
        Err("Spotify: too many requests".into())
    }
}
