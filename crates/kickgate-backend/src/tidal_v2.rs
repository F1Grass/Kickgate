//! Tidal's official API (openapi.tidal.com/v2), used when you log in with your
//! own developer.tidal.com key: your playlists, favorites and search.
//! (Keys that log in with a code use the older API in `tidal.rs`.)
//!
//! Answers follow JSON:API: a list of `{id, type}` in `data`, the details of
//! each in `included`, and `links.next` for the next page.

use std::collections::HashMap;

use kickgate_core::model::Artist;
use kickgate_core::source::tidal_uri;
use kickgate_core::tidal::iso_duration_ms;
use serde_json::Value;

use crate::library::{Playlist, SearchResult};
use crate::spotify::UiTrack;
use crate::tidal::{client, load, short, token};
use crate::Ctx;

const V2: &str = "https://openapi.tidal.com/v2";
const MAX_SONGS: usize = 2000;
const MAX_PAGES: usize = 40;

fn country(ctx: &Ctx) -> String {
    let c = load(ctx).country;
    if c.is_empty() {
        "US".into()
    } else {
        c
    }
}

/// At most 2 calls to Tidal at a time: more in parallel gets "429 Too Many Requests".
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// GET a path (or a `links.next` value) of the official API. On "slow down"
/// (429) it waits as long as Tidal asks (or 1, 2, 4 s) and tries again.
async fn get(ctx: &Ctx, path: &str, query: &[(&str, String)]) -> Result<Value, String> {
    let s = token(ctx).await?;
    let url = if path.starts_with("http") { path.to_string() } else { format!("{V2}{path}") };
    let mut q: Vec<(&str, String)> = query.to_vec();
    if !url.contains("countryCode=") {
        q.push(("countryCode", country(ctx)));
    }
    let mut attempt = 0;
    let (code, body) = loop {
        let slot = SLOTS.acquire().await.map_err(|e| e.to_string())?;
        let r = client()
            .get(&url)
            .bearer_auth(&s.access_token)
            .header("Accept", "application/vnd.api+json")
            .query(&q)
            .send()
            .await
            .map_err(|e| format!("Tidal couldn't be reached: {}", crate::why(&e)))?;
        let code = r.status().as_u16();
        let wait = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        let body = r.text().await.unwrap_or_default();
        if code == 429 && attempt < 3 {
            let secs = wait.unwrap_or(1 << attempt).clamp(1, 10);
            // keep the slot while waiting, so the others slow down too
            tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
            drop(slot);
            attempt += 1;
            continue;
        }
        drop(slot);
        break (code, body);
    };
    if !(200..300).contains(&code) {
        eprintln!("[tidal] GET {url} -> {code}: {}", short(&body));
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("errors")?.get(0)?.get("detail")?.as_str().map(String::from))
            .unwrap_or_default();
        return Err(match code {
            401 | 403 => "Tidal didn't allow this. Log out of Tidal in Settings and connect again".into(),
            404 => "Tidal couldn't find this".into(),
            429 => "Tidal asks to slow down. Try again in a minute".into(),
            _ => format!("Tidal had a problem ({code}){}", if detail.is_empty() { String::new() } else { format!(": {detail}") }),
        });
    }
    serde_json::from_str(&body).map_err(|e| format!("Tidal's answer could not be read: {e}"))
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for p in path {
        cur = cur.get(p)?;
    }
    cur.as_str()
}

/// IDs in `data` of the given type, in order.
fn ids_of(v: &Value, kind: &str) -> Vec<String> {
    v.get("data")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter(|d| str_at(d, &["type"]) == Some(kind)).filter_map(|d| str_at(d, &["id"]).map(String::from)).collect())
        .unwrap_or_default()
}

/// `included` as (type, id) -> resource.
fn included(v: &Value) -> HashMap<(String, String), Value> {
    v.get("included")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|r| Some(((str_at(r, &["type"])?.to_string(), str_at(r, &["id"])?.to_string()), r.clone())))
                .collect()
        })
        .unwrap_or_default()
}

fn next_link(v: &Value) -> Option<String> {
    str_at(v, &["links", "next"]).filter(|n| !n.is_empty()).map(String::from)
}

/// The biggest picture up to ~640 px from `imageLinks` (older answers) or
/// `files` (artwork resources).
fn picture(attr: &Value) -> Option<String> {
    let list = attr.get("imageLinks").or_else(|| attr.get("files")).and_then(Value::as_array)?;
    let width = |l: &Value| l.get("meta").and_then(|m| m.get("width")).and_then(Value::as_u64).unwrap_or(0);
    let mut best: Option<&Value> = None;
    for l in list {
        let w = width(l);
        if w <= 750 && best.map_or(true, |b| w > width(b)) {
            best = Some(l);
        }
    }
    best.or_else(|| list.first()).and_then(|l| str_at(l, &["href"])).map(String::from)
}

