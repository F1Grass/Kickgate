//! Everything on the home page, gathered and decided in Rust: what you play
//! on repeat, what you played lately, your top artists, forgotten favourites
//! and the "Made for you" mixes (kickgate-core/src/home.rs + what Kickgate
//! learned about you). The page only draws it.

use crate::Ctx;
use std::collections::{HashMap, HashSet};

use futures_util::future::join_all;
use kickgate_core::model::Track;
use serde::Serialize;
use serde_json::Value;

use crate::spotify::{best_image, Api, SpImage, SpTrack, UiTrack};
use crate::storage::{self, Storage};
use crate::style_lookup;

#[derive(Serialize)]
pub struct HomeArtist {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

#[derive(Serialize)]
pub struct HomeMix {
    pub artist_id: String,
    pub artist_name: String,
    pub tracks: Vec<UiTrack>,
}

#[derive(Serialize, Default)]
pub struct HomeData {
    pub on_repeat: Vec<UiTrack>,
    pub recent: Vec<UiTrack>,
    pub forgotten: Vec<UiTrack>,
    pub artists: Vec<HomeArtist>,
    /// your Liked Songs among these (for the heart buttons)
    pub liked_ids: Vec<String>,
    pub mixes: Vec<HomeMix>,
    /// the newest Liked Songs themselves (the native window gives them to Flow)
    #[serde(skip)]
    pub liked: Vec<UiTrack>,
    /// most played + Liked Songs together (for the style mixes)
    #[serde(skip)]
    pub pool: Vec<UiTrack>,
}

/// Songs out of a Spotify list answer (top tracks, recently played, liked songs).
fn songs(v: &Option<Value>) -> Vec<UiTrack> {
    let Some(items) = v.as_ref().and_then(|v| v.get("items")).and_then(Value::as_array) else { return vec![] };
    items
        .iter()
        .filter_map(|x| {
            let t = x.get("track").or_else(|| x.get("item")).unwrap_or(x);
            serde_json::from_value::<SpTrack>(t.clone()).ok()
        })
        .filter(|t| t.kind.as_deref().unwrap_or("track") == "track" && !t.uri.is_empty() && !t.is_local)
        .map(|t| t.ui())
        .collect()
}

fn uniq(list: Vec<UiTrack>) -> Vec<UiTrack> {
    let mut seen = HashSet::new();
    list.into_iter().filter(|t| seen.insert(t.id.clone())).collect()
}

fn daily(id: &str, day: u64) -> u64 {
    // a new pick of forgotten favourites every day, stable within the day
    let mut x = day;
    for c in id.bytes() {
        x = x.wrapping_mul(31).wrapping_add(c as u64);
    }
    x
}

pub async fn home_load(app: Ctx, storage: &Storage, allowlist: Vec<String>) -> Result<HomeData, String> {
    let api = Api::new(&app).await?;
    let paths = [
        "/me/top/tracks?limit=50&time_range=short_term".to_string(),
        "/me/top/tracks?limit=50&time_range=medium_term".to_string(),
        "/me/top/artists?limit=20&time_range=medium_term".to_string(),
        "/me/player/recently-played?limit=50".to_string(),
        "/me/tracks?limit=50&offset=0".to_string(),
        "/me/tracks?limit=50&offset=50".to_string(),
        "/me/tracks?limit=50&offset=100".to_string(),
        "/me/tracks?limit=50&offset=150".to_string(),
    ];
    let answers: Vec<Option<Value>> = join_all(paths.iter().map(|p| async {
        api.get::<Value>(p).await.map_err(|e| eprintln!("[home] {e}")).ok()
    }))
    .await;

    let mut h = HomeData { on_repeat: songs(&answers[0]), ..Default::default() };
    let medium = songs(&answers[1]);
    h.recent = uniq(songs(&answers[3]));
    let liked: Vec<UiTrack> = uniq(answers[4..].iter().flat_map(songs).collect());
    h.liked_ids = liked.iter().map(|t| t.id.clone()).collect();
    h.liked = liked.clone();
    if let Some(items) = answers[2].as_ref().and_then(|v| v.get("items")).and_then(Value::as_array) {
        for a in items {
            let (Some(id), Some(name)) = (a.get("id").and_then(Value::as_str), a.get("name").and_then(Value::as_str)) else { continue };
            let images: Vec<SpImage> = a.get("images").and_then(|i| serde_json::from_value(i.clone()).ok()).unwrap_or_default();
            h.artists.push(HomeArtist { id: id.into(), name: name.into(), image: best_image(&images) });
        }
    }
    Ok(finish(&app, storage, allowlist, h, medium, liked))
}

/// Home with Tidal as the source: built from your Tidal favorites (Tidal has
/// no "top songs" or "recently played" for other apps), with the same mixes.
pub async fn home_load_tidal(app: Ctx, storage: &Storage, allowlist: Vec<String>) -> Result<HomeData, String> {
    let liked = uniq(crate::library::playlist_tracks(&app, "liked").await?);
    let mut h = HomeData::default();
    h.liked_ids = liked.iter().map(|t| t.id.clone()).collect();
    h.liked = liked.clone();
    // your most saved artists stand in for Spotify's top artists
    let mut count: HashMap<(String, String), u32> = HashMap::new();
    for t in &liked {
        if let Some(a) = t.artists.first().filter(|a| !a.id.is_empty()) {
            *count.entry((a.id.clone(), a.name.clone())).or_default() += 1;
        }
    }
    let mut top: Vec<_> = count.into_iter().filter(|(_, n)| *n >= 2).collect();
    top.sort_by(|a, b| b.1.cmp(&a.1));
    h.artists = top.into_iter().take(20).map(|((id, name), _)| HomeArtist { id, name, image: None }).collect();
    // newest favorites play the part of "on repeat"
    h.on_repeat = liked.iter().take(20).cloned().collect();
    Ok(finish(&app, storage, allowlist, h, Vec::new(), liked))
}

fn finish(app: &Ctx, storage: &Storage, allowlist: Vec<String>, mut h: HomeData, medium: Vec<UiTrack>, liked: Vec<UiTrack>) -> HomeData {
    let app = app.clone();
    let fresh: HashSet<&str> = h.recent.iter().chain(&h.on_repeat).map(|t| t.id.as_str()).collect();
    let day = storage::now() / 86_400;
    let mut forgotten: Vec<&UiTrack> = liked.iter().filter(|t| !fresh.contains(t.id.as_str())).collect();
    forgotten.sort_by_key(|t| daily(&t.id, day));
    h.forgotten = forgotten.into_iter().take(15).cloned().collect();

    // Made for you
    let pool: Vec<UiTrack> = uniq(h.on_repeat.iter().chain(&medium).chain(&liked).cloned().collect());
    h.pool = pool.clone();
    let by_id: HashMap<&str, &UiTrack> = pool.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut top: Vec<String> = h.artists.iter().map(|a| a.id.clone()).collect();
    if top.is_empty() {
        let mut seen = HashSet::new();
        top = pool.iter().filter_map(|t| t.artists.first()).filter(|a| seen.insert(a.id.clone())).map(|a| a.id.clone()).take(10).collect();
    }
    let core_pool: Vec<Track> = pool
        .iter()
        .map(|t| Track { id: t.id.clone(), name: t.name.clone(), artists: t.artists.clone(), duration_ms: t.duration_ms, features: None })
        .collect();
    let filter = crate::filters::ai_filter(allowlist);
    let recent: HashSet<String> = h.recent.iter().map(|t| t.id.clone()).collect();
    // genres (from Deezer) keep each mix in its artist's style; only what is
    // already known is used here, so the home page doesn't wait. The rest is
    // looked up in the background for next time.
    let mut genres: HashMap<String, Vec<u32>> = HashMap::new();
    let mut unknown: Vec<String> = Vec::new();
    let artists_by_weight = h.artists.iter().map(|a| (a.id.clone(), a.name.clone())).chain(pool.iter().flat_map(|t| t.artists.iter().take(2).map(|a| (a.id.clone(), a.name.clone()))));
    let mut seen = HashSet::new();
    for (id, name) in artists_by_weight {
        if !seen.insert(id.clone()) {
            continue;
        }
        match style_lookup::known_genres(&app, &name) {
            Some(g) => {
                genres.insert(id, g);
            }
            None => unknown.push(name),
        }
    }
    if !unknown.is_empty() {
        let app = app.clone();
        tokio::spawn(async move {
            style_lookup::genres_for(&app, unknown, 60, std::time::Duration::from_secs(30)).await;
        });
    }
    let mixes = kickgate_core::home::mixes(&top, &core_pool, &recent, &genres, &filter, &storage.taste(), 6, 30);
    h.mixes = mixes
        .into_iter()
        .map(|m| HomeMix {
            tracks: m.tracks.iter().filter_map(|id| by_id.get(id.as_str()).map(|t| (*t).clone())).collect(),
            artist_id: m.artist_id,
            artist_name: m.artist_name,
        })
        .filter(|m| m.tracks.len() >= 4)
        .collect();
    eprintln!("[home] genres known for {} artists", genres.len());
    eprintln!("[home] {} on repeat, {} recent, {} liked, {} artists, {} mixes", h.on_repeat.len(), h.recent.len(), liked.len(), h.artists.len(), h.mixes.len());
    h
}
