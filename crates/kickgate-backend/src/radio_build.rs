//! Kickgate radio, "keep playing songs like this one", gathered in Rust.
//!
//! The "Frankenstein" mix: every source votes, and Kickgate's own scoring
//! (kickgate-core/src/radio.rs + taste.rs) decides the final order.
//!   1. ListenBrainz (open data): what listeners play together
//!   2. Spotify's own song radio (what the official app would play next)
//!   3. Your playlists: songs that sit next to the seed artist in them
//!   4. Songs by the seed artist and by artists they made songs with
//!   5. Your most played artists get a small boost
//!   6. Not enough? Fill up from your Liked Songs
//!
//! Style guard: every candidate is then compared with the style the radio
//! started in (genres and similar artists from Deezer, energy from ReccoBeats,
//! see kickgate-core/src/style.rs), so a Metallica radio stays rock/metal and
//! never drifts into Beethoven, even after many top-ups.
//!
//! The page only sends what it already shows (the song, your playlists) and
//! gets back the songs to play; all network calls and decisions happen here.

use crate::Ctx;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use futures_util::future::join3;
use kickgate_core::model::{Artist, Track};
use kickgate_core::radio::{plan, score, Candidate, Signals};
use kickgate_core::style::genres_gap;
use kickgate_core::why;
use serde::{Deserialize, Serialize};

use crate::features::{self, FeatureState};
use crate::player::{self, PlayerState};
use crate::sp_limit;
use crate::spotify::{SpTrack, UiTrack};
use crate::storage::Storage;
use crate::{listenbrainz, style_lookup};

#[derive(Deserialize)]
pub struct UiPlaylist {
    #[serde(default)]
    pub tracks: Vec<UiTrack>,
}

/// A song the radio picked, ready for the page.
#[derive(Serialize, Clone)]
pub struct Pick {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub artists: Vec<Artist>,
    pub album: String,
    pub duration_ms: u32,
    pub cover_url: Option<String>,
    /// why it was picked (Kickgate learns which reasons work for you)
    pub signals: Signals,
    /// "Why this?" in plain words (kickgate-core/src/why.rs)
    pub why: Vec<String>,
}

#[derive(Serialize)]
pub struct RadioResult {
    pub songs: Vec<Pick>,
    /// where the songs came from, for the "Picked by Kickgate from ..." line
    pub sources: Vec<&'static str>,
    /// ListenBrainz needs the user's token
    pub need_token: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadioRequest {
    pub seed: UiTrack,
    /// the song the radio first started from; top-ups keep its style so the
    /// radio doesn't drift one step at a time
    #[serde(default)]
    pub anchor: Option<UiTrack>,
    #[serde(default)]
    pub playlists: Vec<UiPlaylist>,
    #[serde(default)]
    pub liked: Vec<UiTrack>,
    #[serde(default)]
    pub top_artists: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub allowlist: Vec<String>,
    /// the artist the radio/mix is built around (for "Not for this mix")
    #[serde(default)]
    pub seed_artist: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: usize,
}
fn default_limit() -> usize {
    20
}

// ---------- Spotify search, with limits ----------
// Spotify limits how many requests a personal app may do ("429 Too many requests"),
// so answers are remembered, radio steps back when many requests were made lately
// (your own searches come first), and after a 429 everything waits as long as
// Spotify asked (one shared clock: sp_limit.rs).

const MAX_SEARCHES_PER_RADIO: usize = 24;

struct SearchState {
    cache: HashMap<String, Vec<SpTrack>>,
}
fn search_state() -> &'static Mutex<SearchState> {
    static S: OnceLock<Mutex<SearchState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(SearchState { cache: HashMap::new() }))
}

pub(crate) struct Searcher {
    pub(crate) client: reqwest::Client,
    pub(crate) token: Option<String>,
    pub(crate) used: usize,
    /// searches that never got an answer; after two we stop trying for this build,
    /// so a bad connection costs seconds instead of minutes
    pub(crate) failed: usize,
    /// asked for by a click (Flow, a radio you start): only Spotify's own "slow down"
    /// stops it, not Kickgate's budget for background requests
    pub(crate) foreground: bool,
    /// Tidal is the music source: songs are looked up on Tidal instead of Spotify
    pub(crate) tidal: Option<Ctx>,
}

