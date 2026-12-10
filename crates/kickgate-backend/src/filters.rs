//! The AI blocker and "hide forever", on the Rust side.
//!
//! - **Community blocklist**: shipped inside the app (`blocklist/ai-artists.toml`)
//!   and refreshed from GitHub at start ([`blocklist_refresh`]), so new entries
//!   reach everyone without a new release. The last download is kept in
//!   `blocklist-latest.toml` for offline starts.
//! - **Your lists** (`filters.json` in the app's data folder): artists you
//!   reported as AI, artists and songs you hid forever, artists you marked as
//!   real ("allow anyway"), and the results of the automatic check.
//! - **Report as AI** ([`filter_report`]): hides the artist for you at once and
//!   opens a ready-filled GitHub issue, so the community list can grow.
//! - **Automatic check** ([`ai_check_artist`]): for the artist of the song that
//!   is playing, looks at how much and how fast they release on Spotify and
//!   whether they exist outside streaming (MusicBrainz). Suspicious artists get
//!   a "Maybe AI" label; they are only hidden in strict mode.
//!
//! The page asks for a [`Snapshot`] (who is blocked/suspicious/hidden and why)
//! and only looks things up in it; every decision is made here and in
//! kickgate-core/src/ai_filter.rs. Radio and Home use [`ai_filter`].

use crate::Ctx;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use kickgate_core::ai_filter::{
    name_mentions_ai, suspicion, AiFilter, ArtistStats, Blocklist, BlocklistEntry, Verdict,
};
use kickgate_core::model::Artist;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::spotify::Api;
use crate::storage::now;

/// Where the newest community list lives.
const BLOCKLIST_URL: &str =
    "https://raw.githubusercontent.com/F1Grass/Kickgate/main/blocklist/ai-artists.toml";
/// Where "Report as AI" sends people (a GitHub issue form, see .github/ISSUE_TEMPLATE).
const REPORT_URL: &str = "https://github.com/F1Grass/Kickgate/issues/new";
/// An automatic check is redone after this long.
const RECHECK_SECS: u64 = 30 * 86_400;
/// At most one automatic check this often, to stay far from Spotify's rate limit.
const CHECK_GAP: Duration = Duration::from_secs(20);
const USER_AGENT: &str = concat!(
    "Kickgate/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/F1Grass/Kickgate )"
);

#[derive(Serialize, Deserialize, Clone, Default)]
struct Named {
    name: String,
    /// For a song: its artist. For a report: the song that was reported.
    #[serde(default)]
    extra: String,
    #[serde(default)]
    at: u64,
}

#[derive(Serialize, Deserialize, Clone)]
struct Checked {
    name: String,
    stats: ArtistStats,
    at: u64,
}

#[derive(Serialize, Deserialize, Clone)]
struct Saved {
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    strict: bool,
    #[serde(default)]
    reported: HashMap<String, Named>,
    #[serde(default)]
    hidden_artists: HashMap<String, Named>,
    #[serde(default)]
    hidden_tracks: HashMap<String, Named>,
    #[serde(default)]
    allowlist: HashMap<String, Named>,
    #[serde(default)]
    checked: HashMap<String, Checked>,
}
fn yes() -> bool {
    true
}
impl Default for Saved {
    fn default() -> Self {
        serde_json::from_str("{}").unwrap()
    }
}

/// Song and artist names, so the stats page can show names (listening.json only has IDs).
#[derive(Serialize, Deserialize, Default)]
struct Catalog {
    #[serde(default)]
    tracks: HashMap<String, CatalogTrack>,
    #[serde(default)]
    artists: HashMap<String, String>,
}
#[derive(Serialize, Deserialize, Clone)]
struct CatalogTrack {
    name: String,
    artist: String,
    #[serde(default)]
    cover: Option<String>,
}
const MAX_CATALOG: usize = 50_000;

struct Filters {
    dir: PathBuf,
    saved: Mutex<Saved>,
    community: RwLock<(String, bool)>, // (toml text, came from GitHub)
    catalog: Mutex<Catalog>,
    last_check: Mutex<Option<Instant>>,
    spotify_top: Mutex<HashMap<String, (Instant, Value)>>,
}

