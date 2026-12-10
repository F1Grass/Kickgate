//! Tidal pieces that need no network: reading Tidal's song/playlist data and
//! the "manifest" that says where a song's audio file is.
//!
//! Rule (same as for Spotify): Kickgate only plays what Tidal sends WITHOUT
//! protection. A manifest that says the audio is encrypted is refused, never
//! decrypted. Audio is only played, never saved.

use base64::Engine;
use serde::Deserialize;

/// Audio quality asked from Tidal. `Lossless` = FLAC 16-bit/44.1 kHz (CD quality).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    High,
    Lossless,
    HiRes,
}

impl Quality {
    /// The name Tidal's API uses.
    pub fn api_name(self) -> &'static str {
        match self {
            Quality::High => "HIGH",
            Quality::Lossless => "LOSSLESS",
            Quality::HiRes => "HI_RES_LOSSLESS",
        }
    }
}

/// Where to fetch a song's audio from.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    /// One or more URLs; for a whole file there is exactly one.
    pub urls: Vec<String>,
    /// "flac", "mp4a.40.2" (AAC) ...
    pub codec: String,
    pub mime: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("Tidal sent this song encrypted ({0}); Kickgate does not decrypt songs")]
    Encrypted(String),
    #[error("Tidal sent this song in a format Kickgate can't play yet ({0})")]
    Unsupported(String),
    #[error("Tidal's answer could not be read: {0}")]
    Bad(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bts {
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    codecs: String,
    #[serde(default)]
    encryption_type: Option<String>,
    #[serde(default)]
    key_id: Option<String>,
    #[serde(default)]
    urls: Vec<String>,
}

/// Reads the manifest of Tidal's playback answer (`manifestMimeType` + base64 `manifest`).
pub fn parse_manifest(mime_type: &str, manifest_b64: &str) -> Result<Stream, ManifestError> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(manifest_b64.trim())
        .map_err(|e| ManifestError::Bad(e.to_string()))?;
    match mime_type {
        "application/vnd.tidal.bts" => {
            let m: Bts = serde_json::from_slice(&raw).map_err(|e| ManifestError::Bad(e.to_string()))?;
            let enc = m.encryption_type.unwrap_or_else(|| "NONE".into());
            if !enc.eq_ignore_ascii_case("NONE") || m.key_id.as_deref().is_some_and(|k| !k.is_empty()) {
                return Err(ManifestError::Encrypted(enc));
            }
            if m.urls.is_empty() {
                return Err(ManifestError::Bad("no audio address".into()));
            }
            Ok(Stream { urls: m.urls, codec: m.codecs, mime: m.mime_type })
        }
        // segmented (Hi-Res) streams: not yet
        other => Err(ManifestError::Unsupported(other.to_string())),
    }
}

// ---------- songs and playlists as Tidal describes them ----------

