//! Worldwide online radio, from Radio Browser (radio-browser.info): a free,
//! community-run list of about 50,000 internet radio stations from every country.
//!
//! Rust searches the list; the page plays the chosen station's stream with a
//! normal audio element (radio streams are not Spotify content, so this does
//! not touch the Spotify player, and Kickgate never mixes the two).
//! Radio Browser asks apps to: pick one of its servers, send a User-Agent
//! naming the app, and report a "click" when a station is played (that keeps
//! its popularity lists useful).

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::genres::client;

/// Used when the server list itself can't be fetched.
const FALLBACK_SERVERS: [&str; 4] = ["de1.api.radio-browser.info", "de2.api.radio-browser.info", "fi1.api.radio-browser.info", "nl1.api.radio-browser.info"];

fn chosen() -> &'static Mutex<Option<String>> {
    static S: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

/// Radio Browser servers, the one that worked last time first.
async fn servers(c: &reqwest::Client) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    if let Some(s) = chosen().lock().unwrap().clone() {
        list.push(s);
    }
    #[derive(Deserialize)]
    struct Server {
        name: String,
    }
    if list.is_empty() {
        if let Ok(r) = c.get("https://all.api.radio-browser.info/json/servers").send().await {
            if let Ok(found) = r.json::<Vec<Server>>().await {
                let mut names: Vec<String> = found.into_iter().map(|s| s.name).filter(|n| n.ends_with(".api.radio-browser.info")).collect();
                names.sort();
                names.dedup();
                // spread apps over the servers
                let n = names.len().max(1);
                let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as usize).unwrap_or(0) % n;
                if !names.is_empty() {
                    names.rotate_left(start);
                }
                list.extend(names);
            }
        }
    }
    for s in FALLBACK_SERVERS {
        if !list.iter().any(|x| x == s) {
            list.push(s.to_string());
        }
    }
    list
}

/// GET a Radio Browser path, trying servers until one answers.
async fn get<T: for<'de> Deserialize<'de>>(path: &str, query: &[(&str, String)]) -> Result<T, String> {
    let c = client()?;
    let mut last = String::from("no server answered");
    for server in servers(&c).await.into_iter().take(4) {
        let res = c.get(format!("https://{server}{path}")).query(query).timeout(Duration::from_secs(10)).send().await;
        match res {
            Ok(r) if r.status().is_success() => match r.json::<T>().await {
                Ok(v) => {
                    *chosen().lock().unwrap() = Some(server);
                    return Ok(v);
                }
                Err(e) => last = e.to_string(),
            },
            Ok(r) => last = format!("{server} said {}", r.status()),
            Err(e) => last = e.to_string(),
        }
        *chosen().lock().unwrap() = None;
    }
    Err(format!("Radio Browser is not reachable ({last})"))
}

#[derive(Deserialize)]
struct RbStation {
    #[serde(default)]
    stationuuid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    url_resolved: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    homepage: String,
    #[serde(default)]
    favicon: String,
    #[serde(default)]
    tags: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    countrycode: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    codec: String,
    #[serde(default)]
    bitrate: u32,
    #[serde(default)]
    hls: u8,
    #[serde(default)]
    lastcheckok: u8,
    #[serde(default)]
    clickcount: u32,
}

/// A station as the page shows it.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Station {
    pub id: String,
    pub name: String,
    /// the stream to play (always https: the app's page may not load plain http)
    pub stream: String,
    pub homepage: String,
    pub favicon: Option<String>,
    pub tags: Vec<String>,
    pub country: String,
    pub country_code: String,
    pub language: String,
    pub codec: String,
    pub bitrate: u32,
    pub clicks: u32,
}

