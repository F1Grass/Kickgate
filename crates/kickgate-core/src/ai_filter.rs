//! Blocks AI-generated songs, and songs you never want to hear again:
//!
//! 1. A community blocklist (`blocklist/ai-artists.toml`) that anyone can extend by
//!    pull request. `[[artist]]` entries are confirmed AI and always hidden;
//!    `[[suspect]]` entries are likely AI but not confirmed, hidden only in strict mode.
//! 2. Automatic analysis of public metadata ([`suspicion`]), which flags
//!    *suspicious* artists. Also hidden only in strict mode, so a false positive
//!    never silently hides a real artist.
//! 3. Your own lists: artists you reported as AI, artists and songs you hid
//!    forever, and artists you marked as real ("allow anyway", which wins over
//!    everything AI-related).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::model::Track;

#[derive(Debug, Deserialize)]
struct BlocklistFile {
    #[serde(default)]
    artist: Vec<BlocklistEntry>,
    #[serde(default)]
    suspect: Vec<BlocklistEntry>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BlocklistEntry {
    pub id: String,
    pub name: String,
    /// Link to the evidence (article, label statement, etc.).
    pub evidence: String,
    /// Short note on what the evidence says.
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Default)]
pub struct Blocklist {
    entries: HashMap<String, BlocklistEntry>,
    suspects: HashMap<String, BlocklistEntry>,
}

impl Blocklist {
    pub fn from_toml(text: &str) -> Result<Self, toml::de::Error> {
        let file: BlocklistFile = toml::from_str(text)?;
        let entries: HashMap<_, _> = file.artist.into_iter().map(|e| (e.id.clone(), e)).collect();
        let suspects = file
            .suspect
            .into_iter()
            .filter(|e| !entries.contains_key(&e.id))
            .map(|e| (e.id.clone(), e))
            .collect();
        Ok(Self { entries, suspects })
    }

    /// Number of confirmed AI artists.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, artist_id: &str) -> Option<&BlocklistEntry> {
        self.entries.get(artist_id)
    }

    pub fn suspect(&self, artist_id: &str) -> Option<&BlocklistEntry> {
        self.suspects.get(artist_id)
    }

    /// Spotify artist IDs of every confirmed AI artist.
    pub fn ids(&self) -> Vec<String> {
        self.entries.keys().cloned().collect()
    }

    /// Confirmed AI artists, sorted by name.
    pub fn confirmed(&self) -> Vec<BlocklistEntry> {
        sorted(self.entries.values())
    }

    /// Likely-AI artists (strict mode), sorted by name.
    pub fn suspects(&self) -> Vec<BlocklistEntry> {
        sorted(self.suspects.values())
    }
}

fn sorted<'a>(it: impl Iterator<Item = &'a BlocklistEntry>) -> Vec<BlocklistEntry> {
    let mut v: Vec<_> = it.cloned().collect();
    v.sort_by_key(|e| e.name.to_lowercase());
    v
}

/// Facts about an artist that we can gather from public metadata.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArtistStats {
    /// Releases (singles/albums) published in the last 30 days.
    pub releases_last_30_days: u32,
    /// Releases published in the last 365 days.
    #[serde(default)]
    pub releases_last_year: u32,
    /// Total number of tracks in the catalogue.
    pub total_tracks: u32,
    /// Days since the artist's very first release (None = unknown).
    #[serde(default)]
    pub first_release_days_ago: Option<u32>,
    /// Whether the artist has any presence outside Spotify (MusicBrainz, socials, concerts...).
    pub has_external_presence: bool,
    /// The artist's name itself says "AI" (e.g. "Burnin' Bridges AI Music").
    #[serde(default)]
    pub name_mentions_ai: bool,
}

/// Does an artist name say it is AI? Looks for "AI" / "A.I." as a separate word.
pub fn name_mentions_ai(name: &str) -> bool {
    let lower = name.to_lowercase().replace("a.i.", " ai ");
    lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w == "ai")
}

