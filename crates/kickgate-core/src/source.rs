//! Where the music comes from: Spotify or Tidal (one at a time, chosen in Settings).
//!
//! Songs carry their source in their URI: `spotify:track:<id>` or
//! `tidal:track:<id>`, so the player always knows which backend plays a song.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MusicSource {
    #[default]
    Spotify,
    Tidal,
}

impl MusicSource {
    pub fn as_str(self) -> &'static str {
        match self {
            MusicSource::Spotify => "spotify",
            MusicSource::Tidal => "tidal",
        }
    }

    /// Unknown text means Spotify (the default).
    pub fn parse(s: &str) -> MusicSource {
        match s.trim().to_ascii_lowercase().as_str() {
            "tidal" => MusicSource::Tidal,
            _ => MusicSource::Spotify,
        }
    }

    /// Which source plays this song URI.
    pub fn of_uri(uri: &str) -> MusicSource {
        if uri.starts_with("tidal:") {
            MusicSource::Tidal
        } else {
            MusicSource::Spotify
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MusicSource::Spotify => "Spotify",
            MusicSource::Tidal => "Tidal",
        }
    }
}

/// `tidal:track:123` for Tidal's track 123.
pub fn tidal_uri(track_id: &str) -> String {
    format!("tidal:track:{track_id}")
}

/// The Tidal track ID inside a `tidal:track:<id>` URI.
pub fn tidal_track_id(uri: &str) -> Option<&str> {
    uri.strip_prefix("tidal:track:").filter(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_tell_the_source() {
        assert_eq!(MusicSource::of_uri("tidal:track:42"), MusicSource::Tidal);
        assert_eq!(MusicSource::of_uri("spotify:track:abc"), MusicSource::Spotify);
        assert_eq!(tidal_track_id(&tidal_uri("42")), Some("42"));
        assert_eq!(tidal_track_id("spotify:track:42"), None);
        assert_eq!(tidal_track_id("tidal:track:"), None);
    }

    #[test]
    fn parse_defaults_to_spotify() {
        assert_eq!(MusicSource::parse("Tidal"), MusicSource::Tidal);
        assert_eq!(MusicSource::parse(""), MusicSource::Spotify);
        assert_eq!(MusicSource::parse("nonsense"), MusicSource::Spotify);
    }
}