fn to_station(s: RbStation) -> Option<Station> {
    let stream = if s.url_resolved.is_empty() { s.url } else { s.url_resolved };
    // HLS (.m3u8) needs extra code in the page, plain http is blocked there,
    // and stations that failed Radio Browser's last check are probably off air
    if s.hls == 1 || s.lastcheckok == 0 || !stream.starts_with("https://") || s.stationuuid.is_empty() || stream.contains(".m3u8") {
        return None;
    }
    Some(Station {
        id: s.stationuuid,
        name: s.name.trim().to_string(),
        stream,
        homepage: s.homepage,
        favicon: s.favicon.starts_with("https://").then_some(s.favicon),
        tags: s.tags.split(',').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty() && t.len() < 30).take(4).collect(),
        country: s.country,
        country_code: s.countrycode,
        language: s.language,
        codec: s.codec,
        bitrate: s.bitrate,
        clicks: s.clickcount,
    })
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StationQuery {
    /// part of the station's name
    #[serde(default)]
    pub name: String,
    /// two-letter country code, e.g. "BG"
    #[serde(default)]
    pub country: String,
    /// a style tag, e.g. "jazz"
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub offset: u32,
}

/// Stations matching the search, most popular first.
pub async fn radio_stations(query: StationQuery) -> Result<Vec<Station>, String> {
    let clean = |s: &str, max: usize| s.trim().chars().take(max).collect::<String>();
    let mut q: Vec<(&str, String)> = vec![
        ("order", "clickcount".into()),
        ("reverse", "true".into()),
        ("hidebroken", "true".into()),
        ("is_https", "true".into()),
        ("limit", "80".into()),
        ("offset", query.offset.min(5000).to_string()),
    ];
    let name = clean(&query.name, 80);
    let tag = clean(&query.tag, 40).to_lowercase();
    let country = clean(&query.country, 2).to_uppercase();
    if !name.is_empty() {
        q.push(("name", name));
    }
    if !tag.is_empty() {
        q.push(("tag", tag));
    }
    if country.len() == 2 && country.chars().all(|c| c.is_ascii_alphabetic()) {
        q.push(("countrycode", country));
    }
    let list: Vec<RbStation> = get("/json/stations/search", &q).await?;
    Ok(list.into_iter().filter_map(to_station).take(60).collect())
}

#[derive(Serialize, Clone)]
pub struct Country {
    pub code: String,
    pub name: String,
    pub stations: u32,
}

/// Countries that have stations, A to Z (asked once per run).
pub async fn radio_countries() -> Result<Vec<Country>, String> {
    static CACHE: OnceLock<Mutex<Option<Vec<Country>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Some(list) = cache.lock().unwrap().clone() {
        return Ok(list);
    }
    #[derive(Deserialize)]
    struct RbCountry {
        #[serde(default)]
        name: String,
        #[serde(default)]
        iso_3166_1: String,
        #[serde(default)]
        stationcount: u32,
    }
    let list: Vec<RbCountry> = get("/json/countries", &[]).await?;
    let mut out: Vec<Country> = list
        .into_iter()
        .filter(|c| c.iso_3166_1.len() == 2 && c.stationcount > 0 && !c.name.is_empty())
        .map(|c| Country { code: c.iso_3166_1.to_uppercase(), name: c.name, stations: c.stationcount })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.code == b.code);
    *cache.lock().unwrap() = Some(out.clone());
    Ok(out)
}

/// Tells Radio Browser a station was played (it asks apps to do this).
pub async fn radio_click(id: String) -> Result<(), String> {
    if id.len() > 40 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err("bad station id".into());
    }
    let _: serde_json::Value = get(&format!("/json/url/{id}"), &[]).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(url: &str, hls: u8, ok: u8) -> RbStation {
        serde_json::from_value(serde_json::json!({
            "stationuuid": "9617a958-0601-11e8-ae97-52543be04c81", "name": " Test FM ", "url_resolved": url,
            "favicon": "http://x/icon.png", "tags": "Jazz, smooth jazz,,", "hls": hls, "lastcheckok": ok
        }))
        .unwrap()
    }

    #[test]
    fn only_playable_stations_are_shown() {
        let s = to_station(st("https://stream.example/live", 0, 1)).unwrap();
        assert_eq!(s.name, "Test FM");
        assert_eq!(s.tags, vec!["jazz", "smooth jazz"]);
        assert_eq!(s.favicon, None, "http pictures are not loaded");
        assert!(to_station(st("http://stream.example/live", 0, 1)).is_none());
        assert!(to_station(st("https://stream.example/live.m3u8", 1, 1)).is_none());
        assert!(to_station(st("https://stream.example/live", 0, 0)).is_none());
    }
}
