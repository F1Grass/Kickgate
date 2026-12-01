//! Song radio: "keep playing songs like this one".
//!
//! Spotify removed recommendations, related artists and audio features for new
//! apps, so Kickgate builds its own radio. The UI collects candidate songs from
//! a few places and tells us *why* each one is a candidate (its signals); this
//! module scores them, removes AI songs, and orders them so the same artist
//! does not play twice in a row.
//!
//! Signals, strongest first:
//! - `lb_rank`: position in ListenBrainz's radio for the seed artist (open data
//!   from what listeners play together; 0 = closest match). Not from Spotify.
//! - `spotify_rank`: position in Spotify's own song radio (what the official app
//!   would play next). A song both Spotify and ListenBrainz suggest scores highest.
//! - `top_artist`: the artist is one of your most played (from your Spotify stats)
//! - `shared_playlists`: how many of your own playlists hold both this song's
//!   artist and the seed's artist (people put songs of the same style together)
//! - `shared_genres`: genres this artist shares with the seed artist
//! - `collaborator`: this artist has made songs together with the seed artist
//! - `same_artist`: a song by the seed artist itself (a little is nice, a lot is boring)
//!
//! Style guard (see [`crate::style`]): every candidate is also compared with the
//! style the radio started in, so it doesn't wander off (Metallica -> Beethoven):
//! - `style_related`: Deezer lists this artist as similar to the seed artist
//! - `genre_gap`: how far this artist's genres are from the seed's (0 = same)
//! - `energy_gap`: how far this song's energy is from the seed song's

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::ai_filter::AiFilter;
use crate::model::Track;
use crate::style;
use crate::taste::Taste;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Signals {
    /// Position in the ListenBrainz radio (0 = best), if the song came from there.
    #[serde(default)]
    pub lb_rank: Option<u32>,
    /// Position in Spotify's own radio (0 = best), if Spotify suggested it.
    #[serde(default)]
    pub spotify_rank: Option<u32>,
    /// The artist is among your most played artists on Spotify.
    #[serde(default)]
    pub top_artist: bool,
    #[serde(default)]
    pub shared_playlists: u32,
    #[serde(default)]
    pub shared_genres: u32,
    #[serde(default)]
    pub collaborator: bool,
    #[serde(default)]
    pub same_artist: bool,
    /// Deezer lists this artist as similar to the seed artist.
    #[serde(default)]
    pub style_related: bool,
    /// 0 (same genre as the seed) ..= 1 (nothing in common); None = unknown.
    #[serde(default)]
    pub genre_gap: Option<f32>,
    /// 0 (same energy as the seed song) ..= 1 (calm vs very loud); None = unknown.
    #[serde(default)]
    pub energy_gap: Option<f32>,
}

impl Signals {
    /// True when no style source suggested this song: it is only here because
    /// it sits in your library, which says nothing about its style.
    pub fn weak(&self) -> bool {
        self.lb_rank.is_none() && self.spotify_rank.is_none() && !self.collaborator && !self.same_artist && !self.style_related && self.shared_genres == 0
    }

