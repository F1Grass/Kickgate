//! DJ-style mix: puts a playlist in an order that flows (tempo, key and energy)
//! and plans how each song blends into the next.
//!
//! Ordering is done here. Actually blending the audio (crossfade, tempo matching)
//! is the job of the playback backend, and how much it can do depends on the
//! backend (see docs/PLAYBACK.md).

use serde::Serialize;

use crate::model::{AudioFeatures, CamelotKey, Track};

/// Distance between two keys on the Camelot wheel. 0 = same key, 1 = perfect neighbour.
pub fn key_distance(a: CamelotKey, b: CamelotKey) -> u8 {
    let diff = (a.number as i16 - b.number as i16).rem_euclid(12) as u8;
    let around = diff.min(12 - diff);
    if a.major == b.major {
        around
    } else if around == 0 {
        1 // relative major/minor, e.g. 8A <-> 8B, mixes well
    } else {
        around + 2
    }
}

/// Converts a key as music databases give it (pitch class 0 = C .. 11 = B,
/// `major` or minor) to the Camelot wheel DJs use.
pub fn camelot(pitch_class: u8, major: bool) -> CamelotKey {
    // relative major of a minor key is 3 semitones up; both share a number
    let pc = if major { pitch_class } else { pitch_class + 3 } % 12;
    let number = ((pc as u16 * 7) % 12 + 7) % 12 + 1;
    CamelotKey { number: number as u8, major }
}

/// Tempo difference in percent, also accepting half/double time (e.g. 70 vs 140 BPM).
pub fn bpm_distance(a: f32, b: f32) -> f32 {
    [b, b * 2.0, b / 2.0]
        .iter()
        .map(|candidate| ((a - candidate).abs() / a) * 100.0)
        .fold(f32::INFINITY, f32::min)
}

/// How rough the transition from `a` to `b` would sound. Lower is smoother.
pub fn transition_cost(a: &AudioFeatures, b: &AudioFeatures) -> f32 {
    let tempo = bpm_distance(a.bpm, b.bpm); // ~0..50
    let key = match (a.key, b.key) {
        (Some(x), Some(y)) => key_distance(x, y) as f32 * 4.0, // 0..32
        _ => 12.0, // unknown: count as an average match
    };
    let energy = (a.energy - b.energy).abs() * 20.0; // 0..20
    tempo + key + energy
}

/// Orders tracks so each transition is as smooth as possible.
/// Greedy: start with the first track and always pick the smoothest next one.
/// Tracks without audio features are appended at the end in original order.
pub fn order_playlist(tracks: &[Track]) -> Vec<Track> {
    let (mut pool, unknown): (Vec<&Track>, Vec<&Track>) =
        tracks.iter().partition(|t| t.features.is_some());
    let mut ordered: Vec<Track> = Vec::with_capacity(tracks.len());
    if !pool.is_empty() {
        let mut current = pool.remove(0);
        ordered.push(current.clone());
        while !pool.is_empty() {
            let from = current.features.as_ref().unwrap();
            let (best, _) = pool
                .iter()
                .enumerate()
                .map(|(i, t)| (i, transition_cost(from, t.features.as_ref().unwrap())))
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .unwrap();
            current = pool.remove(best);
            ordered.push(current.clone());
        }
    }
    ordered.extend(unknown.into_iter().cloned());
    ordered
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Transition {
    pub from_id: String,
    pub to_id: String,
    /// How long the two songs overlap.
    pub crossfade_secs: f32,
    /// Speed factor for the incoming song so the beats line up (1.0 = unchanged).
    /// Only backends with direct audio access can apply this.
    pub tempo_ratio: f32,
}

/// Plans the blend between every pair of consecutive tracks.
pub fn plan_transitions(ordered: &[Track]) -> Vec<Transition> {
    ordered
        .windows(2)
        .map(|pair| {
            let (a, b) = (&pair[0], &pair[1]);
            let (crossfade_secs, tempo_ratio) = match (&a.features, &b.features) {
                (Some(fa), Some(fb)) => {
                    let cost = transition_cost(fa, fb);
                    // Smooth pairs get a long DJ blend, rough pairs a short one.
                    let fade = (12.0 - cost / 4.0).clamp(4.0, 12.0);
                    let ratio = if bpm_distance(fa.bpm, fb.bpm) <= 8.0 { fa.bpm / nearest(fa.bpm, fb.bpm) } else { 1.0 };
                    (fade, ratio)
                }
                _ => (6.0, 1.0),
            };
            Transition { from_id: a.id.clone(), to_id: b.id.clone(), crossfade_secs, tempo_ratio }
        })
        .collect()
}

/// `b`, or its double/half time, whichever is closest to `a`.
fn nearest(a: f32, b: f32) -> f32 {
    [b, b * 2.0, b / 2.0].into_iter().min_by(|x, y| (a - x).abs().total_cmp(&(a - y).abs())).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(number: u8, major: bool) -> CamelotKey {
        CamelotKey { number, major }
    }

    fn t(id: &str, bpm: f32, k: CamelotKey, energy: f32) -> Track {
        Track {
            id: id.into(),
            name: id.into(),
            artists: vec![],
            duration_ms: 200_000,
            features: Some(AudioFeatures { bpm, key: Some(k), energy }),
        }
    }

    #[test]
    fn camelot_distances() {
        assert_eq!(key_distance(key(8, false), key(8, false)), 0);
        assert_eq!(key_distance(key(8, false), key(9, false)), 1);
        assert_eq!(key_distance(key(12, true), key(1, true)), 1);
        assert_eq!(key_distance(key(8, false), key(8, true)), 1);
        assert_eq!(key_distance(key(1, false), key(7, false)), 6);
    }

    #[test]
    fn keys_convert_to_camelot() {
        assert_eq!(camelot(0, true), key(8, true)); // C major = 8B
        assert_eq!(camelot(9, false), key(8, false)); // A minor = 8A
        assert_eq!(camelot(7, true), key(9, true)); // G major = 9B
        assert_eq!(camelot(5, true), key(7, true)); // F major = 7B
        assert_eq!(camelot(4, false), key(9, false)); // E minor = 9A
        assert_eq!(camelot(1, true), key(3, true)); // Db major = 3B
    }

    #[test]
    fn half_time_counts_as_close() {
        assert!(bpm_distance(140.0, 70.0) < 0.01);
        assert!(bpm_distance(128.0, 126.0) < 2.0);
    }

    #[test]
    fn ordering_groups_similar_songs() {
        let tracks = vec![
            t("a", 124.0, key(8, false), 0.6),
            t("far", 90.0, key(2, true), 0.2),
            t("b", 125.0, key(9, false), 0.65),
            t("c", 126.0, key(9, false), 0.7),
        ];
        let ids: Vec<_> = order_playlist(&tracks).into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["a", "b", "c", "far"]);
    }

    #[test]
    fn tracks_without_features_go_last() {
        let mut unknown = t("u", 0.0, key(1, false), 0.0);
        unknown.features = None;
        let tracks = vec![unknown, t("a", 120.0, key(1, false), 0.5)];
        let ids: Vec<_> = order_playlist(&tracks).into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["a", "u"]);
    }

    #[test]
    fn transitions_match_tempo_when_close() {
        let tracks = vec![t("a", 124.0, key(8, false), 0.6), t("b", 128.0, key(8, false), 0.6)];
        let plan = plan_transitions(&tracks);
        assert_eq!(plan.len(), 1);
        assert!((plan[0].tempo_ratio - 124.0 / 128.0).abs() < 1e-4);
        assert!(plan[0].crossfade_secs > 8.0);
    }
}