static FILTERS: OnceLock<Filters> = OnceLock::new();

fn f() -> &'static Filters {
    FILTERS.get().expect("filters::install runs at start")
}

/// Loads everything saved. Called once from main.rs at start.
pub fn install(app: &Ctx) {
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    let saved = std::fs::read_to_string(dir.join("filters.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let catalog = std::fs::read_to_string(dir.join("catalog.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let community = std::fs::read_to_string(dir.join("blocklist-latest.toml"))
        .ok()
        .filter(|t| Blocklist::from_toml(t).is_ok_and(|b| b.len() >= bundled().len()))
        .map(|t| (t, true))
        .unwrap_or_else(|| (crate::BLOCKLIST.to_string(), false));
    let _ = FILTERS.set(Filters {
        dir,
        saved: Mutex::new(saved),
        community: RwLock::new(community),
        catalog: Mutex::new(catalog),
        last_check: Mutex::new(None),
        spotify_top: Mutex::new(HashMap::new()),
    });
}

fn bundled() -> Blocklist {
    Blocklist::from_toml(crate::BLOCKLIST).unwrap_or_default()
}

fn community() -> Blocklist {
    Blocklist::from_toml(&f().community.read().unwrap().0).unwrap_or_else(|_| bundled())
}

fn write_json<T: Serialize>(file: &str, v: &T) -> Result<(), String> {
    let json = serde_json::to_string(v).map_err(|e| e.to_string())?;
    let path = f().dir.join(file);
    std::fs::create_dir_all(&f().dir).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn build(saved: &Saved, extra_allowlist: impl IntoIterator<Item = String>) -> AiFilter {
    let mut filter = AiFilter::new(community());
    filter.enabled = saved.enabled;
    filter.strict = saved.strict;
    filter.user_allowlist = saved
        .allowlist
        .keys()
        .cloned()
        .chain(extra_allowlist)
        .collect();
    filter.reported = saved
        .reported
        .iter()
        .map(|(k, v)| (k.clone(), v.name.clone()))
        .collect();
    filter.hidden_artists = saved.hidden_artists.keys().cloned().collect();
    filter.hidden_tracks = saved.hidden_tracks.keys().cloned().collect();
    filter.stats = saved
        .checked
        .iter()
        .map(|(k, v)| (k.clone(), v.stats.clone()))
        .collect();
    filter
}

/// The filter radio and Home use: community list + everything you set.
pub fn ai_filter(extra_allowlist: Vec<String>) -> AiFilter {
    build(&f().saved.lock().unwrap(), extra_allowlist)
}

// ---------- what the page gets ----------

#[derive(Serialize)]
pub struct Mark {
    /// "blocked" (confirmed AI), "suspicious" (maybe AI) or "hidden" (you hid it).
    pub status: &'static str,
    /// Why, in words, for the label's tooltip.
    pub why: String,
}

#[derive(Serialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub extra: String,
    pub at: u64,
}

#[derive(Serialize)]
pub struct AutoFlag {
    pub id: String,
    pub name: String,
    pub score: f32,
    pub reasons: Vec<String>,
}

#[derive(Serialize)]
pub struct Snapshot {
    pub enabled: bool,
    pub strict: bool,
    /// Artist ID -> label. Artists not listed are fine.
    pub artists: HashMap<String, Mark>,
    /// Song IDs you hid forever.
    pub tracks: Vec<String>,
    pub confirmed: Vec<BlocklistEntry>,
    pub suspects: Vec<BlocklistEntry>,
    pub reported: Vec<Listed>,
    pub hidden_artists: Vec<Listed>,
    pub hidden_tracks: Vec<Listed>,
    pub allowlist: Vec<Listed>,
    pub auto: Vec<AutoFlag>,
    /// Artists checked automatically so far.
    pub checked: usize,
    /// The community list is the newest one from GitHub (not only the one in the app).
    pub from_github: bool,
}

fn listed(m: &HashMap<String, Named>) -> Vec<Listed> {
    let mut v: Vec<Listed> = m
        .iter()
        .map(|(id, n)| Listed {
            id: id.clone(),
            name: n.name.clone(),
            extra: n.extra.clone(),
            at: n.at,
        })
        .collect();
    v.sort_by(|a, b| b.at.cmp(&a.at).then(a.name.cmp(&b.name)));
    v
}

fn snapshot() -> Snapshot {
    let saved = f().saved.lock().unwrap();
    let filter = build(&saved, []);
    let list = &filter.blocklist;
    let confirmed = list.confirmed();
    let suspects = list.suspects();
    // every artist anyone has an opinion about
    let mut names: HashMap<String, String> = HashMap::new();
    for e in confirmed.iter().chain(&suspects) {
        names.insert(e.id.clone(), e.name.clone());
    }
    for m in [&saved.reported, &saved.hidden_artists] {
        for (id, n) in m {
            names.insert(id.clone(), n.name.clone());
        }
    }
    for (id, c) in &saved.checked {
        names.insert(id.clone(), c.name.clone());
    }
    let mut artists = HashMap::new();
    let mut auto = Vec::new();
    for (id, name) in names {
        let mark = match filter.check_artist(&id, &name) {
            Verdict::Allowed => continue,
            Verdict::HiddenByYou => Mark {
                status: "hidden",
                why: "You hid this artist".into(),
            },
            Verdict::Blocked { evidence, .. } => Mark {
                status: "blocked",
                why: if evidence == "reported by you" {
                    "You reported this artist as AI".into()
                } else {
                    "Confirmed AI (community blocklist)".into()
                },
            },
            Verdict::Suspicious { reasons, score, .. } => {
                if saved.checked.contains_key(&id) && list.suspect(&id).is_none() {
                    auto.push(AutoFlag {
                        id: id.clone(),
                        name: name.clone(),
                        score,
                        reasons: reasons.clone(),
                    });
                }
                Mark {
                    status: "suspicious",
                    why: format!("Maybe AI: {}", reasons.join(", ")),
                }
            }
        };
        artists.insert(id, mark);
    }
    auto.sort_by_key(|a| a.name.to_lowercase());
    Snapshot {
        enabled: saved.enabled,
        strict: saved.strict,
        artists,
        tracks: saved.hidden_tracks.keys().cloned().collect(),
        confirmed,
        suspects,
        reported: listed(&saved.reported),
        hidden_artists: listed(&saved.hidden_artists),
        hidden_tracks: listed(&saved.hidden_tracks),
        allowlist: listed(&saved.allowlist),
        auto,
        checked: saved.checked.len(),
        from_github: f().community.read().unwrap().1,
    }
}

fn change(edit: impl FnOnce(&mut Saved)) -> Result<Snapshot, String> {
    {
        let mut saved = f().saved.lock().unwrap();
        edit(&mut saved);
        write_json("filters.json", &*saved)?;
    }
    Ok(snapshot())
}

impl Snapshot {
    /// Should this song stay out of lists and queues? (`id` with or without "sp-")
    pub fn hides(&self, id: &str, artist_ids: &[&str]) -> bool {
        if !self.enabled {
            return false;
        }
        let bare = id.strip_prefix("sp-").unwrap_or(id);
        if self.tracks.iter().any(|t| t == id || t.strip_prefix("sp-").unwrap_or(t) == bare) {
            return true;
        }
        artist_ids.iter().any(|a| match self.artists.get(*a) {
            Some(m) => m.status == "blocked" || m.status == "hidden" || (self.strict && m.status == "suspicious"),
            None => false,
        })
    }
}

/// Everything the page needs to label and hide songs.
pub fn filter_snapshot() -> Snapshot {
    snapshot()
}

/// The "Hide AI songs" and "Strict mode" switches.
pub fn filter_settings(enabled: bool, strict: bool) -> Result<Snapshot, String> {
    change(|s| {
        s.enabled = enabled;
        s.strict = strict;
    })
}

/// Adds (`on` = true) or removes an entry from one of your lists:
/// "hidden_artist", "hidden_track", "allow" (a real artist) or "report" (AI).
/// `extra`: for a song, its artist; for a report, the song's name.
pub fn filter_set(
    list: String,
    id: String,
    name: String,
    extra: String,
    on: bool,
) -> Result<Snapshot, String> {
    if id.is_empty() || id.len() > 64 {
        return Err("bad id".into());
    }
    change(|s| {
        let m = match list.as_str() {
            "hidden_artist" => &mut s.hidden_artists,
            "hidden_track" => &mut s.hidden_tracks,
            "allow" => &mut s.allowlist,
            "report" => &mut s.reported,
            _ => return,
        };
        if on {
            m.insert(
                id.clone(),
                Named {
                    name,
                    extra,
                    at: now(),
                },
            );
        } else {
            m.remove(&id);
        }
        // "real artist" and "AI" can't both be true
        if on && list == "allow" {
            s.reported.remove(&id);
        }
        if on && list == "report" {
            s.allowlist.remove(&id);
        }
    })
}

#[derive(Deserialize)]
pub struct ReportSong {
    id: String,
    name: String,
    artists: Vec<Artist>,
    #[serde(default)]
    uri: String,
}

/// "Report as AI": hides the artist for you right away and opens a ready-filled
/// GitHub issue in the browser, so the community list can grow. `open_issue`
/// false = only hide it here.
pub fn filter_report(
    song: ReportSong,
    artist_id: String,
    reason: String,
    open_issue: bool,
) -> Result<Snapshot, String> {
    let artist = song
        .artists
        .iter()
        .find(|a| a.id == artist_id)
        .or(song.artists.first())
        .cloned()
        .ok_or("This song has no artist")?;
    let snap = change(|s| {
        s.allowlist.remove(&artist.id);
        s.reported.insert(
            artist.id.clone(),
            Named {
                name: artist.name.clone(),
                extra: song.name.clone(),
                at: now(),
            },
        );
    })?;
    if open_issue {
        let track_link = song
            .uri
            .strip_prefix("spotify:track:")
            .map(|t| format!("https://open.spotify.com/track/{t}"))
            .unwrap_or_else(|| song.id.trim_start_matches("sp-").to_string());
        let url = reqwest::Url::parse_with_params(
            REPORT_URL,
            &[
                ("template", "ai-artist.yml"),
                ("title", &format!("AI artist: {}", artist.name)),
                ("artist-name", &artist.name),
                ("artist-id", &artist.id),
                ("song", &format!("{} ({track_link})", song.name)),
                ("why", &reason),
            ],
        )
        .map_err(|e| e.to_string())?;
        open::that_detached(url.as_str())
            .map_err(|e| format!("Could not open the browser: {e}"))?;
    }
    Ok(snap)
}

/// An open "Report as AI" issue for this artist, if someone filed one already
/// (then a 👍 on it adds your report, see .github/scripts/ai_reports.py).
pub async fn existing_report(artist_id: &str) -> Option<String> {
    if artist_id.len() != 22 || !artist_id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let client = reqwest::Client::builder().timeout(Duration::from_secs(8)).user_agent(USER_AGENT).build().ok()?;
    let q = format!("repo:F1Grass/Kickgate is:issue is:open label:ai-report {artist_id}");
    let v: serde_json::Value = client.get("https://api.github.com/search/issues").query(&[("q", q.as_str())]).send().await.ok()?.json().await.ok()?;
    v.get("items")?.as_array()?.first()?.get("html_url")?.as_str().map(|s| s.to_string())
}

/// Opens a page in the browser.
pub fn open_page(url: &str) -> Result<(), String> {
    open::that_detached(url).map_err(|e| format!("Could not open the browser: {e}"))
}

/// Opens the evidence for a blocklisted artist in the browser. Only links that
/// are in the blocklist can be opened.
pub fn open_evidence(artist_id: String) -> Result<(), String> {
    let list = community();
    let entry = list
        .get(&artist_id)
        .or(list.suspect(&artist_id))
        .ok_or("This artist is not on the list")?;
    if !entry.evidence.starts_with("https://") {
        return Err("No link for this artist".into());
    }
    open::that_detached(&entry.evidence).map_err(|e| format!("Could not open the browser: {e}"))
}

/// Downloads the newest community list from GitHub (called once at start).
pub async fn blocklist_refresh() -> Result<Snapshot, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| e.to_string())?;
    let r = client
        .get(BLOCKLIST_URL)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("blocklist download: {}", r.status()));
    }
    let text = r.text().await.map_err(|e| e.to_string())?;
    let list = Blocklist::from_toml(&text)
        .map_err(|e| format!("blocklist on GitHub is not valid: {e}"))?;
    // never replace a longer list with an older, shorter one (e.g. before an update reaches GitHub)
    if list.len() + list.suspects().len() >= bundled().len() + bundled().suspects().len() {
        let path = f().dir.join("blocklist-latest.toml");
        let _ = std::fs::create_dir_all(&f().dir);
        std::fs::write(path, &text).map_err(|e| e.to_string())?;
        *f().community.write().unwrap() = (text, true);
    }
    Ok(snapshot())
}

