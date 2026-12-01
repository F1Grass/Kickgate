//! The home page's "Made for you" mixes, built by Kickgate itself.
//!
//! Spotify gives new apps no recommendations, so each mix starts from one of
//! your most played artists and fills up with songs from your own listening
//! (top songs and Liked Songs) that fit: your other favourite artists first,
//! songs you played very recently pushed back, never more than two songs by
//! the same artist in a row of picks, and AI songs never. Every mix gets a
//! slightly different shuffle so they don't all look alike.
//!
//! Each mix also stays in its artist's style: when the genres are known (from
//! Deezer, see [`crate::style`]), songs from far-away styles stay out of it, so
//! a Metallica mix does not get your classical favourites.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::ai_filter::AiFilter;
use crate::model::Track;
use crate::style;
use crate::taste::Taste;

#[derive(Debug, Serialize, PartialEq)]
pub struct Mix {
    /// Artist ID the mix is built around.
    pub artist_id: String,
    pub artist_name: String,
    /// Track IDs in play order.
    pub tracks: Vec<String>,
}

/// `top_artists`: your most played artist IDs, best first.
/// `pool`: songs Kickgate may use (your top songs, then Liked Songs). Duplicates are fine.
/// `recent`: track IDs played in the last days (they go to the back).
/// `genres`: Deezer genres per artist ID, where known (may be empty).
#[allow(clippy::too_many_arguments)]
pub fn mixes(
    top_artists: &[String],
    pool: &[Track],
    recent: &HashSet<String>,
    genres: &HashMap<String, Vec<u32>>,
    filter: &AiFilter,
    taste: &Taste,
    count: usize,
    length: usize,
) -> Vec<Mix> {
    // unique, allowed songs
    let mut seen = HashSet::new();
    let songs: Vec<&Track> = pool
        .iter()
        .filter(|t| seen.insert(t.id.clone()) && !filter.hides(t))
        .collect();
    let rank: HashMap<&str, usize> = top_artists.iter().enumerate().map(|(i, a)| (a.as_str(), i)).collect();
    let by = |t: &Track, a: &str| t.artists.iter().any(|x| x.id == a);

    let mut out = Vec::new();
    let mut used: HashMap<&str, u32> = HashMap::new(); // how many mixes already have a song
    for seed in top_artists {
        if out.len() >= count {
            break;
        }
        // songs you removed from this mix ("Not for this mix") stay out of it only
        let songs: Vec<&Track> = songs.iter().copied().filter(|t| !taste.is_disliked(&t.id, Some(seed))).collect();
        let own: Vec<&Track> = songs.iter().copied().filter(|t| by(t, seed)).collect();
        if own.len() < 2 || taste.artist_affinity(seed) < -0.4 {
            continue; // not enough songs to build around, or you keep skipping this artist
        }
        // artists who appear on the seed artist's songs (features) belong with it
        let friends: HashSet<&str> = own.iter().flat_map(|t| t.artists.iter().map(|a| a.id.as_str())).collect();
        let mix_no = out.len() as u64;
        let seed_genres = genres.get(seed.as_str()).map(Vec::as_slice).unwrap_or_default();
        let gap = |t: &Track| -> Option<f32> {
            t.artists.iter().filter_map(|a| genres.get(&a.id)).filter_map(|g| style::genres_gap(seed_genres, g)).reduce(f32::min)
        };
        let fit = |t: &Track| -> f32 {
            let mut s = 0.0;
            for a in &t.artists {
                if let Some(r) = rank.get(a.id.as_str()) {
                    s += 2.0 / (1.0 + *r as f32).sqrt();
                }
                if friends.contains(a.id.as_str()) {
                    s += 1.5;
                }
            }
            if recent.contains(&t.id) {
                s -= 1.2;
            }
            s -= 0.8 * *used.get(t.id.as_str()).unwrap_or(&0) as f32;
            // other styles move back (close ones a little, far ones a lot)
            if let Some(g) = gap(t) {
                s -= 5.0 * g * g;
            }
            // what Kickgate learned from you (finished, skipped, liked, listened together)
            s += 0.6 * taste.boost(t, Some(seed));
            s + jitter(mix_no, &t.id)
        };

        let mut own_sorted = own.clone();
        own_sorted.sort_by(|a, b| fit(b).total_cmp(&fit(a)));
        // songs from a completely different style stay out of this mix
        let mut others: Vec<&Track> = songs
            .iter()
            .copied()
            .filter(|t| !by(t, seed) && (friends.iter().any(|f| by(t, f)) || gap(t).is_none_or(|g| g < style::TOO_FAR)))
            .collect();
        others.sort_by(|a, b| fit(b).total_cmp(&fit(a)));

        // every third song is by the seed artist; at most two per other artist
        let mut picks: Vec<&Track> = Vec::new();
        let mut per_artist: HashMap<&str, u32> = HashMap::new();
        let (mut oi, mut si) = (others.iter(), own_sorted.iter().take(length / 3 + 1));
        while picks.len() < length {
            let want_own = picks.len() % 3 == 0;
            let next = if want_own { si.next().or_else(|| oi.next()) } else { oi.next().or_else(|| si.next()) };
            let Some(t) = next else { break };
            let main = t.artists.first().map(|a| a.id.as_str()).unwrap_or("");
            if main != seed.as_str() {
                let n = per_artist.entry(main).or_insert(0);
                if *n >= 2 {
                    continue;
                }
                *n += 1;
            }
            picks.push(t);
        }
        for t in &picks {
            *used.entry(t.id.as_str()).or_insert(0) += 1;
        }
        let name = own[0].artists.iter().find(|a| &a.id == seed).map(|a| a.name.clone()).unwrap_or_default();
        out.push(Mix { artist_id: seed.clone(), artist_name: name, tracks: picks.iter().map(|t| t.id.clone()).collect() });
    }
    out
}

