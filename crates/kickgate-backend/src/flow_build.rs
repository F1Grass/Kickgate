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
/// The artists that come up most in a list of songs (id, name), most first.
fn artists_of(songs: &[UiTrack]) -> Vec<(String, String)> {
    let mut count: HashMap<(String, String), u32> = HashMap::new();
    for t in songs {
        for a in t.artists.iter().take(1).filter(|a| !a.id.is_empty()) {
            *count.entry((a.id.clone(), a.name.clone())).or_default() += 1;
        }
    }
    let mut list: Vec<_> = count.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0 .1.cmp(&b.0 .1)));
    list.into_iter().map(|(a, _)| a).take(30).collect()
}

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
    // the first batch takes artists' biggest songs; later ones dig deeper
    let first_batch = req.exclude.len() < 5;
    let mood = req.mood;
    let style = if req.random {
        Some(random_style(mood, salt, &req.recent_styles))
    } else {
        req.style.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_lowercase())
    };

    // a chosen style doesn't need your top artists to ask ListenBrainz: do both at once
    let lb_mode = mood.lb_mode().to_string();
    // ListenBrainz builds its playlist while we wait and is sometimes very slow: never wait
    // more than 8 s for it (Spotify's genre search below fills in)
    let lb_wait = Duration::from_secs(8);
    let lb_capped = |prompt: String, kind: &'static str, mode: String| {
        let app = app.clone();
        async move {
            tokio::time::timeout(lb_wait, listenbrainz::lb_radio(app, prompt, Some(mode), Some(kind.into())))
                .await
                .unwrap_or_else(|_| Err("ListenBrainz took longer than 8 s, skipped this time".into()))
        }
    };
    let token = player::web_access_token(&app).await.ok();
    // Tidal as the source: songs are looked up on Tidal
    let tidal_ctx: Option<Ctx> = Searcher::new(None).on(&app).tidal;
    // for a style: Spotify's genre search at the same time as ListenBrainz and your top artists
    let (style_q, token_q, tc) = (style.clone(), token.clone(), tidal_ctx.clone());
    let genre_search = async move {
        let mut found = Vec::new();
        let Some(st) = style_q else { return found };
        let s = Searcher::new(token_q).clicked().with_tidal(tc);
        let year = 1990 + (salt % 30) as u32;
        let qs = [format!("genre:\"{st}\""), format!("genre:\"{st}\" year:{year}-{}", year + 8)];
        let (a, b) = futures_util::future::join(s.clone_fresh().search_owned(qs[0].clone()), s.search_owned(qs[1].clone())).await;
        found.extend(a);
        found.extend(b);
        found
    };
    let (top, style_lb, genre_found) = match &style {
        Some(st) => {
            let (top, lb, g) = futures_util::future::join3(top_artists(&app), lb_capped(st.clone(), "tag", lb_mode.clone()), genre_search).await;
            (top, Some(lb), g)
        }
        None => (top_artists(&app).await, None, Vec::new()),
    };
    // no Spotify top list (Tidal as the source): your most liked artists instead
    let top = if top.is_empty() { artists_of(&req.liked) } else { top };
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
        (None, Some(p)) => Some(lb_capped(p.clone(), kind, lb_mode).await),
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
    let mut searcher = Searcher::new(token.clone()).clicked().with_tidal(tidal_ctx.clone());
    let mut matches = load_matches(&app);
    let mut lb_found = 0;
    // ListenBrainz songs -> Spotify songs, six at a time instead of one after another
    let wanted: Vec<&listenbrainz::LbSong> = lb_songs.iter().take(16).collect();
    let mut found: Vec<Option<crate::radio_build::SpTrackLite>> = vec![None; wanted.len()];
    let mut todo: Vec<(usize, String, listenbrainz::LbSong)> = Vec::new();
    for (i, song) in wanted.iter().enumerate() {
        let key = crate::radio_build::match_key(song);
        match matches.get(&key) {
            Some(hit) => found[i] = hit.clone(),
            None => todo.push((i, key, (*song).clone())),
        }
    }
    // six at a time, and only until 12 s after the start (at least 3 s): what was found by then is used
    let deadline = tokio::time::Instant::from_std((started + Duration::from_secs(12)).max(Instant::now() + Duration::from_secs(3)));
    let jobs: Vec<_> = todo
        .into_iter()
        .map(|(i, key, song)| {
            let tok = token.clone();
            let tc = tidal_ctx.clone();
            async move {
                let mut s = Searcher::new(tok).clicked().with_tidal(tc);
                let mut m: crate::radio_build::Matches = HashMap::new();
                let hit = find_on_spotify(&mut s, &mut m, &song).await;
                let searched = m.contains_key(&key);
                (i, key, hit, searched, s.used)
            }
        })
        .collect();
    // At the same time: for a style, the artists YOU listen to who are known to play it, plus
    // the artists Deezer calls similar, and each one's most played songs (Deezer) found on
    // Spotify. Like Spotify's "artists like this", from open data. (Spotify's own artist top
    // tracks answer 403 to apps like this one.)
    let liked_artist_ids: Vec<String> = req.liked.iter().flat_map(|t| t.artists.iter().take(2).map(|a| a.id.clone())).collect();
    let liked_styles = match &style {
        Some(_) => crate::genres::artist_genres(&app, &liked_artist_ids).await,
        None => HashMap::new(),
    };
    let mut seeds: Vec<String> = Vec::new();
    if let Some(st) = &style {
        for t in req.liked.iter() {
            let plays = t.artists.iter().take(2).any(|a| liked_styles.get(&a.id).is_some_and(|gs| gs.iter().any(|g| style_close(g, st))));
            if plays {
                if let Some(a) = t.artists.first() {
                    if !seeds.contains(&a.name) {
                        seeds.push(a.name.clone());
                    }
                }
            }
            if seeds.len() >= 5 {
                break;
            }
        }
        // none of your artists is known to play it: start from the artists Spotify's genre
        // search and ListenBrainz brought up
        if seeds.is_empty() {
            let names = genre_found.iter().filter_map(|t| t.artists.first().map(|a| a.name.clone())).chain(lb_songs.iter().map(|s| s.artist.clone()));
            for n in names {
                if !n.is_empty() && !seeds.contains(&n) {
                    seeds.push(n);
                }
                if seeds.len() >= 3 {
                    break;
                }
            }
        }
    }
    let artist_step = {
        let (app, seeds, tok, tc) = (app.clone(), seeds.clone(), token.clone(), tidal_ctx.clone());
        async move {
            if seeds.is_empty() {
                return (HashSet::new(), HashMap::new(), Vec::new());
            }
            let related = tokio::time::timeout(Duration::from_secs(3), futures_util::future::join_all(seeds.iter().map(|n| crate::style_lookup::seed_style(&app, n))))
                .await
                .unwrap_or_default();
            let similar_all: HashSet<String> = related.iter().flat_map(|r| r.related.iter().cloned()).collect();
            let mut more: Vec<String> = related.into_iter().flat_map(|r| r.related.into_iter().take(4)).collect();
            more.sort_by_key(|n| hash(n) ^ salt);
            let mut artists = seeds.clone();
            for n in more {
                let k = crate::radio_build::norm(&n);
                if !artists.iter().any(|x| crate::radio_build::norm(x) == k) {
                    artists.push(n);
                }
                if artists.len() >= seeds.len() + 7 {
                    break;
                }
            }
            let n_own = seeds.len();
            let jobs: Vec<_> = artists
                .into_iter()
                .enumerate()
                .map(|(i, name)| {
                    let tok = tok.clone();
                    let tc = tc.clone();
                    async move {
                        // their top 10, a different few each time, so later batches bring new songs
                        let mut songs = crate::style_lookup::artist_top_songs(&name, 10).await;
                        if !first_batch {
                            songs.sort_by_key(|x| hash(&x.title) ^ salt);
                        }
                        let mut s = Searcher::new(tok).clicked().with_tidal(tc);
                        let mut m: crate::radio_build::Matches = HashMap::new();
                        let mut hits = Vec::new();
                        for song in songs.iter().take(if i < n_own { 2 } else { 3 }) {
                            if let Some(t) = find_on_spotify(&mut s, &mut m, song).await {
                                hits.push(t);
                            }
                        }
                        (m, hits)
                    }
                })
                .collect();
            let mut all_m: crate::radio_build::Matches = HashMap::new();
            let mut all_hits = Vec::new();
            let deadline = tokio::time::Instant::from_std(started + Duration::from_secs(12));
            for (m, hits) in gather(jobs, 3, deadline).await {
                all_m.extend(m);
                all_hits.extend(hits);
            }
            (similar_all, all_m, all_hits)
        }
    };
    let (lb_results, (similar_all, artist_matches, artist_hits)) = futures_util::future::join(gather(jobs, 3, deadline), artist_step).await;
    matches.extend(artist_matches);
    for (i, key, hit, searched, used) in lb_results {
        searcher.used += used;
        if searched {
            matches.insert(key, hit.clone());
        }
        found[i] = hit;
    }
    for (rank, hit) in found.into_iter().enumerate() {
        if let Some(t) = hit {
            lb_found += 1;
            let ui = UiTrack { id: crate::radio_build::ui_id(&t.id, &t.uri), uri: t.uri, name: t.name, artists: t.artists, album: t.album, duration_ms: t.duration_ms, cover_url: t.cover_url, isrc: None };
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
    // (asked at the same time as ListenBrainz, above); used fully when ListenBrainz found little
    for t in genre_found.into_iter().take(if lb_found < 8 { 20 } else { 8 }) {
        from_search += 1;
        add(&mut cands, t.ui(), |s| s.in_style = true);
    }

    // what Kickgate already knows about each artist's styles (MusicBrainz, remembered on this computer)
    let artist_ids: Vec<String> = cands.values().flat_map(|(t, _)| t.artists.iter().take(2).map(|a| a.id.clone())).chain(req.liked.iter().flat_map(|t| t.artists.iter().take(2).map(|a| a.id.clone()))).collect();
    let artist_styles = match &style {
        Some(_) => crate::genres::artist_genres(&app, &artist_ids).await,
        None => HashMap::new(),
    };
    // Some(true) = the artist is known to play this style, Some(false) = known, but other styles
    let fits_style = |t: &UiTrack| -> Option<bool> {
        let st = style.as_deref()?;
        let mut known_any = false;
        for a in t.artists.iter().take(2) {
            if let Some(gs) = artist_styles.get(&a.id).filter(|g| !g.is_empty()) {
                known_any = true;
                if gs.iter().any(|g| style_close(g, st)) {
                    return Some(true);
                }
            }
        }
        known_any.then_some(false)
    };
    let mut dropped = 0;
    if style.is_some() {
        let before = cands.len();
        cands.retain(|_, (t, _)| fits_style(t) != Some(false));
        dropped = before - cands.len();
    }

    // 2b. the songs from your style's artists and similar ones (asked above, with ListenBrainz)
    let mut from_artists = 0;
    if let Some(st) = &style {
        for t in artist_hits {
            let ui = UiTrack { id: crate::radio_build::ui_id(&t.id, &t.uri), uri: t.uri, name: t.name, artists: t.artists, album: t.album, duration_ms: t.duration_ms, cover_url: t.cover_url, isrc: None };
            if fits_style(&ui) != Some(false) {
                from_artists += 1;
                add(&mut cands, ui, |s| {
                    s.in_style = true;
                    s.style_fit = true;
                });
            }
        }
        eprintln!("[flow] {st}: {} of your artists play it, {from_artists} songs from them and similar artists, {:.1} s so far", seeds.len(), started.elapsed().as_secs_f32());
    }

    // 3. your Liked Songs: all of them for "my taste"; for a style, the ones whose artist is
    // known to play it (or that ListenBrainz/Spotify also brought up)
    let style_artists: HashSet<String> = cands.values().flat_map(|(t, _)| t.artists.iter().map(|a| a.id.clone())).collect();
    let mut liked: Vec<&UiTrack> = req
        .liked
        .iter()
        .filter(|t| match fits_style(t) {
            _ if style.is_none() => true,
            Some(fit) => fit || t.artists.iter().any(|a| similar_all.contains(&crate::radio_build::norm(&a.name))),
            None => t.artists.iter().any(|a| style_artists.contains(&a.id) || similar_all.contains(&crate::radio_build::norm(&a.name))),
        })
        .collect();
    liked.sort_by_key(|t| hash(&t.id) ^ salt);
    let in_style = style.is_some();
    for t in liked.into_iter().take(60) {
        add(&mut cands, t.clone(), |s| {
            s.liked = true;
            s.in_style |= in_style;
        });
    }
    // still too few for a style (Spotify busy, a rare style): add your songs whose artist plays
    // a related style (shares a word: "uk garage" -> "speed garage", "garage house")
    let mut widened = 0;
    if let Some(st) = &style {
        if cands.len() < 15 {
            let words: Vec<&str> = st.split(|c: char| c == ' ' || c == '-').filter(|w| w.len() > 2).collect();
            let mut extra: Vec<&UiTrack> = req
                .liked
                .iter()
                .filter(|t| !cands.contains_key(&t.id))
                .filter(|t| {
                    t.artists.iter().take(2).any(|a| {
                        artist_styles.get(&a.id).is_some_and(|gs| gs.iter().any(|g| g.split(|c: char| c == ' ' || c == '-').any(|w| words.contains(&w))))
                    })
                })
                .collect();
            extra.sort_by_key(|t| hash(&t.id) ^ salt);
            for t in extra.into_iter().take(20) {
                widened += 1;
                add(&mut cands, t.clone(), |s| s.liked = true);
            }
        }
        if widened > 0 {
            eprintln!("[flow] {st}: few songs, added {widened} of yours from related styles");
        }
    }

    // who you already know, and your favourites
    for (t, s) in cands.values_mut() {
        s.liked |= liked_ids.contains(t.id.as_str());
        s.top_artist |= t.artists.iter().any(|a| top_ids.contains(a.id.as_str()));
        s.known_artist |= t.artists.iter().any(|a| known.contains(&a.id));
        s.style_fit |= fits_style(t) == Some(true);
    }

    // 4. energy and tempo, to judge the mood (ReccoBeats, remembered on this computer)
    let refs: Vec<SongRef> = cands.keys().map(|id| SongRef { id: id.clone(), isrc: None, name: None, artist: None }).collect();
    // at most 3 s: songs without energy still get picked, just judged on less
    let feats = tokio::time::timeout(Duration::from_secs(3), features::lookup(&app, &features_state, refs, 0)).await.ok().and_then(|r| r.ok()).unwrap_or_default();

    eprintln!(
        "[flow] {} / {}: ListenBrainz {} songs ({} on Spotify), search {}, {} searches, {} off-style dropped, {} candidates, {} with energy, {:.1} s",
        mood.label(),
        style.as_deref().unwrap_or("my taste"),
        lb_songs.len(),
        lb_found,
        from_search,
        searcher.used,
        dropped,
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

/// An artist style that counts for the chosen one: the same, one inside the other
/// ("house" / "electro house"), or both ending the same way past the first word
/// ("bass house" / "electro house"), so close relatives stay in.
fn style_close(artist_style: &str, chosen: &str) -> bool {
    let (a, c) = (artist_style.trim(), chosen.trim());
    if a == c || a.contains(c) || c.contains(a) {
        return true;
    }
    let last = |s: &str| s.rsplit(' ').next().unwrap_or(s).to_string();
    a.contains(' ') && c.contains(' ') && last(a) == last(c)
}

#[cfg(test)]
mod style_tests {
    use super::style_close;
    #[test]
    fn close_styles() {
        assert!(style_close("electro house", "bass house"));
        assert!(style_close("house", "electro house"));
        assert!(!style_close("pop", "electro house"));
        assert!(!style_close("trance", "eurodance"));
    }
}

/// Runs `jobs`, `limit` at a time, until `deadline`; returns what finished by then.
async fn gather<F, T>(jobs: Vec<F>, limit: usize, deadline: tokio::time::Instant) -> Vec<T>
where
    F: std::future::Future<Output = T>,
{
    use futures_util::stream::{FuturesUnordered, StreamExt};
    let mut waiting = jobs.into_iter();
    let mut running = FuturesUnordered::new();
    for j in waiting.by_ref().take(limit) {
        running.push(j);
    }
    let mut out = Vec::new();
    while let Ok(Some(v)) = tokio::time::timeout_at(deadline, running.next()).await {
        out.push(v);
        if let Some(j) = waiting.next() {
            running.push(j);
        }
    }
    out
}