/// Says once every 30 s why searches are being skipped (they used to stop silently).
fn note_skip(why: &str) {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if last.map_or(true, |t| t.elapsed() > Duration::from_secs(30)) {
        *last = Some(std::time::Instant::now());
        eprintln!("[radio] Spotify searches skipped for now: {why}");
    }
}

impl Searcher {
    /// The same searcher for something the person clicked (see `foreground`).
    pub(crate) fn clicked(mut self) -> Self {
        self.foreground = true;
        self
    }

    /// Another searcher on the same connection, with its own counters.
    pub(crate) fn clone_fresh(&self) -> Searcher {
        Searcher { client: self.client.clone(), token: self.token.clone(), used: 0, failed: 0, foreground: self.foreground, tidal: self.tidal.clone() }
    }

    /// Looks songs up in the music source the person picked (Spotify or Tidal).
    pub(crate) fn on(mut self, app: &Ctx) -> Self {
        if crate::library::source(app) == kickgate_core::source::MusicSource::Tidal {
            self.tidal = Some(app.clone());
        }
        self
    }

    pub(crate) fn with_tidal(mut self, tidal: Option<Ctx>) -> Self {
        self.tidal = tidal;
        self
    }

    /// The same search on Tidal ("track:"x" artist:"y"" becomes "x y").
    async fn search_tidal(&mut self, app: Ctx, q: &str) -> Vec<SpTrack> {
        let key = format!("tidal:{q}");
        if let Some(hit) = search_state().lock().unwrap().cache.get(&key) {
            return hit.clone();
        }
        if self.used >= MAX_SEARCHES_PER_RADIO || self.failed >= 2 {
            return vec![];
        }
        self.used += 1;
        let plain = tidal_query(q);
        if plain.is_empty() {
            return vec![];
        }
        let found: Vec<SpTrack> = match crate::tidal::search(&app, &plain).await {
            Ok(r) => r.tracks.iter().map(sp_from_ui).collect(),
            Err(e) => {
                self.failed += 1;
                eprintln!("[radio] Tidal search failed: {e}");
                return vec![];
            }
        };
        search_state().lock().unwrap().cache.insert(key, found.clone());
        found
    }

    /// `search` that owns its searcher, so two can run at the same time.
    pub(crate) async fn search_owned(mut self, q: String) -> Vec<SpTrack> {
        self.search(&q).await
    }

    pub(crate) fn new(token: Option<String>) -> Self {
        static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
        let client = CLIENT
            .get_or_init(|| {
                reqwest::Client::builder()
                    .connect_timeout(Duration::from_secs(4))
                    .timeout(Duration::from_secs(5))
                    .pool_idle_timeout(Duration::from_secs(20))
                    .build()
                    .unwrap_or_default()
            })
            .clone();
        Searcher { client, token, used: 0, failed: 0, foreground: false, tidal: None }
    }

    pub(crate) async fn search(&mut self, q: &str) -> Vec<SpTrack> {
        if let Some(app) = self.tidal.clone() {
            return self.search_tidal(app, q).await;
        }
        let q: String = q.chars().take(240).collect(); // Spotify refuses queries over 250 characters
        {
            let st = search_state().lock().unwrap();
            if let Some(hit) = st.cache.get(&q) {
                return hit.clone();
            }
        }
        let allowed = if self.foreground { sp_limit::wait_left().is_none() } else { sp_limit::background_ok() };
        if !allowed {
            note_skip(if self.foreground { "Spotify asked to slow down" } else { "background budget used up" });
            return vec![];
        }
        let Some(token) = self.token.as_deref() else { return vec![] };
        if self.used >= MAX_SEARCHES_PER_RADIO || self.failed >= 2 {
            return vec![];
        }
        self.used += 1;
        sp_limit::record();
        #[derive(Deserialize)]
        struct Resp {
            tracks: Option<Items>,
        }
        #[derive(Deserialize)]
        struct Items {
            #[serde(default)]
            items: Vec<serde_json::Value>,
        }
        let send = || {
            self.client
                .get("https://api.spotify.com/v1/search")
                .query(&[("type", "track"), ("limit", "10"), ("market", "from_token"), ("q", q.as_str())])
                .bearer_auth(token)
                .send()
        };
        let res = match send().await {
            Ok(r) => Ok(r),
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(400)).await;
                send().await
            }
        };
        let res = match res {
            Ok(r) => r,
            Err(e) => {
                self.failed += 1;
                eprintln!("[radio] Spotify search failed: {}", crate::why(&e));
                return vec![];
            }
        };
        if res.status().as_u16() == 429 {
            sp_limit::hit(sp_limit::retry_after(res.headers()));
            return vec![];
        }
        let status = res.status();
        if !status.is_success() {
            // a hiccup on Spotify's side (5xx, empty body): skip this search, don't remember it
            eprintln!("[radio] Spotify search said {status}");
            return vec![];
        }
        let found: Vec<SpTrack> = match res.json::<Resp>().await {
            // one odd song (a missing field) must not throw away the other nine
            Ok(r) => r
                .tracks
                .map(|t| t.items.into_iter().filter_map(|v| serde_json::from_value::<SpTrack>(v).ok()).filter(|t| !t.is_local && !t.uri.is_empty()).collect())
                .unwrap_or_default(),
            Err(e) => {
                eprintln!("[radio] Spotify search answer: {e}");
                return vec![];
            }
        };
        search_state().lock().unwrap().cache.insert(q, found.clone());
        found
    }
}

