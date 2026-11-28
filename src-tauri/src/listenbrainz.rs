//! ListenBrainz: open music data (MetaBrainz Foundation), independent of Spotify.
//! Kickgate's radio asks ListenBrainz which songs fit together, based on what
//! millions of listeners play together, and only uses Spotify to play them.
//! API rules: at most 1 request per second and a User-Agent naming the app.

use serde::{Deserialize, Serialize};

const USER_AGENT: &str = concat!(
    "Kickgate/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/F1Grass/Kickgate )"
);

#[derive(Serialize, Debug)]
pub struct LbSong {
    pub title: String,
    pub artist: String,
}

#[derive(Deserialize)]
struct Resp {
    payload: Payload,
}
#[derive(Deserialize)]
struct Payload {
    jspf: Jspf,
}
#[derive(Deserialize)]
struct Jspf {
    playlist: Playlist,
}
#[derive(Deserialize)]
struct Playlist {
    #[serde(default)]
    track: Vec<JspfTrack>,
}
#[derive(Deserialize)]
struct JspfTrack {
    #[serde(default)]
    title: String,
    #[serde(default)]
    creator: String,
}

/// Songs in the style of `artist` (LB Radio: the artist and similar artists).
/// `mode` is "easy" (close to the artist), "medium" or "hard" (more adventurous).
#[tauri::command]
pub async fn lb_radio(artist: String, mode: Option<String>) -> Result<Vec<LbSong>, String> {
    let mode = match mode.as_deref() {
        Some("medium") => "medium",
        Some("hard") => "hard",
        _ => "easy",
    };
    // artist names with parentheses would break the prompt syntax
    let name: String = artist.chars().filter(|c| *c != '(' && *c != ')').collect();
    let prompt = format!("artist:({})", name.trim());
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let res = client
        .get("https://api.listenbrainz.org/1/explore/lb-radio")
        .query(&[("prompt", prompt.as_str()), ("mode", mode)])
        .send()
        .await
        .map_err(|e| format!("ListenBrainz is not reachable: {e}"))?;
    let status = res.status();
    if !status.is_success() {
        let body = res.text().await.unwrap_or_default();
        return Err(format!("ListenBrainz said {status}: {}", body.chars().take(200).collect::<String>()));
    }
    let data: Resp = res.json().await.map_err(|e| format!("Unexpected ListenBrainz answer: {e}"))?;
    Ok(data
        .payload
        .jspf
        .playlist
        .track
        .into_iter()
        .filter(|t| !t.title.is_empty() && !t.creator.is_empty())
        .map(|t| LbSong { title: t.title, artist: t.creator })
        .collect())
}