// ---------- automatic check ----------

/// Days since 1970-01-01 for a Spotify release date ("2024-05-01", "2024-05" or "2024").
fn days_from_date(d: &str) -> Option<i64> {
    let mut parts = d.split('-').map(|p| p.parse::<i64>().ok());
    let y = parts.next()??;
    let m = parts.next().flatten().unwrap_or(1);
    let day = parts.next().flatten().unwrap_or(1);
    // Howard Hinnant's days_from_civil
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[derive(Deserialize)]
struct Albums {
    #[serde(default)]
    items: Vec<AlbumItem>,
    #[serde(default)]
    total: u32,
}
#[derive(Deserialize)]
struct AlbumItem {
    #[serde(default)]
    release_date: String,
    #[serde(default)]
    total_tracks: u32,
}

async fn spotify_catalog(
    app: &Ctx,
    artist_id: &str,
) -> Result<(u32, u32, u32, Option<u32>), String> {
    let api = Api::new(app).await?;
    let path = |limit: u32, offset: u32| {
        format!(
            "/artists/{artist_id}/albums?include_groups=album,single&limit={limit}&offset={offset}"
        )
    };
    // new Spotify apps may get at most 10 per page
    let (first, limit): (Albums, u32) = match api.get(&path(50, 0)).await {
        Ok(a) => (a, 50),
        Err(e) if e.starts_with("400") => (api.get(&path(10, 0)).await?, 10),
        Err(e) => return Err(e),
    };
    let mut items = first.items;
    let mut saw_oldest = first.total <= limit;
    if !saw_oldest {
        // the oldest releases, to know when the artist started
        if let Ok(last) = api.get::<Albums>(&path(limit, first.total - limit)).await {
            items.extend(last.items);
            saw_oldest = true;
        }
    }
    let today = (now() / 86_400) as i64;
    let dates: Vec<i64> = items
        .iter()
        .filter_map(|a| days_from_date(&a.release_date))
        .collect();
    let last_30 = dates.iter().filter(|&&d| today - d <= 30).count() as u32;
    let last_year = dates.iter().filter(|&&d| today - d <= 365).count() as u32;
    let fetched = items.len().max(1) as u32;
    let tracks_seen: u32 = items.iter().map(|a| a.total_tracks).sum();
    let total_tracks = if first.total > fetched {
        tracks_seen * first.total / fetched
    } else {
        tracks_seen
    };
    // the oldest release is only known when we saw the end of the catalogue
    let first_days = dates
        .iter()
        .min()
        .filter(|_| saw_oldest)
        .map(|&d| (today - d).max(0) as u32);
    Ok((last_30, last_year, total_tracks, first_days))
}

/// Is the artist known outside streaming? MusicBrainz entry with a start date
/// before 2022 (before AI songs took off) or links to Wikipedia, Discogs,
/// an official site, Bandcamp, concerts...
async fn musicbrainz_presence(name: &str) -> Result<bool, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| e.to_string())?;
    let query = format!("artist:\"{}\"", name.replace('"', ""));
    let url = reqwest::Url::parse_with_params(
        "https://musicbrainz.org/ws/2/artist",
        &[("query", query.as_str()), ("fmt", "json"), ("limit", "5")],
    )
    .map_err(|e| e.to_string())?;
    let v: Value = client
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let lower = name.to_lowercase();
    let Some(hit) = v["artists"].as_array().and_then(|a| {
        a.iter().find(|x| {
            x["score"].as_u64().unwrap_or(0) >= 90
                && x["name"]
                    .as_str()
                    .is_some_and(|n| n.to_lowercase() == lower)
        })
    }) else {
        return Ok(false);
    };
    let begin_year = hit["life-span"]["begin"]
        .as_str()
        .and_then(|b| b.get(..4))
        .and_then(|y| y.parse::<u32>().ok());
    if begin_year.is_some_and(|y| y < 2022) {
        return Ok(true);
    }
    let Some(mbid) = hit["id"].as_str() else {
        return Ok(false);
    };
    tokio::time::sleep(Duration::from_millis(1100)).await; // MusicBrainz: 1 request per second
    let v: Value = client
        .get(format!(
            "https://musicbrainz.org/ws/2/artist/{mbid}?inc=url-rels&fmt=json"
        ))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    const REAL: [&str; 10] = [
        "wikipedia",
        "wikidata",
        "discogs",
        "official homepage",
        "bandcamp",
        "songkick",
        "setlistfm",
        "allmusic",
        "myspace",
        "soundcloud",
    ];
    Ok(v["relations"].as_array().is_some_and(|r| {
        r.iter()
            .any(|x| x["type"].as_str().is_some_and(|t| REAL.contains(&t)))
    }))
}