fn rel_ids(res: &Value, rel: &str) -> Vec<String> {
    res.get("relationships")
        .and_then(|r| r.get(rel))
        .and_then(|r| r.get("data"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|d| str_at(d, &["id"]).map(String::from)).collect())
        .unwrap_or_default()
}

/// Full song details (artists, album, cover) for up to 20 IDs at a time, in the given order.
async fn tracks_by_id(ctx: &Ctx, ids: &[String]) -> Result<Vec<UiTrack>, String> {
    let ai_names = crate::filters::ai_artist_names();
    let mut out = Vec::new();
    for chunk in ids.chunks(20) {
        let mut q: Vec<(&str, String)> = chunk.iter().map(|id| ("filter[id]", id.clone())).collect();
        q.push(("include", "artists,albums".into()));
        let v = get(ctx, "/tracks", &q).await?;
        let inc = included(&v);
        let mut by_id: HashMap<String, UiTrack> = HashMap::new();
        for t in v.get("data").and_then(Value::as_array).cloned().unwrap_or_default() {
            let Some(id) = str_at(&t, &["id"]).map(String::from) else { continue };
            let attr = t.get("attributes").cloned().unwrap_or_default();
            let title = str_at(&attr, &["title"]).unwrap_or_default().to_string();
            let name = match str_at(&attr, &["version"]).map(str::trim) {
                Some(ver) if !ver.is_empty() && !title.contains(ver) => format!("{title} ({ver})"),
                _ => title,
            };
            let artists = rel_ids(&t, "artists")
                .into_iter()
                .map(|aid| {
                    let n = inc.get(&("artists".into(), aid.clone())).and_then(|a| str_at(a, &["attributes", "name"])).unwrap_or_default().to_string();
                    Artist { id: ai_names.get(&n.trim().to_lowercase()).cloned().unwrap_or_else(|| format!("tidal-{aid}")), name: n }
                })
                .collect();
            let album = rel_ids(&t, "albums").into_iter().next().and_then(|aid| inc.get(&("albums".into(), aid)).cloned());
            let album_attr = album.as_ref().and_then(|a| a.get("attributes")).cloned().unwrap_or_default();
            by_id.insert(
                id.clone(),
                UiTrack {
                    id: format!("tidal-{id}"),
                    uri: tidal_uri(&id),
                    name,
                    artists,
                    album: str_at(&album_attr, &["title"]).unwrap_or_default().to_string(),
                    duration_ms: str_at(&attr, &["duration"]).map(iso_duration_ms).unwrap_or(0),
                    cover_url: picture(&album_attr),
                    isrc: str_at(&attr, &["isrc"]).map(String::from),
                },
            );
        }
        // covers: albums -> coverArt -> artwork files (best effort)
        let album_ids: Vec<String> = v
            .get("data")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|t| rel_ids(t, "albums").into_iter().next()).collect())
            .unwrap_or_default();
        let covers = album_covers(ctx, &album_ids).await;
        let track_album: HashMap<String, String> = v
            .get("data")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|t| Some((str_at(t, &["id"])?.to_string(), rel_ids(t, "albums").into_iter().next()?))).collect())
            .unwrap_or_default();
        for (tid, t) in by_id.iter_mut() {
            if t.cover_url.is_none() {
                t.cover_url = track_album.get(tid).and_then(|a| covers.get(a)).cloned();
            }
        }
        out.extend(chunk.iter().filter_map(|id| by_id.remove(id)));
    }
    Ok(out)
}

/// Album ID -> cover picture URL.
async fn album_covers(ctx: &Ctx, album_ids: &[String]) -> HashMap<String, String> {
    let mut ids: Vec<String> = album_ids.to_vec();
    ids.sort();
    ids.dedup();
    let mut out = HashMap::new();
    for chunk in ids.chunks(20) {
        let mut q: Vec<(&str, String)> = chunk.iter().map(|id| ("filter[id]", id.clone())).collect();
        q.push(("include", "coverArt".into()));
        let Ok(v) = get(ctx, "/albums", &q).await else { continue };
        let inc = included(&v);
        for a in v.get("data").and_then(Value::as_array).cloned().unwrap_or_default() {
            let Some(aid) = str_at(&a, &["id"]) else { continue };
            let pic = rel_ids(&a, "coverArt")
                .into_iter()
                .find_map(|art| inc.get(&("artworks".into(), art)).and_then(|r| r.get("attributes")).and_then(picture))
                .or_else(|| a.get("attributes").and_then(picture));
            if let Some(p) = pic {
                out.insert(aid.to_string(), p);
            }
        }
    }
    out
}

