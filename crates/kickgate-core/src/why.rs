//! "Why this?": a short, honest reason under every song Kickgate picks for you.
//!
//! The radio already knows *why* each song is a candidate (its [`Signals`]);
//! this turns the strongest of them into plain words, so you can see that the
//! pick is not random. At most two reasons per song, strongest first.

use crate::radio::Signals;

/// Most reasons shown under one song.
pub const MAX_REASONS: usize = 2;

/// Reasons for a radio song. `seed` is the artist the radio started from,
/// `artist` the main artist of the picked song.
pub fn radio_reasons(s: &Signals, seed: &str, artist: &str) -> Vec<String> {
    // (strength, text): strength follows the weights in radio::score
    let mut out: Vec<(f32, String)> = Vec::new();
    match (s.lb_rank, s.spotify_rank) {
        (Some(_), Some(_)) => out.push((12.0, format!("Fans of {seed} play it, and Spotify's radio agrees"))),
        (Some(r), None) => out.push((6.0 - (r as f32 * 0.08).min(3.0), format!("Fans of {seed} also play this"))),
        (None, Some(r)) => out.push((5.5 - (r as f32 * 0.08).min(3.0), "Spotify's radio for this song suggests it".into())),
        (None, None) => {}
    }
    if s.shared_playlists > 0 {
        let n = s.shared_playlists;
        let text = if n == 1 { format!("Next to {seed} in one of your playlists") } else { format!("Next to {seed} in {n} of your playlists") };
        out.push((4.0 * (1.0 + n as f32).ln(), text));
    }
    if s.collaborator {
        out.push((2.0, format!("{artist} made songs with {seed}")));
    }
    if s.shared_genres > 0 {
        out.push((1.5 * s.shared_genres.min(4) as f32, format!("Same style as {seed}")));
    }
    if s.top_artist {
        out.push((1.5, format!("You play {artist} a lot")));
    }
    if s.same_artist {
        out.push((1.0, format!("More from {seed}")));
    }
    finish(out)
}

/// Sorts by strength, drops duplicates and keeps the best [`MAX_REASONS`].
pub(crate) fn finish(mut out: Vec<(f32, String)>) -> Vec<String> {
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut texts: Vec<String> = Vec::new();
    for (_, t) in out {
        if !texts.contains(&t) {
            texts.push(t);
        }
        if texts.len() == MAX_REASONS {
            break;
        }
    }
    texts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strongest_reason_comes_first_and_at_most_two() {
        let s = Signals { lb_rank: Some(0), shared_playlists: 3, top_artist: true, same_artist: false, collaborator: true, ..Default::default() };
        let r = radio_reasons(&s, "Seed", "Other");
        assert_eq!(r.len(), 2);
        assert_eq!(r[0], "Fans of Seed also play this");
        assert_eq!(r[1], "Next to Seed in 3 of your playlists");
    }

    #[test]
    fn both_sources_are_named_together() {
        let s = Signals { lb_rank: Some(4), spotify_rank: Some(2), ..Default::default() };
        assert_eq!(radio_reasons(&s, "Seed", "X"), vec!["Fans of Seed play it, and Spotify's radio agrees"]);
    }

    #[test]
    fn no_signals_no_reasons() {
        assert!(radio_reasons(&Signals::default(), "Seed", "X").is_empty());
    }
}