/// Checks the artist of the song that is playing (at most one every 20 s, each
/// artist once a month). Returns a new snapshot when something was checked.
pub async fn ai_check_artist(
    app: Ctx,
    id: String,
    name: String,
) -> Result<Option<Snapshot>, String> {
    if id.len() != 22 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Ok(None);
    }
    {
        let saved = f().saved.lock().unwrap();
        let list = community();
        let fresh = saved
            .checked
            .get(&id)
            .is_some_and(|c| now().saturating_sub(c.at) < RECHECK_SECS);
        if fresh
            || list.get(&id).is_some()
            || list.suspect(&id).is_some()
            || saved.allowlist.contains_key(&id)
            || saved.reported.contains_key(&id)
        {
            return Ok(None);
        }
        let mut last = f().last_check.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < CHECK_GAP) {
            return Ok(None);
        }
        *last = Some(Instant::now());
    }
    let (releases_last_30_days, releases_last_year, total_tracks, first_release_days_ago) =
        spotify_catalog(&app, &id).await?;
    let has_external_presence = musicbrainz_presence(&name).await.unwrap_or(true); // offline: give the benefit of the doubt
    let stats = ArtistStats {
        releases_last_30_days,
        releases_last_year,
        total_tracks,
        first_release_days_ago,
        has_external_presence,
        name_mentions_ai: name_mentions_ai(&name),
    };
    let (score, reasons) = suspicion(&stats);
    eprintln!("[ai-check] {name}: score {score:.1} {reasons:?}");
    let snap = change(|s| {
        s.checked.insert(
            id.clone(),
            Checked {
                name: name.clone(),
                stats,
                at: now(),
            },
        );
    })?;
    Ok(Some(snap))
}

