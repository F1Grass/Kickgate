//! Kickgate's own recommendation algorithm, version 0.
//!
//! Spotify removed its recommendations endpoint for new apps, so Kickgate ranks
//! candidate songs itself. Version 0 is deliberately simple and explainable:
//! songs by artists you play a lot score higher, songs you heard recently score
//! lower (so you get variety), and AI songs are always removed first.
//! Where candidates come from (your library, playlists, ListenBrainz/Last.fm
//! similar-artist data) is decided in docs/ROADMAP.md.

use std::collections::HashMap;

use crate::ai_filter::AiFilter;
use crate::model::Track;

#[derive(Debug, Default)]
pub struct TasteProfile {
    /// How many times the user played each artist recently.
    pub artist_plays: HashMap<String, u32>,
    /// Track IDs heard in the last few days.
    pub recently_played: Vec<String>,
}

pub fn score(track: &Track, profile: &TasteProfile) -> f32 {
    let affinity: u32 = track.artists.iter().filter_map(|a| profile.artist_plays.get(&a.id)).sum();
    let mut s = (1.0 + affinity as f32).ln();
    if profile.recently_played.contains(&track.id) {
        s -= 1.5;
    }
    s
}

/// Removes AI songs, then sorts the rest best-first.
pub fn rank(mut candidates: Vec<Track>, profile: &TasteProfile, filter: &AiFilter) -> Vec<Track> {
    filter.retain_allowed(&mut candidates);
    candidates.sort_by(|a, b| score(b, profile).total_cmp(&score(a, profile)));
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_filter::Blocklist;
    use crate::model::Artist;

    fn t(id: &str, artist: &str) -> Track {
        Track {
            id: id.into(),
            name: id.into(),
            artists: vec![Artist { id: artist.into(), name: artist.into() }],
            duration_ms: 1,
            features: None,
        }
    }

    #[test]
    fn favourite_artists_first_ai_removed() {
        let list = "[[artist]]\nid = \"ai\"\nname = \"AI\"\nevidence = \"x\"\n";
        let filter = AiFilter::new(Blocklist::from_toml(list).unwrap());
        let mut profile = TasteProfile::default();
        profile.artist_plays.insert("fav".into(), 50);
        let ranked = rank(vec![t("1", "other"), t("2", "ai"), t("3", "fav")], &profile, &filter);
        let ids: Vec<_> = ranked.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["3", "1"]);
    }
}
