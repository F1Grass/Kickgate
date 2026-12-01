//! Music style: how far apart two songs are in genre and energy.
//!
//! The radio used to trust whatever its sources suggested, so one odd pick
//! (a classical piece sitting in your Liked Songs, say) could turn a Metallica
//! radio into Beethoven. Now every candidate is compared with the style the
//! radio started in:
//! - genre: Kickgate looks up each artist's genres on Deezer (free, open
//!   data, not Spotify) and measures how far apart they are. Rock and metal
//!   are neighbours, metal and classical are worlds apart.
//! - similar artists: Deezer also lists artists similar to the seed artist;
//!   those always count as the same style.
//! - energy: calm songs after loud ones (and the other way) are pushed back.
//!
//! Close styles get only a small penalty, so the radio still discovers new
//! things; far-away styles are left out.

use serde::{Deserialize, Serialize};

/// Deezer's genre numbers (from api.deezer.com/genre).
pub mod genre {
    pub const POP: u32 = 132;
    pub const RAP: u32 = 116;
    pub const REGGAETON: u32 = 122;
    pub const ROCK: u32 = 152;
    pub const DANCE: u32 = 113;
    pub const RNB: u32 = 165;
    pub const ALTERNATIVE: u32 = 85;
    pub const CHRISTIAN: u32 = 186;
    pub const ELECTRO: u32 = 106;
    pub const FOLK: u32 = 466;
    pub const REGGAE: u32 = 144;
    pub const JAZZ: u32 = 129;
    pub const CHANSON: u32 = 52;
    pub const COUNTRY: u32 = 84;
    pub const CLASSICAL: u32 = 98;
    pub const FILMS_GAMES: u32 = 173;
    pub const METAL: u32 = 464;
    pub const SOUL_FUNK: u32 = 169;
    pub const AFRICAN: u32 = 2;
    pub const ARABIC: u32 = 12;
    pub const ASIAN: u32 = 16;
    pub const BLUES: u32 = 153;
    pub const BRAZILIAN: u32 = 75;
    pub const CUMBIA: u32 = 71;
    pub const INDIAN: u32 = 81;
    pub const KIDS: u32 = 95;
    pub const LATIN: u32 = 197;
}

const KNOWN: &[u32] = {
    use genre::*;
    &[
        POP, RAP, REGGAETON, ROCK, DANCE, RNB, ALTERNATIVE, CHRISTIAN, ELECTRO, FOLK, REGGAE, JAZZ, CHANSON, COUNTRY,
        CLASSICAL, FILMS_GAMES, METAL, SOUL_FUNK, AFRICAN, ARABIC, ASIAN, BLUES, BRAZILIAN, CUMBIA, INDIAN, KIDS, LATIN,
    ]
};

/// Pairs of genres that sit close together, with their distance
/// (0 = the same style, 1 = nothing in common). Pairs not listed are 1.
const NEAR: &[(u32, u32, f32)] = {
    use genre::*;
    &[
        // guitars
        (ROCK, METAL, 0.25),
        (ROCK, ALTERNATIVE, 0.2),
        (METAL, ALTERNATIVE, 0.35),
        (ROCK, BLUES, 0.4),
        (ROCK, POP, 0.5),
        (ROCK, FOLK, 0.6),
        (ROCK, COUNTRY, 0.65),
        (ALTERNATIVE, POP, 0.45),
        (ALTERNATIVE, ELECTRO, 0.55),
        (ALTERNATIVE, FOLK, 0.55),
        // pop and dance
        (POP, DANCE, 0.35),
        (POP, RNB, 0.4),
        (POP, ELECTRO, 0.5),
        (POP, RAP, 0.55),
        (POP, LATIN, 0.5),
        (POP, CHANSON, 0.5),
        (POP, COUNTRY, 0.6),
        (POP, SOUL_FUNK, 0.55),
        (DANCE, ELECTRO, 0.2),
        (DANCE, RNB, 0.55),
        (DANCE, RAP, 0.6),
        (DANCE, LATIN, 0.55),
        (DANCE, REGGAETON, 0.5),
        // urban
        (RAP, RNB, 0.3),
        (RAP, REGGAETON, 0.45),
        (RAP, ELECTRO, 0.6),
        (RAP, REGGAE, 0.6),
        (RAP, SOUL_FUNK, 0.55),
        (RNB, SOUL_FUNK, 0.3),
        (SOUL_FUNK, JAZZ, 0.4),
        (SOUL_FUNK, BLUES, 0.45),
        (REGGAETON, LATIN, 0.25),
        (LATIN, CUMBIA, 0.3),
        (LATIN, BRAZILIAN, 0.45),
        (REGGAE, AFRICAN, 0.55),
        // acoustic and older styles
        (JAZZ, BLUES, 0.3),
        (JAZZ, CLASSICAL, 0.6),
        (FOLK, COUNTRY, 0.3),
        (FOLK, CHANSON, 0.5),
        (BLUES, COUNTRY, 0.5),
        (CLASSICAL, FILMS_GAMES, 0.3),
        (CHRISTIAN, POP, 0.5),
        (CHRISTIAN, ROCK, 0.6),
    ]
};