/// Returns a suspicion score from 0.0 to 1.0 plus the human-readable reasons.
///
/// AI "artists" are usually brand new, release far more music than a person
/// can make, and exist nowhere but on streaming services. One signal alone is
/// never enough (many real producers release a lot); it takes two or more.
/// The thresholds are a first guess; the community should tune them with real data.
pub fn suspicion(stats: &ArtistStats) -> (f32, Vec<String>) {
    let mut score: f32 = 0.0;
    let mut reasons = Vec::new();
    if stats.name_mentions_ai {
        score += 0.7;
        reasons.push("the artist's name says AI".to_string());
    }
    if stats.releases_last_30_days >= 8 {
        score += 0.4;
        reasons.push(format!(
            "{} releases in the last 30 days",
            stats.releases_last_30_days
        ));
    } else if stats.releases_last_year >= 40 {
        score += 0.3;
        reasons.push(format!(
            "{} releases in the last year",
            stats.releases_last_year
        ));
    }
    if stats.total_tracks >= 300 {
        score += 0.2;
        reasons.push("unusually large catalogue".to_string());
    }
    if let Some(days) = stats.first_release_days_ago {
        if days <= 540 && stats.total_tracks >= 100 {
            score += 0.2;
            reasons.push(format!(
                "{} songs in under {} months",
                stats.total_tracks,
                days / 30 + 1
            ));
        }
    }
    if !stats.has_external_presence {
        score += 0.3;
        reasons.push("no presence outside streaming (MusicBrainz)".to_string());
    }
    (score.min(1.0), reasons)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Allowed,
    /// Confirmed AI (community blocklist or your own report).
    Blocked {
        artist: String,
        evidence: String,
    },
    /// Looks AI but not confirmed.
    Suspicious {
        artist: String,
        score: f32,
        reasons: Vec<String>,
    },
    /// You hid this song or artist forever.
    HiddenByYou,
}

pub struct AiFilter {
    pub blocklist: Blocklist,
    pub stats: HashMap<String, ArtistStats>,
    /// Hide AI songs at all (the "Hide AI songs" switch).
    pub enabled: bool,
    /// Hide suspicious artists too, not only blocklisted ones.
    pub strict: bool,
    /// Artists the user marked as "this is a real artist, never hide".
    pub user_allowlist: HashSet<String>,
    /// Artists the user reported as AI (artist ID -> name).
    pub reported: HashMap<String, String>,
    /// Artists the user hid forever (not about AI).
    pub hidden_artists: HashSet<String>,
    /// Songs the user hid forever.
    pub hidden_tracks: HashSet<String>,
}

pub const SUSPICION_THRESHOLD: f32 = 0.7;

impl AiFilter {
    pub fn new(blocklist: Blocklist) -> Self {
        Self {
            blocklist,
            stats: HashMap::new(),
            enabled: true,
            strict: false,
            user_allowlist: HashSet::new(),
            reported: HashMap::new(),
            hidden_artists: HashSet::new(),
            hidden_tracks: HashSet::new(),
        }
    }

    /// What Kickgate thinks of one artist.
    pub fn check_artist(&self, id: &str, name: &str) -> Verdict {
        if self.hidden_artists.contains(id) {
            return Verdict::HiddenByYou;
        }
        if self.user_allowlist.contains(id) {
            return Verdict::Allowed;
        }
        if let Some(entry) = self.blocklist.get(id) {
            return Verdict::Blocked {
                artist: entry.name.clone(),
                evidence: entry.evidence.clone(),
            };
        }
        if self.reported.contains_key(id) {
            return Verdict::Blocked {
                artist: name.to_string(),
                evidence: "reported by you".into(),
            };
        }
        if let Some(entry) = self.blocklist.suspect(id) {
            let reasons = vec![if entry.note.is_empty() {
                "listed as likely AI by the community".to_string()
            } else {
                entry.note.clone()
            }];
            return Verdict::Suspicious {
                artist: entry.name.clone(),
                score: SUSPICION_THRESHOLD,
                reasons,
            };
        }
        if let Some(stats) = self.stats.get(id) {
            let (score, reasons) = suspicion(stats);
            if score >= SUSPICION_THRESHOLD {
                return Verdict::Suspicious {
                    artist: name.to_string(),
                    score,
                    reasons,
                };
            }
        }
        Verdict::Allowed
    }

    pub fn check(&self, track: &Track) -> Verdict {
        if self.hidden_tracks.contains(&track.id) {
            return Verdict::HiddenByYou;
        }
        let mut worst = Verdict::Allowed;
        for artist in &track.artists {
            match self.check_artist(&artist.id, &artist.name) {
                Verdict::Allowed => {}
                v @ (Verdict::HiddenByYou | Verdict::Blocked { .. }) => return v,
                v @ Verdict::Suspicious { .. } => {
                    if worst == Verdict::Allowed {
                        worst = v;
                    }
                }
            }
        }
        worst
    }

