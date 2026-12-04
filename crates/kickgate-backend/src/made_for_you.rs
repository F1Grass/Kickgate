//! Kickgate's own "Made for you" mixes, besides the artist mixes on Home
//! (home_load.rs): one mix for each of your styles, and new songs from the
//! artists you listen to. Everything comes from this person's own listening.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::Mutex;

use crate::spotify::{Api, SpAlbum, SpImage, SpTrack, UiTrack};
use crate::{genres, storage, Ctx};

/// One extra tile on Home.
#[derive(Clone)]
pub struct ExtraMix {
    pub title: String,
    pub subtitle: String,
    pub tracks: Vec<UiTrack>,
}

fn daily(id: &str, day: u64) -> u64 {
    let mut x = day ^ 0x9E37_79B9;
    for c in id.bytes() {
        x = x.wrapping_mul(31).wrapping_add(c as u64);
    }
    x
}

fn title_case(s: &str) -> String {
    s.split(' ')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A mix for each of your top styles, made from songs you already know (Liked
/// Songs, most played), a new order every day. A style needs at least 8 songs,
/// and a mix that is mostly the same songs as another one is left out.
pub async fn style_mixes(app: &Ctx, pool: &[UiTrack]) -> Vec<ExtraMix> {
    let styles = genres::my_styles(app.clone(), pool.to_vec(), 0).await.mine;
    let ids: Vec<String> = pool.iter().flat_map(|t| t.artists.iter().take(2).map(|a| a.id.clone())).collect();
    let known = genres::artist_genres(app, &ids).await;
    let day = storage::now() / 86_400;
    let mut out: Vec<ExtraMix> = Vec::new();
    let mut used: Vec<HashSet<String>> = Vec::new();
    for style in styles.iter().take(6) {
        let mut songs: Vec<&UiTrack> = pool
            .iter()
            .filter(|t| t.artists.iter().take(2).any(|a| known.get(&a.id).is_some_and(|g| g.iter().any(|x| x == style))))
            .collect();
        if songs.len() < 8 {
            continue;
        }
        songs.sort_by_key(|t| daily(&t.id, day));
        let songs: Vec<UiTrack> = songs.into_iter().take(30).cloned().collect();
        let set: HashSet<String> = songs.iter().map(|t| t.id.clone()).collect();
        if used.iter().any(|u| u.intersection(&set).count() * 10 > set.len() * 7) {
            continue;
        }
        let mut names: Vec<String> = Vec::new();
        for t in &songs {
            if let Some(a) = t.artists.first() {
                if !names.contains(&a.name) {
                    names.push(a.name.clone());
                }
            }
        }
        used.push(set);
        out.push(ExtraMix { title: title_case(style), subtitle: names.into_iter().take(3).collect::<Vec<_>>().join(", "), tracks: songs });
        if out.len() == 3 {
            break;
        }
    }
    out
}

/// New songs (last 8 weeks) from your top artists, newest first. Asked at most
/// every 6 hours: about a dozen small Spotify requests.
pub async fn new_releases(app: &Ctx) -> Option<ExtraMix> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Option<ExtraMix>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    let mut saved = cache.lock().await;
    if let Some((at, mix)) = saved.as_ref() {
        // nothing found (or Spotify was busy): ask again after 30 minutes, not 6 hours
        let keep = if mix.is_some() { 6 * 3600 } else { 1800 };
        if at.elapsed() < Duration::from_secs(keep) {
            return mix.clone();
        }
    }
    // also remembered on disk, so starting Kickgate again doesn't ask Spotify again
    let file = app.path().app_data_dir().ok().map(|d| d.join("new-for-you.json"));
    #[derive(serde::Serialize, Deserialize)]
    struct Saved {
        at: u64,
        subtitle: String,
        tracks: Vec<UiTrack>,
    }
    if let Some(f) = &file {
        if let Some(d) = std::fs::read_to_string(f).ok().and_then(|t| serde_json::from_str::<Saved>(&t).ok()) {
            let keep = if d.tracks.is_empty() { 1800 } else { 6 * 3600 };
            if storage::now().saturating_sub(d.at) < keep {
                let mix = (!d.tracks.is_empty()).then(|| ExtraMix { title: "New for you".into(), subtitle: d.subtitle, tracks: d.tracks });
                *saved = Some((Instant::now(), mix.clone()));
                return mix;
            }
        }
    }
    let mix = fetch_new_releases(app).await;
    *saved = Some((Instant::now(), mix.clone()));
    if let Some(f) = &file {
        let d = Saved { at: storage::now(), subtitle: mix.as_ref().map(|m| m.subtitle.clone()).unwrap_or_default(), tracks: mix.as_ref().map(|m| m.tracks.clone()).unwrap_or_default() };
        if let Ok(t) = serde_json::to_string(&d) {
            let _ = std::fs::write(f, t);
        }
    }
    mix
}

#[derive(Deserialize, Clone)]
struct AlbumRef {
    id: String,
    #[serde(default)]
    release_date: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    images: Vec<SpImage>,
    #[serde(default)]
    album_type: String,
}

#[derive(Deserialize)]
struct TrackPage {
    #[serde(default)]
    items: Vec<serde_json::Value>,
}

async fn fetch_new_releases(app: &Ctx) -> Option<ExtraMix> {
    #[derive(Deserialize)]
    struct Page {
        #[serde(default)]
        items: Vec<Option<AlbumRef>>,
    }
    let api = Api::new(app).await.ok()?;
    let top = crate::flow_build::top_artists(app).await;
    if top.is_empty() {
        eprintln!("[made for you] new releases: no top artists yet");
        return None;
    }
    let top_ids: HashSet<&str> = top.iter().map(|(id, _)| id.as_str()).collect();
    // "YYYY-MM-DD" of 8 weeks ago; Spotify sometimes gives only "YYYY" or "YYYY-MM"
    let since = date_days_ago(56);
    let mut fresh: Vec<AlbumRef> = Vec::new();
    for (id, _) in top.iter().take(12) {
        // Spotify busy with what you clicked: wait a little (up to 20 s) instead of giving up
        let mut waited = 0;
        while !crate::sp_limit::background_ok() && waited < 10 {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            waited += 1;
        }
        if waited == 10 {
            eprintln!("[made for you] new releases: Spotify stayed busy, checked {} artists", fresh.len());
            break;
        }
        let path = format!("/artists/{id}/albums?include_groups=album,single&limit=5");
        match api.get::<Page>(&path).await {
            Ok(p) => {
                for a in p.items.into_iter().flatten() {
                    if a.release_date.len() == 10 && a.release_date >= since && !fresh.iter().any(|x| x.id == a.id) {
                        fresh.push(a);
                    }
                }
            }
            Err(e) => {
                eprintln!("[made for you] new releases: {e}");
                break;
            }
        }
    }
    if fresh.is_empty() {
        eprintln!("[made for you] new releases: none from your top artists in the last 8 weeks");
        return None;
    }
    // newest first; Spotify answers 403 to the several-albums call (/albums?ids=) for
    // personal apps, so each record's songs are asked for on their own
    fresh.sort_by(|a, b| b.release_date.cmp(&a.release_date));
    fresh.truncate(12);
    let n_records = fresh.len();
    let mut tracks: Vec<UiTrack> = Vec::new();
    let mut seen: HashMap<String, ()> = HashMap::new();
    let mut asked = 0;
    for al in fresh {
        // Spotify's shared budget (sp_limit) runs low after Home: wait for it, don't stop
        let mut waited = 0;
        while !crate::sp_limit::background_ok() && waited < 15 {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            waited += 1;
        }
        if waited == 15 {
            eprintln!("[made for you] new releases: Spotify stayed busy after {asked} records");
            break;
        }
        asked += 1;
        let items = match api.get::<TrackPage>(&format!("/albums/{}/tracks?limit=20", al.id)).await {
            Ok(p) => p.items,
            Err(e) => {
                eprintln!("[made for you] new releases, album songs: {e}");
                break;
            }
        };
        let take = if al.album_type == "album" { 2 } else { 3 };
        let mut n = 0;
        for v in items {
            let Ok(mut t) = serde_json::from_value::<SpTrack>(v) else { continue };
            // only songs your artists are really on
            if !t.artists.iter().any(|a| top_ids.contains(a.id.as_str())) || t.uri.is_empty() {
                continue;
            }
            let key = format!("{}|{}", t.name.to_lowercase(), t.artists.first().map(|a| a.id.as_str()).unwrap_or(""));
            if seen.insert(key, ()).is_some() {
                continue;
            }
            // at most 3 songs per artist, so one busy artist doesn't fill the whole mix
            let first = t.artists.first().map(|a| a.id.clone()).unwrap_or_default();
            if tracks.iter().filter(|x| x.artists.first().is_some_and(|a| a.id == first)).count() >= 3 {
                continue;
            }
            t.album = Some(SpAlbum { name: al.name.clone(), images: al.images.clone() });
            tracks.push(t.ui());
            n += 1;
            if n == take {
                break;
            }
        }
        if tracks.len() >= 30 {
            break;
        }
    }
    if tracks.len() < 3 {
        eprintln!("[made for you] new releases: only {} songs from {asked} of {n_records} new records", tracks.len());
        return None;
    }
    eprintln!("[made for you] new releases: {} songs", tracks.len());
    let mut names: Vec<String> = Vec::new();
    for t in &tracks {
        if let Some(a) = t.artists.first() {
            if !names.contains(&a.name) {
                names.push(a.name.clone());
            }
        }
    }
    Some(ExtraMix { title: "New for you".into(), subtitle: names.into_iter().take(3).collect::<Vec<_>>().join(", "), tracks })
}

/// The date `days` ago as "YYYY-MM-DD" (UTC).
fn date_days_ago(days: u64) -> String {
    let d = (storage::now() / 86_400).saturating_sub(days) as i64;
    // civil-from-days (Howard Hinnant)
    let z = d + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates() {
        assert_eq!(date_days_ago(0).len(), 10);
        assert_eq!(title_case("electro house"), "Electro House");
    }
}
