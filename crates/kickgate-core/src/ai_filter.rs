//! Blocks AI-generated songs in two ways:
//! 1. A community blocklist (`blocklist/ai-artists.toml`) that anyone can extend by pull request.
//! 2. Automatic heuristics on metadata, which flag *suspicious* artists for review.
//!
//! Blocklisted artists are always hidden. Suspicious ones are hidden only if the
//! user turns on "strict mode", so a false positive never silently hides a real artist.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use crate::model::Track;

#[derive(Debug, Deserialize)]
struct BlocklistFile {
    #[serde(default)]
    artist: Vec<BlocklistEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BlocklistEntry {
    pub id: String,
    pub name: String,
    /// Link to the evidence (article, label statement, etc.).
    pub evidence: String,
}

#[derive(Debug, Default)]
pub struct Blocklist {
    entries: HashMap<String, BlocklistEntry>,
}

impl Blocklist {
    pub fn from_toml(text: &str) -> Result<Self, toml::de::Error> {
        let file: BlocklistFile = toml::from_str(text)?;
        let entries = file.artist.into_iter().map(|e| (e.id.clone(), e)).collect();
        Ok(Self { entries })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, artist_id: &str) -> Option<&BlocklistEntry> {
        self.entries.get(artist_id)
    }

    /// Spotify artist IDs of every blocklisted artist.
    pub fn ids(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }
}

/// Facts about an artist that we can gather from public metadata.
#[derive(Debug, Clone, Default)]
pub struct ArtistStats {
    /// Releases (singles/albums) published in the last 30 days.
    pub releases_last_30_days: u32,
    /// Total number of tracks in the catalogue.
    pub total_tracks: u32,
    /// Whether the artist has any presence outside Spotify (MusicBrainz, socials, concerts...).
    pub has_external_presence: bool,
}

/// Returns a suspicion score from 0.0 to 1.0 plus the human-readable reasons.
/// The thresholds are a first guess; the community should tune them with real data.
pub fn suspicion(stats: &ArtistStats) -> (f32, Vec<&'static str>) {
    let mut score = 0.0;
    let mut reasons = Vec::new();
    if stats.releases_last_30_days >= 8 {
        score += 0.4;
        reasons.push("very high release rate");
    }
    if stats.total_tracks >= 300 {
        score += 0.2;
        reasons.push("unusually large catalogue");
    }
    if !stats.has_external_presence {
        score += 0.4;
        reasons.push("no presence outside Spotify");
    }
    (score, reasons)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Allowed,
    Blocked { artist: String, evidence: String },
    Suspicious { artist: String, score: f32, reasons: Vec<&'static str> },
}

pub struct AiFilter {
    pub blocklist: Blocklist,
    pub stats: HashMap<String, ArtistStats>,
    /// Hide suspicious artists too, not only blocklisted ones.
    pub strict: bool,
    /// Artists the user marked as "this is a real artist, never hide".
    pub user_allowlist: HashSet<String>,
}

pub const SUSPICION_THRESHOLD: f32 = 0.7;

impl AiFilter {
    pub fn new(blocklist: Blocklist) -> Self {
        Self { blocklist, stats: HashMap::new(), strict: false, user_allowlist: HashSet::new() }
    }

    pub fn check(&self, track: &Track) -> Verdict {
        for artist in &track.artists {
            if self.user_allowlist.contains(&artist.id) {
                continue;
            }
            if let Some(entry) = self.blocklist.get(&artist.id) {
                return Verdict::Blocked { artist: entry.name.clone(), evidence: entry.evidence.clone() };
            }
            if let Some(stats) = self.stats.get(&artist.id) {
                let (score, reasons) = suspicion(stats);
                if score >= SUSPICION_THRESHOLD {
                    return Verdict::Suspicious { artist: artist.name.clone(), score, reasons };
                }
            }
        }
        Verdict::Allowed
    }

    /// Should this track be hidden from the user?
    pub fn hides(&self, track: &Track) -> bool {
        match self.check(track) {
            Verdict::Allowed => false,
            Verdict::Blocked { .. } => true,
            Verdict::Suspicious { .. } => self.strict,
        }
    }

    /// Keeps only the tracks that are allowed.
    pub fn retain_allowed(&self, tracks: &mut Vec<Track>) {
        tracks.retain(|t| !self.hides(t));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Artist;

    fn track(artist_id: &str) -> Track {
        Track {
            id: format!("t-{artist_id}"),
            name: "Song".into(),
            artists: vec![Artist { id: artist_id.into(), name: artist_id.into() }],
            duration_ms: 180_000,
            features: None,
        }
    }

    const LIST: &str = r#"
        [[artist]]
        id = "fake1"
        name = "Fake Band"
        evidence = "https://example.com/proof"
    "#;

    #[test]
    fn blocklisted_artist_is_hidden() {
        let filter = AiFilter::new(Blocklist::from_toml(LIST).unwrap());
        assert!(filter.hides(&track("fake1")));
        assert!(!filter.hides(&track("real1")));
    }

    #[test]
    fn suspicious_artist_hidden_only_in_strict_mode() {
        let mut filter = AiFilter::new(Blocklist::default());
        filter.stats.insert(
            "sus".into(),
            ArtistStats { releases_last_30_days: 12, total_tracks: 50, has_external_presence: false },
        );
        assert!(matches!(filter.check(&track("sus")), Verdict::Suspicious { .. }));
        assert!(!filter.hides(&track("sus")));
        filter.strict = true;
        assert!(filter.hides(&track("sus")));
    }

    #[test]
    fn user_allowlist_wins() {
        let mut filter = AiFilter::new(Blocklist::from_toml(LIST).unwrap());
        filter.user_allowlist.insert("fake1".into());
        assert!(!filter.hides(&track("fake1")));
    }

    #[test]
    fn shipped_blocklist_parses() {
        let text = include_str!("../../../blocklist/ai-artists.toml");
        Blocklist::from_toml(text).expect("blocklist/ai-artists.toml must be valid TOML");
    }
}
