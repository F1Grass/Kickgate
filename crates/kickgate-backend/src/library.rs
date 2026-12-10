//! Your Spotify library from Rust: who you are, your playlists, Liked Songs and
//! the songs in a playlist. (The web window still does this in JavaScript; the
//! native window uses these.)

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::spotify::{best_image, Api, SpImage, SpTrack, UiTrack};
use crate::Ctx;

/// Most playlists / songs read, so a giant library can't stall the app.
const MAX_PLAYLISTS: usize = 500;
const MAX_SONGS: usize = 2000;

#[derive(Serialize, Clone, Debug)]
pub struct Playlist {
    /// Spotify's playlist ID, or "liked" for Liked Songs.
    pub id: String,
    pub name: String,
    pub owner: String,
    pub total: u32,
    pub cover_url: Option<String>,
}

#[derive(Deserialize)]
struct Page<T> {
    #[serde(default = "Vec::new")]
    items: Vec<Option<T>>,
    #[serde(default)]
    next: Option<String>,
    #[serde(default)]
    total: Option<u32>,
}

#[derive(Deserialize)]
struct SpPlaylist {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    owner: Option<Owner>,
    #[serde(default)]
    images: Option<Vec<SpImage>>,
    // Spotify renamed `tracks` to `items` in 2026; accept both
    #[serde(default)]
    tracks: Option<Count>,
    #[serde(default)]
    items: Option<Count>,
}
#[derive(Deserialize)]
struct Owner {
    #[serde(default)]
    display_name: Option<String>,
}
#[derive(Deserialize)]
struct Count {
    #[serde(default)]
    total: u32,
}

/// Your name on Spotify ("" if Spotify doesn't say).
pub async fn display_name(ctx: &Ctx) -> Result<String, String> {
    let api = Api::new(ctx).await?;
    let me: Value = api.get("/me").await?;
    Ok(me.get("display_name").and_then(Value::as_str).unwrap_or_default().to_string())
}

/// Liked Songs first, then your playlists in Spotify's order.
pub async fn playlists(ctx: &Ctx) -> Result<Vec<Playlist>, String> {
    let api = Api::new(ctx).await?;
    let liked: Page<Value> = api.get("/me/tracks?limit=1").await?;
    let mut out = vec![Playlist {
        id: "liked".into(),
        name: "Liked Songs".into(),
        owner: "You".into(),
        total: liked.total.unwrap_or(0),
        cover_url: None,
    }];
    let mut page: Page<SpPlaylist> = api.get("/me/playlists?limit=50").await?;
    loop {
        out.extend(page.items.into_iter().flatten().map(|p| Playlist {
            cover_url: p.images.as_deref().and_then(best_image),
            total: p.items.or(p.tracks).map(|c| c.total).unwrap_or(0),
            owner: p.owner.and_then(|o| o.display_name).unwrap_or_default(),
            name: p.name,
            id: p.id,
        }));
        match page.next {
            Some(next) if out.len() < MAX_PLAYLISTS => page = api.get_url(&next).await?,
            _ => break,
        }
    }
    Ok(out)
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    track: Option<Value>,
    #[serde(default)]
    item: Option<Value>,
}

fn songs_of(items: Vec<Option<Item>>) -> impl Iterator<Item = UiTrack> {
    items
        .into_iter()
        .flatten()
        .filter_map(|i| i.track.or(i.item))
        .filter_map(|t| serde_json::from_value::<SpTrack>(t).ok())
        .filter(|t| t.kind.as_deref().unwrap_or("track") == "track" && !t.is_local && !t.uri.is_empty())
        .map(|t| t.ui())
}

/// The songs of a playlist ("liked" = Liked Songs). Spotify refuses (403) the
/// songs of playlists made by others for personal developer apps; that error is
/// returned as "LOCKED".
pub async fn playlist_tracks(ctx: &Ctx, id: &str) -> Result<Vec<UiTrack>, String> {
    let mut out = Vec::new();
    playlist_tracks_paged(ctx, id, |page| out.extend(page)).await?;
    Ok(out)
}

