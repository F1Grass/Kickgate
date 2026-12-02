//! Flow, gathered in Rust: endless music for a mood and (optionally) a style.
//!
//! Where the songs come from:
//! - a style (genre) was chosen: ListenBrainz's radio for that style (open
//!   data, works for niche subgenres too), plus Spotify search by genre when
//!   ListenBrainz has too little or no token is saved
//! - no style ("my taste"): ListenBrainz's radio for one of your most played
//!   artists, plus your own Liked Songs
//!
//! Then the songs' energy and tempo are looked up (ReccoBeats, cached) and
//! kickgate-core/src/flow.rs picks the ones that fit the mood and says why.
//! The page asks for more whenever the queue runs low, so Flow never ends.

use crate::Ctx;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use kickgate_core::flow::{plan, random_style, FlowCandidate, FlowSignals, Mood};
use kickgate_core::model::{Artist, Track};
use serde::{Deserialize, Serialize};

use crate::features::{self, FeatureState, SongRef};
use crate::radio_build::{find_on_spotify, load_matches, save_matches, Searcher};
use crate::spotify::{Api, UiTrack};
use crate::storage::{self, Storage};
use crate::{listenbrainz, player};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowRequest {
    pub mood: Mood,
    /// a genre, or none to follow your taste
    #[serde(default)]
    pub style: Option<String>,
    /// let Kickgate choose a style that suits the mood
    #[serde(default)]
    pub random: bool,
    /// styles Flow played lately (so "random" picks something new)
    #[serde(default)]
    pub recent_styles: Vec<String>,
    #[serde(default)]
    pub liked: Vec<UiTrack>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub allowlist: Vec<String>,
    #[serde(default = "default_limit")]
    pub limit: usize,
}
fn default_limit() -> usize {
    15
}

#[derive(Serialize)]
pub struct FlowSong {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub artists: Vec<Artist>,
    pub album: String,
    pub duration_ms: u32,
    pub cover_url: Option<String>,
    /// "Why this?" in plain words
    pub why: Vec<String>,
    /// the style this song was found for, if any
    pub genre: Option<String>,
}

#[derive(Serialize)]
pub struct FlowResult {
    pub songs: Vec<FlowSong>,
    /// the style Flow is playing (the one Kickgate chose, for "random")
    pub style: Option<String>,
    pub sources: Vec<&'static str>,
    /// ListenBrainz needs the user's token
    pub need_token: bool,
}

/// Your most played artists (ID, name), asked from Spotify at most once an hour.
pub(crate) async fn top_artists(app: &Ctx) -> Vec<(String, String)> {
    type Saved = Option<(Instant, Vec<(String, String)>)>;
    static CACHE: OnceLock<Mutex<Saved>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Some((at, list)) = cache.lock().unwrap().as_ref() {
        if at.elapsed() < Duration::from_secs(3600) {
            return list.clone();
        }
    }
    #[derive(Deserialize)]
    struct Page {
        #[serde(default)]
        items: Vec<Artist>,
    }
    let list = match Api::new(app).await {
        Ok(api) => match api.get::<Page>("/me/top/artists?limit=30&time_range=medium_term").await {
            Ok(p) => p.items.into_iter().map(|a| (a.id, a.name)).collect(),
            Err(e) => {
                eprintln!("[flow] top artists: {e}");
                vec![]
            }
        },
        Err(_) => vec![],
    };
    *cache.lock().unwrap() = Some((Instant::now(), list.clone()));
    list
}

fn hash(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01B3);
    }
    h
}

type Cands = HashMap<String, (UiTrack, FlowSignals)>;

fn add(cands: &mut Cands, t: UiTrack, f: impl FnOnce(&mut FlowSignals)) {
    if t.uri.is_empty() {
        return;
    }
    let e = cands.entry(t.id.clone()).or_insert_with(|| (t, FlowSignals::default()));
    f(&mut e.1);
}