    /// So far from the radio's style that it should not play at all.
    pub fn too_far(&self) -> bool {
        !self.style_related && !self.same_artist && self.genre_gap.is_some_and(|g| g >= style::TOO_FAR)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Candidate {
    pub track: Track,
    #[serde(default)]
    pub signals: Signals,
}

/// How well a candidate matches the seed song. Higher is better.
pub fn score(s: &Signals) -> f32 {
    let mut v = 0.0;
    if let Some(rank) = s.lb_rank {
        v += 6.0 - (rank as f32 * 0.08).min(3.0);
    }
    if let Some(rank) = s.spotify_rank {
        v += 5.5 - (rank as f32 * 0.08).min(3.0);
    }
    if s.top_artist {
        v += 1.5;
    }
    v += 2.0 * (1.0 + s.shared_playlists as f32).ln() * 2.0;
    v += 1.5 * s.shared_genres.min(4) as f32;
    if s.collaborator {
        v += 2.0;
    }
    if s.same_artist {
        v += 1.0;
    }
    v + style::penalty(s.genre_gap, s.energy_gap, s.style_related, s.weak())
}

/// Most songs by the seed artist allowed in one radio batch.
pub const MAX_SAME_ARTIST: usize = 2;

/// Returns track IDs in play order: AI songs, already-heard songs and duplicates
/// removed, best matches first, never the same artist twice in a row.
/// `jitter` adds a small per-track random value so every radio feels a bit different.
/// `taste` adds what Kickgate learned from your listening (see [`crate::taste`]);
/// `seed_artist` is the artist the radio started from.
pub fn plan(
    candidates: Vec<Candidate>,
    exclude_ids: &HashSet<String>,
    filter: &AiFilter,
    taste: &Taste,
    seed_artist: Option<&str>,
    jitter: impl Fn(&str) -> f32,
    limit: usize,
) -> Vec<String> {
    let mut seen = HashSet::new();
    // leave out songs from a completely different style, unless that would
    // leave the radio nearly empty (then they just go to the back)
    let in_style = candidates.iter().filter(|c| !c.signals.too_far()).count();
    let candidates: Vec<Candidate> = if in_style * 2 >= limit.min(candidates.len()) {
        candidates.into_iter().filter(|c| !c.signals.too_far()).collect()
    } else {
        candidates
    };
    let mut pool: Vec<(f32, Candidate)> = candidates
        .into_iter()
        .filter(|c| !exclude_ids.contains(&c.track.id))
        .filter(|c| !filter.hides(&c.track))
        .filter(|c| !taste.is_disliked(&c.track.id, seed_artist))
        // the same song often exists several times (single, album, remaster)
        .filter(|c| seen.insert(song_key(&c.track)))
        .map(|c| {
            let s = score(&c.signals) + taste.learned(&c.signals) + taste.boost(&c.track, seed_artist) + jitter(&c.track.id);
            (s, c)
        })
        .collect();
    pool.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut out = Vec::new();
    let mut same_artist = 0;
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut last_artist: Option<String> = None;
    while out.len() < limit && !pool.is_empty() {
        // best song whose main artist did not just play; artists already in the
        // batch count a bit less each time, so the radio stays varied
        let pick = pool
            .iter()
            .enumerate()
            .filter(|(_, (_, c))| main_artist(&c.track) != last_artist.as_deref())
            .map(|(i, (s, c))| (i, s - 1.0 * *per_artist.get(main_artist(&c.track).unwrap_or_default()).unwrap_or(&0) as f32))
            // first of equals wins, so ties keep their order
            .fold(None, |best: Option<(usize, f32)>, x| match best {
                Some(b) if b.1 >= x.1 => Some(b),
                _ => Some(x),
            })
            .map(|(i, _)| i)
            .unwrap_or(0);
        let (_, c) = pool.remove(pick);
        let artist = main_artist(&c.track).unwrap_or_default().to_string();
        if c.signals.same_artist {
            if same_artist >= MAX_SAME_ARTIST {
                continue;
            }
            same_artist += 1;
        }
        let n = per_artist.entry(artist.clone()).or_default();
        if *n >= 3 {
            continue;
        }
        *n += 1;
        last_artist = Some(artist);
        out.push(c.track.id);
    }
    out
}

fn main_artist(t: &Track) -> Option<&str> {
    t.artists.first().map(|a| a.id.as_str())
}

fn song_key(t: &Track) -> String {
    let name = t.name.to_lowercase();
    let cut = [" - ", " (", " ["]
        .iter()
        .filter_map(|sep| name.find(sep))
        .min()
        .unwrap_or(name.len());
    let base = name[..cut].trim();
    format!("{}|{}", main_artist(t).unwrap_or_default(), base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_filter::Blocklist;
    use crate::model::Artist;

    fn c(id: &str, name: &str, artist: &str, s: Signals) -> Candidate {
        Candidate {
            track: Track {
                id: id.into(),
                name: name.into(),
                artists: vec![Artist { id: artist.into(), name: artist.into() }],
                duration_ms: 1,
                features: None,
            },
            signals: s,
        }
    }

    fn filter() -> AiFilter {
        AiFilter::new(Blocklist::from_toml("[[artist]]\nid = \"ai\"\nname = \"AI\"\nevidence = \"x\"\n").unwrap())
    }

    #[test]
    fn style_matches_beat_same_artist_and_ai_is_removed() {
        let list = vec![
            c("same1", "A", "seed", Signals { same_artist: true, ..Default::default() }),
            c("pl", "B", "x", Signals { shared_playlists: 3, ..Default::default() }),
            c("gen", "C", "y", Signals { shared_genres: 2, ..Default::default() }),
            c("ai1", "D", "ai", Signals { shared_playlists: 9, ..Default::default() }),
        ];
        let out = plan(list, &HashSet::new(), &filter(), &Taste::default(), None, |_| 0.0, 10);
        assert_eq!(out, vec!["pl", "gen", "same1"]);
    }

    #[test]
    fn no_artist_twice_in_a_row_and_same_artist_capped() {
        let s = || Signals { same_artist: true, shared_genres: 4, ..Default::default() };
        let list = vec![
            c("s1", "One", "seed", s()),
            c("s2", "Two", "seed", s()),
            c("s3", "Three", "seed", s()),
            c("o1", "Other", "o", Signals { shared_genres: 1, ..Default::default() }),
        ];
        let out = plan(list, &HashSet::new(), &filter(), &Taste::default(), None, |_| 0.0, 10);
        assert_eq!(out, vec!["s1", "o1", "s2"]);
    }

    #[test]
    fn listenbrainz_matches_lead_in_their_order() {
        let lb = |r| Signals { lb_rank: Some(r), ..Default::default() };
        let list = vec![
            c("late", "L", "b", lb(20)),
            c("pl", "P", "c", Signals { shared_playlists: 1, ..Default::default() }),
            c("first", "F", "a", lb(0)),
        ];
        let out = plan(list, &HashSet::new(), &filter(), &Taste::default(), None, |_| 0.0, 10);
        assert_eq!(out, vec!["first", "late", "pl"]);
    }

    #[test]
    fn songs_both_spotify_and_listenbrainz_suggest_win() {
        let list = vec![
            c("lb", "A", "a", Signals { lb_rank: Some(0), ..Default::default() }),
            c("both", "B", "b", Signals { lb_rank: Some(5), spotify_rank: Some(5), ..Default::default() }),
            c("sp", "C", "c", Signals { spotify_rank: Some(0), ..Default::default() }),
        ];
        let out = plan(list, &HashSet::new(), &filter(), &Taste::default(), None, |_| 0.0, 10);
        assert_eq!(out, vec!["both", "lb", "sp"]);
    }

    #[test]
    fn duplicates_and_excluded_songs_are_skipped() {
        let s = || Signals { shared_genres: 1, ..Default::default() };
        let list = vec![
            c("a", "Song", "x", s()),
            c("b", "Song - Remastered 2011", "x", s()),
            c("seed", "Seed", "z", s()),
        ];
        let exclude: HashSet<String> = ["seed".to_string()].into();
        let out = plan(list, &exclude, &filter(), &Taste::default(), None, |_| 0.0, 10);
        assert_eq!(out, vec!["a"]);
    }

    #[test]
    fn metallica_radio_does_not_turn_into_beethoven() {
        let list = vec![
            // Spotify's radio suggests it at the top, but it is classical music
            c("beethoven", "Moonlight Sonata", "b", Signals { spotify_rank: Some(0), genre_gap: Some(1.0), ..Default::default() }),
            c("slayer", "Raining Blood", "s", Signals { spotify_rank: Some(6), genre_gap: Some(0.0), ..Default::default() }),
            c("acdc", "Thunderstruck", "a", Signals { lb_rank: Some(12), genre_gap: Some(0.25), ..Default::default() }),
            c("liked", "Some pop song", "p", Signals { top_artist: true, ..Default::default() }),
            c("megadeth", "Symphony of Destruction", "m", Signals { style_related: true, ..Default::default() }),
        ];
        let out = plan(list, &HashSet::new(), &filter(), &Taste::default(), None, |_| 0.0, 4);
        assert!(!out.contains(&"beethoven".to_string()), "{out:?}");
        assert_eq!(&out[..2], ["slayer", "acdc"]);
        assert_eq!(out.last().map(String::as_str), Some("liked"), "unknown library songs come last");
    }

    #[test]
    fn far_songs_stay_when_nothing_else_is_left() {
        let list = vec![
            c("far1", "A", "a", Signals { spotify_rank: Some(0), genre_gap: Some(1.0), ..Default::default() }),
            c("far2", "B", "b", Signals { spotify_rank: Some(1), genre_gap: Some(1.0), ..Default::default() }),
            c("near", "C", "c", Signals { spotify_rank: Some(9), genre_gap: Some(0.0), ..Default::default() }),
        ];
        let out = plan(list, &HashSet::new(), &filter(), &Taste::default(), None, |_| 0.0, 10);
        assert_eq!(out, vec!["near", "far1", "far2"]);
    }
}