// ---------- true shuffle ----------

/// A new random order for these songs (see kickgate-core/src/shuffle.rs).
pub fn shuffle_order(items: Vec<kickgate_core::shuffle::Item>) -> Vec<String> {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1);
    kickgate_core::shuffle::shuffle(&items, seed ^ (items.len() as u64).rotate_left(32))
}

// ---------- listening stats ----------

#[derive(Deserialize)]
pub struct NoteSong {
    id: String,
    name: String,
    artists: Vec<Artist>,
    #[serde(default, rename = "coverUrl")]
    cover_url: Option<String>,
}

/// Remembers a song's name (and its artists' names) for the stats page.
pub fn stats_note(song: NoteSong) -> Result<(), String> {
    let mut c = f().catalog.lock().unwrap();
    if c.tracks.len() >= MAX_CATALOG && !c.tracks.contains_key(&song.id) {
        return Ok(());
    }
    for a in &song.artists {
        if !a.id.is_empty() {
            c.artists.insert(a.id.clone(), a.name.clone());
        }
    }
    let artist = song
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    c.tracks.insert(
        song.id,
        CatalogTrack {
            name: song.name,
            artist,
            cover: song.cover_url,
        },
    );
    write_json("catalog.json", &*c)
}

#[derive(Serialize)]
pub struct TopRow {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub cover: Option<String>,
    pub plays: u32,
    pub minutes: u32,
}