    /// Should this verdict hide a song?
    pub fn verdict_hides(&self, v: &Verdict) -> bool {
        match v {
            Verdict::Allowed => false,
            Verdict::HiddenByYou => true,
            Verdict::Blocked { .. } => self.enabled,
            Verdict::Suspicious { .. } => self.enabled && self.strict,
        }
    }

    /// Should this track be hidden from the user?
    pub fn hides(&self, track: &Track) -> bool {
        self.verdict_hides(&self.check(track))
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
            artists: vec![Artist {
                id: artist_id.into(),
                name: artist_id.into(),
            }],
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
            ArtistStats {
                releases_last_30_days: 12,
                total_tracks: 50,
                has_external_presence: false,
                ..Default::default()
            },
        );
        assert!(matches!(
            filter.check(&track("sus")),
            Verdict::Suspicious { .. }
        ));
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
        let list =
            Blocklist::from_toml(text).expect("blocklist/ai-artists.toml must be valid TOML");
        assert!(
            list.len() >= 20,
            "the shipped blocklist should not be empty"
        );
        for e in list.confirmed().iter().chain(list.suspects().iter()) {
            assert_eq!(
                e.id.len(),
                22,
                "{}: Spotify artist IDs are 22 characters",
                e.name
            );
            assert!(
                e.id.chars().all(|c| c.is_ascii_alphanumeric()),
                "{}: bad ID",
                e.name
            );
            assert!(
                e.evidence.starts_with("https://"),
                "{}: evidence must be a link",
                e.name
            );
        }
    }

    #[test]
    fn suspects_only_hidden_in_strict_mode() {
        let list = "[[suspect]]\nid = \"maybe\"\nname = \"Maybe\"\nevidence = \"https://x\"\n";
        let mut filter = AiFilter::new(Blocklist::from_toml(list).unwrap());
        assert!(matches!(
            filter.check(&track("maybe")),
            Verdict::Suspicious { .. }
        ));
        assert!(!filter.hides(&track("maybe")));
        filter.strict = true;
        assert!(filter.hides(&track("maybe")));
    }

    #[test]
    fn reported_and_hidden_by_user() {
        let mut filter = AiFilter::new(Blocklist::default());
        filter.reported.insert("rep".into(), "Rep".into());
        filter.hidden_artists.insert("meh".into());
        filter.hidden_tracks.insert("t-song".into());
        assert!(filter.hides(&track("rep")));
        assert!(filter.hides(&track("meh")));
        assert!(filter.hides(&track("song")));
        // turning the AI filter off shows reported artists again, but never the ones you hid
        filter.enabled = false;
        assert!(!filter.hides(&track("rep")));
        assert!(filter.hides(&track("meh")));
        // "allow anyway" wins over your own AI report, but not over "hide forever"
        filter.enabled = true;
        filter.user_allowlist.insert("rep".into());
        filter.user_allowlist.insert("meh".into());
        assert!(!filter.hides(&track("rep")));
        assert!(filter.hides(&track("meh")));
    }

    #[test]
    fn ai_in_name() {
        assert!(name_mentions_ai("BURNIN' BRIDGES Ai Music"));
        assert!(name_mentions_ai("Sunny A.I. Band"));
        assert!(!name_mentions_ai("Aitana"));
        assert!(!name_mentions_ai("Kaiser Chiefs"));
    }

    #[test]
    fn one_signal_is_not_enough() {
        // a busy real producer: many releases, but known on MusicBrainz
        let busy = ArtistStats {
            releases_last_30_days: 10,
            releases_last_year: 60,
            total_tracks: 400,
            has_external_presence: true,
            ..Default::default()
        };
        assert!(suspicion(&busy).0 < SUSPICION_THRESHOLD);
        // a small new artist nobody documented yet
        let small = ArtistStats {
            releases_last_30_days: 1,
            releases_last_year: 4,
            total_tracks: 12,
            has_external_presence: false,
            ..Default::default()
        };
        assert!(suspicion(&small).0 < SUSPICION_THRESHOLD);
        // brand new, 200 songs in a year, nowhere else
        let farm = ArtistStats {
            releases_last_30_days: 9,
            releases_last_year: 70,
            total_tracks: 220,
            first_release_days_ago: Some(300),
            has_external_presence: false,
            ..Default::default()
        };
        assert!(suspicion(&farm).0 >= SUSPICION_THRESHOLD);
    }
}