#[derive(Deserialize, Clone, Debug)]
pub struct TdArtist {
    pub id: u64,
    #[serde(default)]
    pub name: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct TdAlbum {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub cover: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TdTrack {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    /// e.g. "Remastered"; shown after the title
    #[serde(default)]
    pub version: Option<String>,
    /// seconds
    #[serde(default)]
    pub duration: u32,
    #[serde(default)]
    pub artists: Vec<TdArtist>,
    #[serde(default)]
    pub album: Option<TdAlbum>,
    #[serde(default)]
    pub isrc: Option<String>,
    #[serde(default = "yes")]
    pub stream_ready: bool,
    #[serde(default = "yes")]
    pub allow_streaming: bool,
}

fn yes() -> bool {
    true
}

impl TdTrack {
    /// "Title (Version)" when Tidal gives a version.
    pub fn full_title(&self) -> String {
        match self.version.as_deref().map(str::trim) {
            Some(v) if !v.is_empty() && !self.title.contains(v) => format!("{} ({v})", self.title),
            _ => self.title.clone(),
        }
    }

    pub fn playable(&self) -> bool {
        self.stream_ready && self.allow_streaming
    }

    pub fn cover_url(&self) -> Option<String> {
        self.album.as_ref().and_then(|a| a.cover.as_deref()).and_then(|c| image_url(c, 640, 640))
    }
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct TdCreator {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TdPlaylist {
    pub uuid: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub number_of_tracks: u32,
    #[serde(default)]
    pub creator: Option<TdCreator>,
    #[serde(default)]
    pub square_image: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
}

impl TdPlaylist {
    pub fn cover_url(&self) -> Option<String> {
        match (&self.square_image, &self.image) {
            (Some(s), _) if !s.is_empty() => image_url(s, 480, 480),
            (_, Some(i)) if !i.is_empty() => image_url(i, 480, 320),
            _ => None,
        }
    }
}

/// Tidal picture IDs look like "a1b2-..."; the file lives at `.../a1b2/.../640x640.jpg`.
pub fn image_url(id: &str, w: u32, h: u32) -> Option<String> {
    let id = id.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    Some(format!("https://resources.tidal.com/images/{}/{w}x{h}.jpg", id.replace('-', "/")))
}

/// Tidal's official API gives durations like "PT3M21S" (ISO 8601). Milliseconds.
pub fn iso_duration_ms(s: &str) -> u32 {
    let Some(rest) = s.trim().strip_prefix("PT").or_else(|| s.trim().strip_prefix("pt")) else { return 0 };
    let mut total = 0f64;
    let mut num = String::new();
    for c in rest.chars() {
        match c {
            '0'..='9' | '.' => num.push(c),
            'H' | 'h' => total += num.parse::<f64>().unwrap_or(0.0) * 3600.0,
            'M' | 'm' => total += num.parse::<f64>().unwrap_or(0.0) * 60.0,
            'S' | 's' => total += num.parse::<f64>().unwrap_or(0.0),
            _ => return 0,
        }
        if c.is_ascii_alphabetic() {
            num.clear();
        }
    }
    (total * 1000.0).round() as u32
}

/// What Tidal answers while you haven't typed the login code yet.
pub fn login_pending(error: &str) -> bool {
    matches!(error, "authorization_pending" | "slow_down")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(s: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(s)
    }

    #[test]
    fn plain_flac_manifest_plays() {
        let m = b64(r#"{"mimeType":"audio/flac","codecs":"flac","encryptionType":"NONE","urls":["https://example.com/a.flac"]}"#);
        let s = parse_manifest("application/vnd.tidal.bts", &m).unwrap();
        assert_eq!(s.codec, "flac");
        assert_eq!(s.urls, vec!["https://example.com/a.flac".to_string()]);
    }

    #[test]
    fn encrypted_manifest_is_refused() {
        let m = b64(r#"{"mimeType":"audio/flac","codecs":"flac","encryptionType":"OLD_AES","keyId":"xyz","urls":["https://example.com/a.flac"]}"#);
        assert!(matches!(parse_manifest("application/vnd.tidal.bts", &m), Err(ManifestError::Encrypted(_))));
        // a key without saying "encrypted" is refused too
        let m = b64(r#"{"codecs":"flac","encryptionType":"NONE","keyId":"xyz","urls":["u"]}"#);
        assert!(matches!(parse_manifest("application/vnd.tidal.bts", &m), Err(ManifestError::Encrypted(_))));
    }

    #[test]
    fn dash_is_not_yet_supported() {
        assert!(matches!(parse_manifest("application/dash+xml", &b64("<MPD/>")), Err(ManifestError::Unsupported(_))));
        assert!(matches!(parse_manifest("application/vnd.tidal.bts", "%%%"), Err(ManifestError::Bad(_))));
    }

    #[test]
    fn track_reads() {
        let t: TdTrack = serde_json::from_str(
            r#"{"id":77,"title":"Song","version":"Live","duration":201,"isrc":"X1","artists":[{"id":5,"name":"Band"}],"album":{"title":"LP","cover":"ab-cd"}}"#,
        )
        .unwrap();
        assert_eq!(t.full_title(), "Song (Live)");
        assert!(t.playable());
        assert_eq!(t.cover_url().unwrap(), "https://resources.tidal.com/images/ab/cd/640x640.jpg");
    }

    #[test]
    fn iso_durations() {
        assert_eq!(iso_duration_ms("PT3M21S"), 201_000);
        assert_eq!(iso_duration_ms("PT1H0M2.5S"), 3_602_500);
        assert_eq!(iso_duration_ms("PT45S"), 45_000);
        assert_eq!(iso_duration_ms("3:21"), 0);
    }

    #[test]
    fn odd_picture_ids_are_ignored() {
        assert_eq!(image_url("../x", 1, 1), None);
        assert_eq!(image_url("", 1, 1), None);
    }
}