/// Small, stable per-mix variation (0..0.6) so mixes differ but don't reshuffle on every visit.
fn jitter(mix: u64, id: &str) -> f32 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ mix.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for b in id.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01B3);
    }
    (h % 1000) as f32 / 1000.0 * 0.6
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_filter::Blocklist;
    use crate::model::Artist;

    fn t(id: &str, artists: &[&str]) -> Track {
        Track {
            id: id.into(),
            name: id.into(),
            artists: artists.iter().map(|a| Artist { id: (*a).into(), name: a.to_uppercase() }).collect(),
            duration_ms: 1,
            features: None,
        }
    }

    #[test]
    fn builds_a_mix_per_favourite_artist_without_ai() {
        let filter = AiFilter::new(Blocklist::from_toml("[[artist]]\nid = \"ai\"\nname = \"AI\"\nevidence = \"x\"\n").unwrap());
        let pool = vec![
            t("a1", &["a"]), t("a2", &["a", "f"]), t("a3", &["a"]),
            t("b1", &["b"]), t("b2", &["b"]),
            t("f1", &["f"]), t("x1", &["x"]), t("x2", &["x"]), t("x3", &["x"]), t("ai1", &["ai"]),
        ];
        let top = vec!["a".to_string(), "b".to_string(), "lonely".to_string()];
        let m = mixes(&top, &pool, &HashSet::new(), &HashMap::new(), &filter, &Taste::default(), 6, 8);
        assert_eq!(m.len(), 2, "no mix for an artist with fewer than 2 songs");
        assert_eq!(m[0].artist_name, "A");
        assert!(m[0].tracks[0].starts_with('a'), "starts with the seed artist");
        assert!(!m.iter().any(|x| x.tracks.contains(&"ai1".to_string())));
        assert!(m[0].tracks.iter().filter(|id| id.starts_with('x')).count() <= 2);
        // a featured artist's song ranks above an unrelated one
        let pos = |id: &str| m[0].tracks.iter().position(|x| x == id).unwrap_or(99);
        assert!(pos("f1") < pos("x1"));
    }

    #[test]
    fn a_metal_mix_leaves_out_classical_favourites() {
        let filter = AiFilter::new(Blocklist::default());
        let pool = vec![
            t("m1", &["metallica"]), t("m2", &["metallica"]), t("m3", &["metallica"]),
            t("s1", &["slayer"]), t("s2", &["slayer"]),
            t("b1", &["beethoven"]), t("b2", &["beethoven"]),
            t("u1", &["unknown"]),
        ];
        let genres: HashMap<String, Vec<u32>> = [
            ("metallica".to_string(), vec![style::genre::METAL]),
            ("slayer".to_string(), vec![style::genre::METAL]),
            ("beethoven".to_string(), vec![style::genre::CLASSICAL]),
        ]
        .into();
        let top = vec!["metallica".to_string(), "beethoven".to_string()];
        let m = mixes(&top, &pool, &HashSet::new(), &genres, &filter, &Taste::default(), 6, 8);
        assert!(!m[0].tracks.iter().any(|id| id.starts_with('b')), "{:?}", m[0].tracks);
        assert!(m[0].tracks.contains(&"s1".to_string()));
        assert!(m[0].tracks.contains(&"u1".to_string()), "unknown style is allowed");
        assert!(!m[1].tracks.iter().any(|id| id.starts_with('m') || id.starts_with('s')), "{:?}", m[1].tracks);
    }
}