pub async fn flow_next(app: Ctx, storage: &Storage, features_state: &FeatureState, req: FlowRequest) -> Result<FlowResult, String> {
    let started = Instant::now();
    let salt = storage::now() ^ 0x0005_DEEC_E66D;
    let mood = req.mood;
    let style = if req.random {
        Some(random_style(mood, salt, &req.recent_styles))
    } else {
        req.style.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_lowercase())
    };

    // a chosen style doesn't need your top artists to ask ListenBrainz: do both at once
    let lb_mode = mood.lb_mode().to_string();
    let (top, style_lb) = match &style {
        Some(st) => {
            let (top, lb) = futures_util::future::join(top_artists(&app), listenbrainz::lb_radio(app.clone(), st.clone(), Some(lb_mode.clone()), Some("tag".into()))).await;
            (top, Some(lb))
        }
        None => (top_artists(&app).await, None),
    };
    let top_ids: HashSet<&str> = top.iter().map(|(id, _)| id.as_str()).collect();
    let liked_ids: HashSet<&str> = req.liked.iter().map(|t| t.id.as_str()).collect();
    let mut known: HashSet<String> = req.liked.iter().flat_map(|t| t.artists.iter().map(|a| a.id.clone())).collect();
    known.extend(top_ids.iter().map(|s| s.to_string()));

    // 1. ListenBrainz: the style, or one of your favourite artists
    let mut need_token = false;
    let mut seed_artist: Option<String> = None;
    let (prompt, kind) = match &style {
        Some(st) => (Some(st.clone()), "tag"),
        None => {
            // Discover wanders from artists further down your list
            let pool: Vec<&(String, String)> = if mood == Mood::Discover && top.len() > 10 { top[5..].iter().collect() } else { top.iter().take(10).collect() };
            let pick = (!pool.is_empty()).then(|| pool[(hash(&salt.to_string()) % pool.len() as u64) as usize].1.clone());
            seed_artist = pick.clone();
            (pick, "artist")
        }
    };
    let mut lb_songs = Vec::new();
    let lb_answer = match (style_lb, &prompt) {
        (Some(done), _) => Some(done),
        (None, Some(p)) => Some(listenbrainz::lb_radio(app.clone(), p.clone(), Some(lb_mode), Some(kind.into())).await),
        (None, None) => None,
    };
    if let Some(answer) = lb_answer {
        match answer {
            Ok(s) => lb_songs = s,
            Err(e) if e.starts_with("NO_TOKEN") => need_token = true,
            Err(e) => eprintln!("[flow] ListenBrainz: {e}"),
        }
    }
    // ListenBrainz shuffles little; start somewhere different each time
    if lb_songs.len() > 25 {
        let start = (salt % (lb_songs.len() as u64 - 20)) as usize;
        lb_songs.rotate_left(start);
    }

    let mut cands: Cands = HashMap::new();
    let token = player::web_access_token(&app).await.ok();
    let mut searcher = Searcher::new(token);
    let mut matches = load_matches(&app);
    let mut lb_found = 0;
    for (rank, song) in lb_songs.iter().take(20).enumerate() {
        if let Some(t) = find_on_spotify(&mut searcher, &mut matches, song).await {
            lb_found += 1;
            let ui = UiTrack { id: format!("sp-{}", t.id), uri: t.uri, name: t.name, artists: t.artists, album: t.album, duration_ms: t.duration_ms, cover_url: t.cover_url, isrc: None };
            let in_style = style.is_some();
            let seed = seed_artist.clone();
            add(&mut cands, ui, |s| {
                s.lb_rank = Some(s.lb_rank.map_or(rank as u32, |r| r.min(rank as u32)));
                s.in_style |= in_style;
                s.seed_artist = seed;
            });
        }
    }
    save_matches(&app, &mut matches);

    // 2. a style but little from ListenBrainz: Spotify search by genre
    let mut from_search = 0;
    if let Some(st) = &style {
        if lb_found < 8 {
            let year = 1990 + (salt % 30) as u32;
            for q in [format!("genre:\"{st}\""), format!("genre:\"{st}\" year:{year}-{}", year + 8)] {
                for t in searcher.search(&q).await {
                    from_search += 1;
                    add(&mut cands, t.ui(), |s| s.in_style = true);
                }
            }
        }
    }

    // 3. your Liked Songs: all of them for "my taste", only fitting artists for a style
    let style_artists: HashSet<String> = cands.values().flat_map(|(t, _)| t.artists.iter().map(|a| a.id.clone())).collect();
    let mut liked: Vec<&UiTrack> = req
        .liked
        .iter()
        .filter(|t| style.is_none() || t.artists.iter().any(|a| style_artists.contains(&a.id)))
        .collect();
    liked.sort_by_key(|t| hash(&t.id) ^ salt);
    let in_style = style.is_some();
    for t in liked.into_iter().take(60) {
        add(&mut cands, t.clone(), |s| {
            s.liked = true;
            s.in_style |= in_style;
        });
    }

    // who you already know, and your favourites
    for (t, s) in cands.values_mut() {
        s.liked |= liked_ids.contains(t.id.as_str());
        s.top_artist |= t.artists.iter().any(|a| top_ids.contains(a.id.as_str()));
        s.known_artist |= t.artists.iter().any(|a| known.contains(&a.id));
    }

    // 4. energy and tempo, to judge the mood (ReccoBeats, remembered on this computer)
    let refs: Vec<SongRef> = cands.keys().map(|id| SongRef { id: id.clone(), isrc: None, name: None, artist: None }).collect();
    let feats = features::lookup(&app, &features_state, refs, 0).await.unwrap_or_default();

    eprintln!(
        "[flow] {} / {}: ListenBrainz {} songs ({} on Spotify), search {}, {} searches, {} candidates, {} with energy, {:.1} s",
        mood.label(),
        style.as_deref().unwrap_or("my taste"),
        lb_songs.len(),
        lb_found,
        from_search,
        searcher.used,
        cands.len(),
        feats.len(),
        started.elapsed().as_secs_f32()
    );

    // 5. Kickgate decides (kickgate-core/src/flow.rs)
    let filter = crate::filters::ai_filter(req.allowlist);
    let taste = storage.taste();
    let candidates: Vec<FlowCandidate> = cands
        .values()
        .map(|(t, s)| FlowCandidate {
            track: Track { id: t.id.clone(), name: t.name.clone(), artists: t.artists.clone(), duration_ms: t.duration_ms, features: feats.get(&t.id).copied() },
            signals: s.clone(),
        })
        .collect();
    let jitter_salt = salt.rotate_left(17);
    let picks = plan(candidates, mood, style.as_deref(), &req.exclude.into_iter().collect(), &filter, &taste, |id| ((hash(id) ^ jitter_salt) % 1000) as f32 / 1000.0, req.limit);

    let songs = picks
        .into_iter()
        .filter_map(|p| {
            let (t, s) = cands.remove(&p.id)?;
            Some(FlowSong {
                genre: if s.in_style { style.clone() } else { None },
                id: t.id,
                uri: t.uri,
                name: t.name,
                artists: t.artists,
                album: t.album,
                duration_ms: t.duration_ms,
                cover_url: t.cover_url,
                why: p.why,
            })
        })
        .collect();
    let mut sources = Vec::new();
    if lb_found > 0 {
        sources.push("ListenBrainz");
    }
    if from_search > 0 {
        sources.push("Spotify search");
    }
    if !req.liked.is_empty() {
        sources.push("your Liked Songs");
    }
    Ok(FlowResult { songs, style, sources, need_token })
}