#[derive(Serialize)]
pub struct StatsView {
    #[serde(flatten)]
    pub stats: kickgate_core::stats::Stats,
    pub tracks: Vec<TopRow>,
    pub artist_rows: Vec<TopRow>,
}

/// Your listening stats: `days` back (None = all time), in your time zone.
pub fn stats(
    storage: &crate::storage::Storage,
    days: Option<u32>,
    utc_offset_min: i32,
) -> StatsView {
    let events = storage.events();
    let mut stats = kickgate_core::stats::compute(&events, now(), days, utc_offset_min, 30);
    let c = f().catalog.lock().unwrap();
    let tracks = std::mem::take(&mut stats.top_tracks)
        .into_iter()
        // a song Kickgate never learned the name of (older versions) would only
        // show as "Unknown song": it still counts in the totals, but isn't listed
        .filter_map(|t| {
            let known = c.tracks.get(&t.id)?;
            Some(TopRow {
                name: known.name.clone(),
                artist: known.artist.clone(),
                cover: known.cover.clone(),
                id: t.id,
                plays: t.plays,
                minutes: t.minutes,
            })
        })
        .take(20)
        .collect();
    let artist_rows = std::mem::take(&mut stats.top_artists)
        .into_iter()
        .filter_map(|t| {
            Some(TopRow {
                name: c.artists.get(&t.id)?.clone(),
                artist: String::new(),
                cover: None,
                id: t.id,
                plays: t.plays,
                minutes: t.minutes,
            })
        })
        .take(20)
        .collect();
    StatsView {
        stats,
        tracks,
        artist_rows,
    }
}