/// Spotify search words ("track:\"x\" artist:\"y\" genre:\"z\" year:1990-1998")
/// as plain words for Tidal's search; genre and year filters are dropped.
pub(crate) fn tidal_query(q: &str) -> String {
    let mut out = Vec::new();
    let mut rest = q;
    while !rest.is_empty() {
        rest = rest.trim_start();
        let (word, after) = if let Some(colon) = rest.find(':').filter(|&c| !rest[..c].contains(' ')) {
            let field = &rest[..colon];
            let v = &rest[colon + 1..];
            let (value, after) = if let Some(stripped) = v.strip_prefix('"') {
                match stripped.find('"') {
                    Some(end) => (&stripped[..end], &stripped[end + 1..]),
                    None => (stripped, ""),
                }
            } else {
                let end = v.find(' ').unwrap_or(v.len());
                (&v[..end], &v[end..])
            };
            (if matches!(field, "track" | "artist" | "album") { value } else { "" }, after)
        } else {
            let end = rest.find(' ').unwrap_or(rest.len());
            (&rest[..end], &rest[end..])
        };
        if !word.is_empty() {
            out.push(word.trim_matches('"').to_string());
        }
        rest = after;
    }
    out.join(" ").chars().take(200).collect()
}

/// A Tidal song in the shape the radio code uses (id = Tidal's number).
fn sp_from_ui(t: &UiTrack) -> SpTrack {
    SpTrack {
        id: t.id.strip_prefix("tidal-").unwrap_or(&t.id).to_string(),
        uri: t.uri.clone(),
        name: t.name.clone(),
        duration_ms: t.duration_ms,
        artists: t.artists.clone(),
        album: Some(crate::spotify::SpAlbum {
            name: t.album.clone(),
            images: t.cover_url.iter().map(|u| crate::spotify::SpImage { url: u.clone(), width: None }).collect(),
        }),
        is_local: false,
        external_ids: None,
        kind: None,
    }
}

/// Kickgate's song id for a found song: "sp-<id>" or "tidal-<id>".
pub(crate) fn ui_id(id: &str, uri: &str) -> String {
    if uri.starts_with("tidal:") { format!("tidal-{id}") } else { format!("sp-{id}") }
}

// ---------- ListenBrainz song -> Spotify song, remembered on this computer ----------

pub(crate) fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.to_lowercase().chars() {
        let c = fold_accent(c);
        if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if !space && !out.is_empty() {
            out.push(' ');
            space = true;
        }
    }
    out.trim().to_string()
}

fn fold_accent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        'ý' | 'ÿ' => 'y',
        _ => c,
    }
}

/// Title without "(feat. ...)", "[Remix]" or " - Remastered".
fn strip_title(s: &str) -> String {
    let cut = [" (", " [", "(", "[", " - "].iter().filter_map(|p| s.find(p)).min().unwrap_or(s.len());
    norm(&s[..cut])
}

pub(crate) type Matches = HashMap<String, Option<SpTrackLite>>;

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct SpTrackLite {
    pub(crate) id: String,
    pub(crate) uri: String,
    pub(crate) name: String,
    pub(crate) duration_ms: u32,
    pub(crate) artists: Vec<Artist>,
    pub(crate) album: String,
    pub(crate) cover_url: Option<String>,
}

