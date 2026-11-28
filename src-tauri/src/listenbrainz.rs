//! ListenBrainz: open music data (MetaBrainz Foundation), independent of Spotify.
//! Kickgate's radio asks ListenBrainz which songs fit together, based on what
//! millions of listeners play together, and only uses Spotify to play them.
//! API rules: at most 1 request per second and a User-Agent naming the app.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

/// The user's free ListenBrainz token is kept in the app's data folder only.
fn token_file(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("listenbrainz-token"))
}

fn token(app: &AppHandle) -> Option<String> {
    let t = std::fs::read_to_string(token_file(app).ok()?).ok()?;
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// Saves (or with an empty string, removes) the ListenBrainz token.
#[tauri::command]
pub fn lb_set_token(app: AppHandle, token: String) -> Result<(), String> {
    let file = token_file(&app)?;
    let token = token.trim();
    if token.is_empty() {
        let _ = std::fs::remove_file(file);
        return Ok(());
    }
    if token.len() < 20 || !token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("That does not look like a ListenBrainz token. Copy it from listenbrainz.org/settings.".into());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, token).map_err(|e| e.to_string())
}

/// Whether a ListenBrainz token is saved.
#[tauri::command]
pub fn lb_has_token(app: AppHandle) -> bool {
    token(&app).is_some()
}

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

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())
}

/// Genre/style tags for an artist from MusicBrainz (open data, no account needed),
/// most-voted first. Used when ListenBrainz knows too little about the artist itself.
#[tauri::command]
pub async fn mb_artist_tags(artist: String) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Search {
        #[serde(default)]
        artists: Vec<MbArtist>,
    }
    #[derive(Deserialize)]
    struct MbArtist {
        #[serde(default)]
        name: String,
        #[serde(default)]
        tags: Vec<Tag>,
    }
    #[derive(Deserialize)]
    struct Tag {
        name: String,
        #[serde(default)]
        count: i64,
    }
    let name: String = artist.chars().filter(|c| !"\\\"():[]{}^~*?+-!/&|".contains(*c)).collect();
    let res = client()?
        .get("https://musicbrainz.org/ws/2/artist")
        .query(&[("query", format!("artist:\"{}\"", name.trim()).as_str()), ("fmt", "json"), ("limit", "3")])
        .send()
        .await
        .map_err(|e| format!("MusicBrainz is not reachable: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("MusicBrainz said {}", res.status()));
    }
    let data: Search = res.json().await.map_err(|e| e.to_string())?;
    let wanted = name.trim().to_lowercase();
    let artist = data
        .artists
        .into_iter()
        .find(|a| a.name.to_lowercase() == wanted)
        .ok_or("MusicBrainz does not know this artist")?;
    let mut tags = artist.tags;
    tags.sort_by(|a, b| b.count.cmp(&a.count));
    Ok(tags.into_iter().filter(|t| t.count > 0).map(|t| t.name).take(3).collect())
}

/// Songs for an LB Radio prompt. `kind` is "artist" (the artist and similar
/// artists) or "tag" (a genre/style). `mode` is "easy" (close), "medium" or "hard".
#[tauri::command]
pub async fn lb_radio(app: AppHandle, artist: String, mode: Option<String>, kind: Option<String>) -> Result<Vec<LbSong>, String> {
    let token = token(&app).ok_or("NO_TOKEN: add your free ListenBrainz token in Settings → Playback.")?;
    let mode = match mode.as_deref() {
        Some("medium") => "medium",
        Some("hard") => "hard",
        _ => "easy",
    };
    // artist names with parentheses would break the prompt syntax
    let name: String = artist.chars().filter(|c| *c != '(' && *c != ')').collect();
    let prompt = match kind.as_deref() {
        Some("tag") => format!("tag:({})", name.trim()),
        _ => format!("artist:({})", name.trim()),
    };
    let res = client()?
        .get("https://api.listenbrainz.org/1/explore/lb-radio")
        .query(&[("prompt", prompt.as_str()), ("mode", mode)])
        .header("Authorization", format!("Token {token}"))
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