/// Spotify's own view of your top songs and artists ("short_term" = 4 weeks,
/// "medium_term" = 6 months, "long_term" = about a year). Kept for 30 minutes,
/// so opening the page again costs no Spotify requests.
pub async fn stats_spotify(app: Ctx, range: String) -> Result<Value, String> {
    if !["short_term", "medium_term", "long_term"].contains(&range.as_str()) {
        return Err("bad range".into());
    }
    if let Some((at, v)) = f().spotify_top.lock().unwrap().get(&range) {
        if at.elapsed() < Duration::from_secs(1800) {
            return Ok(v.clone());
        }
    }
    let api = Api::new(&app).await?;
    let tracks: Value = api
        .get(&format!("/me/top/tracks?limit=20&time_range={range}"))
        .await?;
    let artists: Value = api
        .get(&format!("/me/top/artists?limit=20&time_range={range}"))
        .await?;
    let pick_img = |imgs: &Value| {
        imgs.as_array()
            .and_then(|a| {
                a.iter()
                    .rev()
                    .find(|i| i["width"].as_u64().unwrap_or(0) >= 160)
                    .or(a.first())
            })
            .and_then(|i| i["url"].as_str())
            .map(str::to_string)
    };
    let t: Vec<Value> = tracks["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            let artist = x["artists"].as_array().map(|a| a.iter().filter_map(|a| a["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            serde_json::json!({ "id": format!("sp-{}", x["id"].as_str().unwrap_or("")), "uri": x["uri"], "name": x["name"], "artist": artist, "cover": pick_img(&x["album"]["images"]) })
        })
        .collect();
    let a: Vec<Value> = artists["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| serde_json::json!({ "id": x["id"], "name": x["name"], "cover": pick_img(&x["images"]) }))
        .collect();
    let v = serde_json::json!({ "tracks": t, "artists": a });
    f().spotify_top
        .lock()
        .unwrap()
        .insert(range, (Instant::now(), v.clone()));
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(days_from_date("1970-01-01"), Some(0));
        assert_eq!(days_from_date("2000-03-01"), Some(11_017));
        assert_eq!(days_from_date("2024"), days_from_date("2024-01-01"));
        assert_eq!(days_from_date("2024-02"), days_from_date("2024-02-01"));
        assert_eq!(days_from_date(""), None);
    }
}