fn playlist_from(res: &Value) -> Option<Playlist> {
    let id = str_at(res, &["id"])?.to_string();
    let attr = res.get("attributes").cloned().unwrap_or_default();
    Some(Playlist {
        id,
        name: str_at(&attr, &["name"]).or_else(|| str_at(&attr, &["title"])).unwrap_or("Playlist").to_string(),
        owner: "Tidal".into(),
        total: attr.get("numberOfItems").and_then(Value::as_u64).unwrap_or(0) as u32,
        cover_url: picture(&attr),
    })
}

/// "My favorite songs" first, then the playlists in your collection.
pub async fn playlists(ctx: &Ctx) -> Result<Vec<Playlist>, String> {
    let mut out = vec![Playlist { id: "liked".into(), name: "My favorite songs".into(), owner: "You".into(), total: 0, cover_url: None }];
    let mut path = "/userCollectionPlaylists/me/relationships/items".to_string();
    let mut query = vec![("include", "items".to_string())];
    for _ in 0..MAX_PAGES {
        let v = get(ctx, &path, &query).await?;
        let inc = included(&v);
        for id in ids_of(&v, "playlists") {
            if let Some(p) = inc.get(&("playlists".into(), id)).and_then(playlist_from) {
                out.push(p);
            }
        }
        match next_link(&v) {
            Some(n) => {
                path = n;
                query.clear();
            }
            None => break,
        }
    }
    Ok(out)
}

/// The songs of a playlist ("liked" = favorites), page by page.
pub async fn playlist_tracks_paged(ctx: &Ctx, id: &str, mut on_page: impl FnMut(Vec<UiTrack>)) -> Result<(), String> {
    let mut path = if id == "liked" {
        "/userCollectionTracks/me/relationships/items".to_string()
    } else {
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("unknown playlist".into());
        }
        format!("/playlists/{id}/relationships/items")
    };
    let mut count = 0;
    for _ in 0..MAX_PAGES {
        let v = get(ctx, &path, &[]).await?;
        let ids = ids_of(&v, "tracks");
        let songs = tracks_by_id(ctx, &ids).await?;
        count += songs.len();
        on_page(songs);
        match next_link(&v) {
            Some(n) if count < MAX_SONGS => path = n,
            _ => break,
        }
    }
    Ok(())
}

/// Tidal moved the search words into a filter (autumn 2026):
/// `/searchResults?filter[query]=...&include=tracks,playlists`; the hits are in
/// `data[0].relationships`.
pub async fn search(ctx: &Ctx, q: &str) -> Result<SearchResult, String> {
    let v = get(ctx, "/searchResults", &[("filter[query]", q.trim().to_string()), ("include", "tracks,playlists".into())]).await?;
    let first = v.get("data").and_then(|d| d.as_array().and_then(|a| a.first().cloned()).or_else(|| Some(d.clone()))).unwrap_or_default();
    let ids: Vec<String> = rel_ids(&first, "tracks").into_iter().take(25).collect();
    let tracks = tracks_by_id(ctx, &ids).await?;
    let inc = included(&v);
    let playlists = rel_ids(&first, "playlists").into_iter().take(10).filter_map(|id| inc.get(&("playlists".into(), id)).and_then(playlist_from)).collect();
    Ok(SearchResult { tracks, playlists })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_api_pieces_read() {
        let v: Value = serde_json::from_str(
            r#"{"data":[{"id":"1","type":"tracks"},{"id":"9","type":"videos"}],
                "included":[{"id":"p1","type":"playlists","attributes":{"name":"Mix","numberOfItems":3,
                  "imageLinks":[{"href":"big","meta":{"width":1080}},{"href":"mid","meta":{"width":640}},{"href":"small","meta":{"width":160}}]}}],
                "links":{"next":"/x?page[cursor]=abc"}}"#,
        )
        .unwrap();
        assert_eq!(ids_of(&v, "tracks"), vec!["1".to_string()]);
        assert_eq!(next_link(&v).as_deref(), Some("/x?page[cursor]=abc"));
        let inc = included(&v);
        let p = playlist_from(&inc[&("playlists".to_string(), "p1".to_string())]).unwrap();
        assert_eq!((p.name.as_str(), p.total, p.cover_url.as_deref()), ("Mix", 3, Some("mid")));
    }
}
