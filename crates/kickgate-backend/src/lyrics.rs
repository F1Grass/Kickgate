//! Lyrics from LRCLIB (lrclib.net): a free, open lyrics database that needs no
//! account or key. Synced lyrics when there are some, plain text otherwise.

use kickgate_core::lyrics::{parse_lrc, Line};
use serde::Deserialize;

/// What LRCLIB knows about a song's lyrics.
#[derive(Debug, Clone, Default)]
pub struct Lyrics {
    /// lines with times (empty when only plain lyrics exist)
    pub synced: Vec<Line>,
    pub plain: String,
    pub instrumental: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
}

impl From<Found> for Lyrics {
    fn from(f: Found) -> Lyrics {
        Lyrics {
            synced: f.synced_lyrics.as_deref().map(parse_lrc).unwrap_or_default(),
            plain: f.plain_lyrics.unwrap_or_default(),
            instrumental: f.instrumental,
        }
    }
}

const API: &str = "https://lrclib.net/api";
const AGENT: &str = concat!("Kickgate/", env!("CARGO_PKG_VERSION"), " (https://github.com/F1Grass/Kickgate)");

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(AGENT)
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())
}

/// Looks up a song's lyrics. `Ok(None)` = LRCLIB doesn't have them.
pub async fn fetch(artist: &str, title: &str, album: &str, duration_ms: u32) -> Result<Option<Lyrics>, String> {
    let c = client()?;
    let secs = (duration_ms / 1000).to_string();
    // the exact match first (LRCLIB allows a couple of seconds' difference)
    let mut q = vec![("artist_name", artist), ("track_name", title), ("duration", secs.as_str())];
    if !album.is_empty() {
        q.push(("album_name", album));
    }
    let r = c.get(format!("{API}/get")).query(&q).send().await.map_err(|e| e.to_string())?;
    if r.status().is_success() {
        let f: Found = r.json().await.map_err(|e| e.to_string())?;
        return Ok(Some(f.into()));
    }
    if r.status() != reqwest::StatusCode::NOT_FOUND {
        return Err(format!("LRCLIB answered {}", r.status()));
    }
    // then a search: the closest length wins, synced lyrics preferred
    let r = c
        .get(format!("{API}/search"))
        .query(&[("artist_name", artist), ("track_name", title)])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("LRCLIB answered {}", r.status()));
    }
    let found: Vec<Found> = r.json().await.map_err(|e| e.to_string())?;
    Ok(best(found, duration_ms).map(Lyrics::from))
}

/// The result closest in length (within 10 s), synced lyrics before plain ones.
fn best(found: Vec<Found>, duration_ms: u32) -> Option<Found> {
    let want = duration_ms as f64 / 1000.0;
    found
        .into_iter()
        .filter(|f| f.duration.map_or(true, |d| (d - want).abs() <= 10.0))
        .filter(|f| f.instrumental || f.plain_lyrics.is_some() || f.synced_lyrics.is_some())
        .min_by(|a, b| {
            let key = |f: &Found| (f.synced_lyrics.is_none(), f.duration.map_or(99.0, |d| (d - want).abs()));
            key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(d: f64, synced: bool) -> Found {
        Found {
            instrumental: false,
            plain_lyrics: Some("x".into()),
            synced_lyrics: synced.then(|| "[00:01.00]x".into()),
            duration: Some(d),
        }
    }

    #[test]
    fn picks_synced_lyrics_of_the_right_length() {
        let list = vec![found(200.0, false), found(203.0, true), found(260.0, true)];
        let b = best(list, 201_000).unwrap();
        assert_eq!(b.duration, Some(203.0));
        assert!(best(vec![found(300.0, true)], 200_000).is_none());
    }
}