impl From<&SpTrack> for SpTrackLite {
    fn from(t: &SpTrack) -> Self {
        let u = t.ui();
        SpTrackLite { id: t.id.clone(), uri: t.uri.clone(), name: t.name.clone(), duration_ms: t.duration_ms, artists: t.artists.clone(), album: u.album, cover_url: u.cover_url }
    }
}

fn matches_file(app: &Ctx) -> PathBuf {
    // Tidal finds other songs than Spotify: each source remembers its own
    let name = if crate::library::source(app) == kickgate_core::source::MusicSource::Tidal { "lb-matches-tidal.json" } else { "lb-matches.json" };
    app.path().app_data_dir().unwrap_or_else(|_| PathBuf::from(".")).join(name)
}

pub(crate) fn load_matches(app: &Ctx) -> Matches {
    std::fs::read_to_string(matches_file(app)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub(crate) fn save_matches(app: &Ctx, m: &mut Matches) {
    if m.len() > 4000 {
        let extra: Vec<String> = m.keys().take(m.len() - 4000).cloned().collect();
        extra.iter().for_each(|k| {
            m.remove(k);
        });
    }
    if let Ok(json) = serde_json::to_string(m) {
        let path = matches_file(app);
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

pub(crate) fn match_key(song: &listenbrainz::LbSong) -> String {
    format!("{}|{}", norm(&song.artist), norm(&song.title))
}

pub(crate) async fn find_on_spotify(s: &mut Searcher, matches: &mut Matches, song: &listenbrainz::LbSong) -> Option<SpTrackLite> {
    let key = match_key(song);
    if let Some(hit) = matches.get(&key) {
        return hit.clone();
    }
    let artist = norm(&song.artist);
    let title = strip_title(&song.title);
    let fits = |t: &SpTrack| {
        t.artists.iter().any(|a| {
            let n = norm(&a.name);
            !n.is_empty() && (artist.contains(&n) || n.contains(&artist))
        }) && {
            let n = strip_title(&t.name);
            !n.is_empty() && (n == title || n.starts_with(&title) || title.starts_with(&n))
        }
    };
    // medleys like "Song A / Song B": search for the first song and artist only
    let t1: String = song.title.split(" / ").next().unwrap_or("").chars().take(100).collect();
    let a1: String = split_artists(&song.artist).chars().take(80).collect();
    let before = s.used;
    let paused = !sp_limit::background_ok();
    let mut hit = None;
    for q in [format!("track:\"{t1}\" artist:\"{a1}\""), format!("{t1} {a1}")] {
        if let Some(t) = s.search(&q).await.iter().find(|t| fits(t)) {
            hit = Some(SpTrackLite::from(t));
            break;
        }
    }
    // only remember "not on Spotify" if we really searched
    if hit.is_some() || (!paused && s.used > before) {
        matches.insert(key, hit.clone());
    }
    hit
}

fn split_artists(s: &str) -> &str {
    let lower = s.to_lowercase();
    let cut = [" feat. ", " feat ", " ft. ", " ft ", " & ", ", ", " / "].iter().filter_map(|p| lower.find(p)).min().unwrap_or(s.len());
    &s[..cut]
}

// ---------- the radio ----------

pub async fn radio_build(
    app: Ctx,
    player_state: &PlayerState,
    storage: &Storage,
    feature_state: &FeatureState,
    req: RadioRequest,
) -> Result<RadioResult, String> {
    let seed = &req.seed;
    let anchor = req.anchor.as_ref().filter(|a| a.id != seed.id && !a.artists.is_empty());
    let seed_ids: HashSet<&str> = seed.artists.iter().map(|a| a.id.as_str()).collect();
    let main = seed.artists.first().ok_or("This song has no artist")?.clone();
    let is_seed_artist = |artists: &[Artist]| artists.iter().any(|a| seed_ids.contains(a.id.as_str()));

    let mut cands: HashMap<String, (UiTrack, Signals)> = HashMap::new();

    // 1 + 2: ListenBrainz and Spotify's own radio at the same time
    let mut need_token = false;
    let lb = async {
        let mut songs = Vec::new();
        let mut via = String::new();
        let mut calls = 0;
        let mut attempts: Vec<(String, &str, &str)> = seed.artists.iter().take(3).map(|a| (a.name.clone(), "artist", "easy")).collect();
        attempts.push((main.name.clone(), "artist", "medium"));
        let mut no_token = false;
        for (name, kind, mode) in &attempts {
            if calls > 0 {
                tokio::time::sleep(Duration::from_millis(1100)).await; // 1 request per second
            }
            calls += 1;
            match listenbrainz::lb_radio(app.clone(), name.clone(), Some(mode.to_string()), Some(kind.to_string())).await {
                Ok(s) if !s.is_empty() => {
                    songs = s;
                    via = format!("{name} ({mode})");
                    break;
                }
                Ok(_) => {}
                Err(e) if e.starts_with("NO_TOKEN") => {
                    no_token = true;
                    break;
                }
                Err(e) => eprintln!("[radio] ListenBrainz: {e}"),
            }
        }
        (songs, via, no_token)
    };
    let spotify = async {
        if seed.uri.is_empty() {
            return vec![];
        }
        // needs the librespot player session; the Web Playback SDK window has none, so skip quietly
        if !player::has_engine(player_state).await {
            return vec![];
        }
        player::spotify_radio(seed.uri.clone(), Some(40), player_state).await.unwrap_or_else(|e| {
            eprintln!("[radio] Spotify radio: {e}");
            vec![]
        })
    };
    // the style to stay in: the seed artist's genres and similar artists (Deezer)
    let style = async {
        let here = style_lookup::seed_style(&app, &main.name).await;
        let Some(first) = anchor.and_then(|a| a.artists.first()) else { return (here, None) };
        (here, Some(style_lookup::seed_style(&app, &first.name).await))
    };
    let ((mut lb_songs, mut lb_via, no_token), spotify_songs, (here_style, anchor_style)) = join3(lb, spotify, style).await;
    need_token |= no_token;

    // MusicBrainz style tags only when nothing else knows this artist
    if lb_songs.is_empty() && spotify_songs.is_empty() && !no_token {
        if let Ok(tags) = listenbrainz::mb_artist_tags(main.name.clone()).await {
            for tag in tags.iter().take(3) {
                tokio::time::sleep(Duration::from_millis(1100)).await;
                if let Ok(s) = listenbrainz::lb_radio(app.clone(), tag.clone(), Some("easy".into()), Some("tag".into())).await {
                    if !s.is_empty() {
                        lb_songs = s;
                        lb_via = format!("style \"{tag}\"");
                        break;
                    }
                }
            }
        }
    }

    // still nothing (an artist ListenBrainz doesn't know): the top songs of
    // the artists Deezer calls similar
    if lb_songs.is_empty() && !here_style.related.is_empty() {
        let mut related: Vec<&String> = here_style.related.iter().collect();
        related.sort();
        let tops = futures_util::future::join_all(related.into_iter().take(5).map(|name| style_lookup::artist_top_songs(name, 5))).await;
        lb_songs = tops.into_iter().flatten().collect();
        if !lb_songs.is_empty() {
            lb_via = "similar artists (Deezer)".into();
        }
    }

    let token = player::web_access_token(&app).await.ok();
    let mut searcher = Searcher::new(token).on(&app);

    let mut matches = load_matches(&app);
    let mut lb_found = 0;
    for (rank, song) in lb_songs.iter().take(30).enumerate() {
        if let Some(t) = find_on_spotify(&mut searcher, &mut matches, song).await {
            lb_found += 1;
            let same = is_seed_artist(&t.artists);
            let ui = UiTrack { id: ui_id(&t.id, &t.uri), uri: t.uri, name: t.name, artists: t.artists, album: t.album, duration_ms: t.duration_ms, cover_url: t.cover_url, isrc: None };
            add_cand(&mut cands, ui, &|s| {
                s.lb_rank = Some(s.lb_rank.map_or(rank as u32, |r| r.min(rank as u32)));
                s.same_artist |= same;
            });
        }
    }
    save_matches(&app, &mut matches);

    let from_spotify = spotify_songs.len();
    for (rank, song) in spotify_songs.into_iter().enumerate() {
        let artists: Vec<Artist> = song.artists.into_iter().map(|a| Artist { id: a.id, name: a.name }).collect();
        let same = is_seed_artist(&artists);
        let ui = UiTrack { id: ui_id(&song.id, &song.uri), uri: song.uri, name: song.name, artists, album: song.album, duration_ms: song.duration_ms, cover_url: song.cover_url, isrc: None };
        add_cand(&mut cands, ui, &|s| {
            s.spotify_rank = Some(s.spotify_rank.map_or(rank as u32, |r| r.min(rank as u32)));
            s.same_artist |= same;
        });
    }

    // 3. your playlists that hold the seed artist
    let with_seed: Vec<&UiPlaylist> = req.playlists.iter().filter(|p| p.tracks.iter().any(|t| is_seed_artist(&t.artists))).collect();
    let mut shared: HashMap<&str, u32> = HashMap::new();
    for p in &with_seed {
        let ids: HashSet<&str> = p.tracks.iter().flat_map(|t| t.artists.iter().map(|a| a.id.as_str())).collect();
        ids.into_iter().for_each(|id| *shared.entry(id).or_default() += 1);
    }
    for p in &with_seed {
        for t in &p.tracks {
            if !is_seed_artist(&t.artists) {
                let n = t.artists.iter().map(|a| shared.get(a.id.as_str()).copied().unwrap_or(0)).max().unwrap_or(0);
                add_cand(&mut cands, t.clone(), &|s| s.shared_playlists += n);
            }
        }
    }

    // 4. a few more by the seed artist (the radio caps these) and by their collaborators
    let own: Vec<SpTrack> = searcher.search(&format!("artist:\"{}\"", main.name)).await.into_iter().filter(|t| is_seed_artist(&t.artists)).collect();
    let mut collaborators: Vec<(String, String)> = Vec::new();
    for t in &own {
        add_cand(&mut cands, t.ui(), &|s| s.same_artist = true);
        for a in &t.artists {
            if !seed_ids.contains(a.id.as_str()) && !collaborators.iter().any(|(id, _)| id == &a.id) {
                collaborators.push((a.id.clone(), a.name.clone()));
            }
        }
    }
    let collab_ids: HashSet<String> = collaborators.iter().map(|(id, _)| id.clone()).collect();
    for (_, name) in collaborators.iter().take(2) {
        for t in searcher.search(&format!("artist:\"{name}\"")).await {
            let c = t.artists.iter().any(|a| collab_ids.contains(&a.id));
            add_cand(&mut cands, t.ui(), &|s| s.collaborator |= c);
        }
    }

    // 6. still little to go on: fill up from your own Liked Songs
    if cands.len() < 15 && !req.liked.is_empty() {
        let salt = storage::now();
        let mut liked: Vec<&UiTrack> = req.liked.iter().collect();
        liked.sort_by_key(|t| hash(&t.id) ^ salt);
        for t in liked.into_iter().take(20) {
            let same = is_seed_artist(&t.artists);
            add_cand(&mut cands, t.clone(), &|s| s.same_artist |= same);
        }
    }

    // 5. your most played artists get a boost
    let top: HashSet<&str> = req.top_artists.iter().map(String::as_str).collect();
    for (t, s) in cands.values_mut() {
        if t.artists.iter().any(|a| top.contains(a.id.as_str())) {
            s.top_artist = true;
        }
    }

    // style guard: how far is each candidate from the radio's style?
    let (style_genres, related) = {
        let mut related = here_style.related;
        let genres = match anchor_style {
            Some(a) => {
                related.extend(a.related);
                // the radio's first song sets the style; the song playing now
                // adds its genres only if they are close to that
                let mut g = if a.genres.is_empty() { here_style.genres.clone() } else { a.genres.clone() };
                if !a.genres.is_empty() && genres_gap(&a.genres, &here_style.genres).is_some_and(|d| d <= 0.5) {
                    g.extend(here_style.genres.iter().filter(|x| !a.genres.contains(x)));
                }
                g
            }
            None => here_style.genres,
        };
        (genres, related)
    };
    let is_related = |t: &UiTrack| t.artists.iter().any(|a| related.contains(&norm(&a.name)));
    for (t, s) in cands.values_mut() {
        s.style_related = is_related(t);
    }
    if !style_genres.is_empty() {
        // look up the artists that matter most first; similar artists need no check
        let mut order: Vec<(f32, &UiTrack)> = cands.values().filter(|(t, s)| !s.style_related && !is_seed_artist(&t.artists)).map(|(t, s)| (score(s), t)).collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        let names: Vec<String> = order.iter().flat_map(|(_, t)| t.artists.iter().take(2).map(|a| a.name.clone())).collect();
        let genres = style_lookup::genres_for(&app, names, 40, Duration::from_secs(6)).await;
        for (t, s) in cands.values_mut() {
            s.genre_gap = t.artists.iter().filter_map(|a| genres.get(&norm(&a.name))).filter_map(|g| genres_gap(&style_genres, g)).reduce(f32::min);
        }
    }
    // energy: keep the mood close to the song playing now
    let ids: Vec<String> = std::iter::once(seed.id.clone()).chain(anchor.map(|a| a.id.clone())).chain(cands.keys().cloned()).collect();
    let energy = features::energies(&app, &feature_state, &ids).await;
    if let Some(e0) = energy.get(&seed.id).or_else(|| anchor.and_then(|a| energy.get(&a.id))) {
        for (id, (_, s)) in cands.iter_mut() {
            s.energy_gap = energy.get(id).map(|e| (e - e0).abs());
        }
    }
    let far = cands.values().filter(|(_, s)| s.too_far()).count();

    eprintln!(
        "[radio] style {:?}, {} similar artists, {} songs with known energy, {} too far from the style",
        style_genres,
        related.len(),
        energy.len(),
        far
    );
    eprintln!(
        "[radio] \"{}\": ListenBrainz {} songs via {} ({} found on Spotify), Spotify radio {}, {} collaborators, {} of your playlists, {} searches, {} candidates",
        seed.name,
        lb_songs.len(),
        if lb_via.is_empty() { "nothing" } else { &lb_via },
        lb_found,
        from_spotify,
        collaborators.len(),
        with_seed.len(),
        searcher.used,
        cands.len()
    );

    // score and order (kickgate-core)
    let filter = crate::filters::ai_filter(req.allowlist);
    let taste = storage.taste();
    let candidates: Vec<Candidate> = cands
        .values()
        .map(|(t, s)| Candidate {
            track: Track { id: t.id.clone(), name: t.name.clone(), artists: t.artists.clone(), duration_ms: t.duration_ms, features: None },
            signals: s.clone(),
        })
        .collect();
    let salt = storage::now() ^ 0x9E37_79B9_7F4A_7C15;
    let jitter = |id: &str| (hash(id) ^ salt).wrapping_mul(0x0100_0000_01B3) % 1000;
    let seed_artist = req.seed_artist.clone().or(Some(main.id.clone()));
    let ids = plan(candidates, &req.exclude.into_iter().collect(), &filter, &taste, seed_artist.as_deref(), |id| jitter(id) as f32 / 1000.0, req.limit);

    let songs = ids
        .into_iter()
        .filter_map(|id| cands.remove(&id))
        .map(|(t, s)| {
            let why = why::radio_reasons(&s, &main.name, t.artists.first().map_or("", |a| a.name.as_str()));
            Pick { id: t.id, uri: t.uri, name: t.name, artists: t.artists, album: t.album, duration_ms: t.duration_ms, cover_url: t.cover_url, signals: s, why }
        })
        .collect();
    let mut sources = Vec::new();
    if lb_found > 0 {
        sources.push("ListenBrainz");
    }
    if from_spotify > 0 {
        sources.push("Spotify");
    }
    if !with_seed.is_empty() {
        sources.push("your playlists");
    }
    Ok(RadioResult { songs, sources, need_token })
}

type Cands = HashMap<String, (UiTrack, Signals)>;

fn add_cand(cands: &mut Cands, t: UiTrack, f: &dyn Fn(&mut Signals)) {
    if t.uri.is_empty() {
        return;
    }
    let e = cands.entry(t.id.clone()).or_insert_with(|| (t, Signals::default()));
    f(&mut e.1);
}

fn hash(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01B3);
    }
    h
}

use crate::storage;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidal_query_drops_spotify_fields() {
        assert_eq!(tidal_query("track:\"Fenomeno\" artist:\"Vasilis Karras\""), "Fenomeno Vasilis Karras");
        assert_eq!(tidal_query("Fenomeno Vasilis Karras"), "Fenomeno Vasilis Karras");
        assert_eq!(tidal_query("genre:\"phonk\" year:1990-1998"), "");
        assert_eq!(tidal_query("artist:\"AC/DC\""), "AC/DC");
    }

    #[test]
    fn titles_and_names_compare_loosely() {
        assert_eq!(strip_title("Song (feat. X) - Remastered 2011"), "song");
        assert_eq!(norm("Beyoncé & JAY-Z"), "beyonce jay z");
        assert_eq!(split_artists("A feat. B"), "A");
        assert_eq!(split_artists("A & B"), "A");
    }
}