/// How far apart two Deezer genres are (0..=1), or None when Kickgate does not
/// know one of them.
pub fn genre_distance(a: u32, b: u32) -> Option<f32> {
    if !KNOWN.contains(&a) || !KNOWN.contains(&b) {
        return None;
    }
    if a == b {
        return Some(0.0);
    }
    Some(NEAR.iter().find(|(x, y, _)| (*x == a && *y == b) || (*x == b && *y == a)).map_or(1.0, |p| p.2))
}

/// Distance between two artists' genre lists: their closest pair of genres.
/// None when either list has no genre Kickgate knows.
pub fn genres_gap(a: &[u32], b: &[u32]) -> Option<f32> {
    a.iter().flat_map(|x| b.iter().filter_map(move |y| genre_distance(*x, *y))).reduce(f32::min)
}

/// The style a radio started in.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StyleRef {
    /// Genres of the seed artist (and of the song the radio started from).
    pub genres: Vec<u32>,
    /// Energy of the seed song, 0 (calm) ..= 1 (very energetic), if known.
    pub energy: Option<f32>,
}

/// Score change for a candidate, given how far it is from the radio's style.
/// `genre_gap` and `energy_gap` are 0 (same) ..= 1 (opposite); None = unknown.
/// `related`: Deezer lists this artist as similar to the seed artist.
/// `weak`: the only reason for this song is that it sits in your library
/// (Liked Songs, a playlist, a favourite artist), which says nothing about style.
pub fn penalty(genre_gap: Option<f32>, energy_gap: Option<f32>, related: bool, weak: bool) -> f32 {
    let mut v = 0.0;
    if related {
        v += 3.0;
    }
    match genre_gap {
        // a similar artist's albums can carry a neighbouring genre tag: forgive half
        Some(g) => v -= 9.0 * g * g * if related { 0.5 } else { 1.0 },
        // nothing known about this artist's style, and no style source suggested it
        None if weak && !related => v -= 2.0,
        None => {}
    }
    if let Some(e) = energy_gap {
        // a little change keeps it alive, a big jump (loud to calm) stands out
        v -= 6.0 * (e - 0.2).max(0.0);
    }
    v
}

/// Songs this far away in genre are left out of a radio completely,
/// unless Deezer calls the artist similar to the seed.
pub const TOO_FAR: f32 = 0.9;

#[cfg(test)]
mod tests {
    use super::genre::*;
    use super::*;

    #[test]
    fn neighbours_are_close_and_worlds_apart_are_far() {
        assert_eq!(genre_distance(METAL, METAL), Some(0.0));
        assert!(genre_distance(METAL, ROCK).unwrap() < 0.3);
        assert_eq!(genre_distance(METAL, CLASSICAL), Some(1.0));
        assert_eq!(genre_distance(CLASSICAL, METAL), Some(1.0), "order does not matter");
        assert_eq!(genre_distance(METAL, 9999), None);
        // an artist with rock and metal albums is close to a rock artist
        assert_eq!(genres_gap(&[METAL, ROCK], &[ROCK]), Some(0.0));
        assert_eq!(genres_gap(&[], &[ROCK]), None);
    }

    #[test]
    fn far_styles_lose_more_than_any_source_can_give() {
        // Spotify's own radio at rank 0 is worth about 5.5 points
        assert!(penalty(Some(1.0), None, false, false) < -5.5);
        assert!(penalty(Some(0.25), None, false, false) > -1.0, "rock after metal is fine");
        assert!(penalty(Some(0.0), None, true, false) > 0.0, "similar artists get a push");
        assert!(penalty(None, None, false, true) < 0.0, "unknown library songs go to the back");
        assert_eq!(penalty(None, None, false, false), 0.0);
        assert!(penalty(Some(0.0), Some(0.7), false, false) < -2.0, "loud to calm is pushed back");
    }
}