/// Same, but hands over each page (50-100 songs) as soon as Spotify sends it,
/// so the first songs can be shown while the rest still loads.
pub async fn playlist_tracks_paged(ctx: &Ctx, id: &str, mut on_page: impl FnMut(Vec<UiTrack>)) -> Result<(), String> {
    let api = Api::new(ctx).await?;
    let first = if id == "liked" {
        api.get::<Page<Item>>("/me/tracks?limit=50").await
    } else {
        match api.get::<Page<Item>>(&format!("/playlists/{id}/items?limit=100")).await {
            // older API name for the same list
            Err(e) if e.starts_with("404") => api.get(&format!("/playlists/{id}/tracks?limit=100")).await,
            other => other,
        }
    };
    let mut page = first.map_err(|e| if e.starts_with("403") { "LOCKED".to_string() } else { e })?;
    let mut count = 0;
    loop {
        let songs: Vec<UiTrack> = songs_of(page.items).collect();
        count += songs.len();
        on_page(songs);
        match page.next {
            Some(next) if count < MAX_SONGS => page = api.get_url(&next).await?,
            _ => break,
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct SearchResult {
    pub tracks: Vec<UiTrack>,
    pub playlists: Vec<Playlist>,
}

/// Songs and playlists for a search (at most 10 each: Spotify's limit for
/// personal apps). On Spotify's "slow down" the error is "LIMIT:<seconds>".
pub async fn search(ctx: &Ctx, q: &str) -> Result<SearchResult, String> {
    let v = crate::spotify::spotify_search(ctx.clone(), q.to_string()).await?;
    let items = |kind: &str| v.get(kind).and_then(|k| k.get("items")).and_then(Value::as_array).cloned().unwrap_or_default();
    let tracks = items("tracks")
        .into_iter()
        .filter_map(|t| serde_json::from_value::<SpTrack>(t).ok())
        .filter(|t| !t.is_local && !t.uri.is_empty())
        .map(|t| t.ui())
        .collect();
    let playlists = items("playlists")
        .into_iter()
        .filter_map(|p| serde_json::from_value::<SpPlaylist>(p).ok())
        .map(|p| Playlist {
            cover_url: p.images.as_deref().and_then(best_image),
            total: p.items.or(p.tracks).map(|c| c.total).unwrap_or(0),
            owner: p.owner.and_then(|o| o.display_name).unwrap_or_default(),
            name: p.name,
            id: p.id,
        })
        .collect();
    Ok(SearchResult { tracks, playlists })
}

/// Saves songs as a new private playlist in your Spotify library and returns its id.
/// (Spotify moved these endpoints in 2025; the older ones are tried if the new ones fail.)
pub async fn create_playlist(ctx: &Ctx, name: &str, description: &str, uris: &[String]) -> Result<String, String> {
    let api = crate::spotify::Api::new(ctx).await?;
    let body = serde_json::json!({ "name": name, "description": description, "public": false });
    let created = match api.send(reqwest::Method::POST, "/me/playlists", Some(body.clone())).await {
        Ok(v) => v,
        Err(_) => {
            let me: serde_json::Value = api.get("/me").await?;
            let id = me.get("id").and_then(|i| i.as_str()).ok_or("Spotify did not say who you are")?.to_string();
            api.send(reqwest::Method::POST, &format!("/users/{id}/playlists"), Some(body)).await?
        }
    };
    let id = created.get("id").and_then(|i| i.as_str()).ok_or("Spotify did not make the playlist")?.to_string();
    // at most 100 songs per call
    for chunk in uris.chunks(100) {
        let add = serde_json::json!({ "uris": chunk });
        if api.send(reqwest::Method::POST, &format!("/playlists/{id}/items"), Some(add.clone())).await.is_err() {
            api.send(reqwest::Method::POST, &format!("/playlists/{id}/tracks"), Some(add)).await?;
        }
    }
    Ok(id)
}
