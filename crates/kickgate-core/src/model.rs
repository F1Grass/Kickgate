use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Artist {
    /// Spotify artist ID, e.g. "4Z8W4fKeB5YxbusRsdQVPb".
    pub id: String,
    pub name: String,
}

/// Musical key in Camelot notation (1..=12, A = minor, B = major).
/// DJs use it because neighbouring numbers mix well together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CamelotKey {
    pub number: u8,
    pub major: bool,
}

/// Spotify no longer gives new apps tempo/key/energy data, so Kickgate has to
/// compute or source these itself (see docs/ROADMAP.md). That is why it is optional.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioFeatures {
    pub bpm: f32,
    /// Unknown for some songs (only the tempo is known).
    #[serde(default)]
    pub key: Option<CamelotKey>,
    /// 0.0 (calm) ..= 1.0 (very energetic)
    pub energy: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub name: String,
    pub artists: Vec<Artist>,
    pub duration_ms: u32,
    pub features: Option<AudioFeatures>,
}
