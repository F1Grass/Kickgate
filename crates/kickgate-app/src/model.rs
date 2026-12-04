//! Turns Kickgate's data into what the Slint screens show.

use kickgate_backend::spotify::UiTrack;
use kickgate_backend::world_radio::Station;
use slint::{Color, Image, SharedString};

use crate::covers::Covers;
use crate::{NowPlaying, Song};

/// Colours of the tiles shown until a cover loads: printed-paper tones that suit
/// the warm dark background (same family as the design mock-ups).
const PALETTE: &[(u8, u8, u8)] = &[
    (0x1f, 0x3a, 0x5f), // navy
    (0x2d, 0x5e, 0x4a), // green
    (0xc9, 0xa2, 0x27), // mustard
    (0x3b, 0x3a, 0x8f), // indigo
    (0xc4, 0x55, 0x3a), // terracotta
    (0x7a, 0x2e, 0x3a), // wine
    (0xe8, 0xe0, 0xd0), // cream
    (0x5a, 0x6b, 0x3a), // olive
    (0xa8, 0xbc, 0xd4), // pale blue
    (0x26, 0x22, 0x1d), // charcoal
];

/// A stable colour for an ID (same ID, same colour).
pub fn tint(seed: &str) -> Color {
    let mut h: u32 = 2166136261;
    for b in seed.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let (r, g, b) = PALETTE[(h % PALETTE.len() as u32) as usize];
    Color::from_rgb_u8(r, g, b)
}

pub fn initial(name: &str) -> SharedString {
    name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default().into()
}

pub fn artists(t: &UiTrack) -> String {
    t.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
}

pub fn duration(ms: u32) -> SharedString {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60).into()
}

/// One cover for the screens: the real one when it is downloaded, else empty.
pub fn cover(covers: &mut Covers, url: Option<&str>) -> (Image, bool) {
    match url.and_then(|u| covers.get(u)) {
        Some(img) => (img, true),
        None => (Image::default(), false),
    }
}

pub fn song(t: &UiTrack, covers: &mut Covers, liked: bool, why: &str) -> Song {
    let (img, has) = cover(covers, t.cover_url.as_deref());
    song_with(t, img, has, liked, why)
}

/// Same, but only uses a cover that is already downloaded (asks for nothing).
pub fn song_peek(t: &UiTrack, covers: &Covers, liked: bool) -> Song {
    match t.cover_url.as_deref().and_then(|u| covers.peek(u)) {
        Some(img) => song_with(t, img, true, liked, ""),
        None => song_with(t, Image::default(), false, liked, ""),
    }
}

fn song_with(t: &UiTrack, img: Image, has: bool, liked: bool, why: &str) -> Song {
    Song {
        id: t.id.clone().into(),
        title: t.name.clone().into(),
        artists: artists(t).into(),
        album: t.album.clone().into(),
        duration: duration(t.duration_ms),
        cover: img,
        has_cover: has,
        tint: tint(&t.album_or_id()),
        initial: initial(&t.name),
        liked,
        why: why.into(),
    }
}

pub fn now_playing(t: Option<&UiTrack>, covers: &mut Covers, source: &str, liked: bool, why: &str, playing: bool, position_ms: u32) -> NowPlaying {
    let Some(t) = t else { return NowPlaying::default() };
    let (img, has) = match t.cover_url.as_deref().and_then(|u| covers.get_big(u)) {
        Some(img) => (img, true),
        None => (Image::default(), false),
    };
    NowPlaying {
        has_song: true,
        title: t.name.clone().into(),
        artists: artists(t).into(),
        album: t.album.clone().into(),
        source: source.to_uppercase().into(),
        cover: img,
        has_cover: has,
        tint: tint(&t.album_or_id()),
        initial: initial(&t.name),
        liked,
        why: why.into(),
        playing,
        position_ms: position_ms as i32,
        duration_ms: t.duration_ms as i32,
        live: false,
        glow: t.cover_url.as_deref().and_then(|u| covers.color(u)).map(|(r, g, b)| Color::from_rgb_u8(r, g, b)).unwrap_or_else(|| tint(&t.album_or_id())),
    }
}

/// A world radio station in the player (`liked` = saved to your stations).
pub fn station_now(st: &Station, covers: &mut Covers, playing: bool, buffering: bool, liked: bool) -> NowPlaying {
    let (img, has) = match st.favicon.as_deref().and_then(|u| covers.get_big(u)) {
        Some(img) => (img, true),
        None => (Image::default(), false),
    };
    let sub: Vec<&str> = std::iter::once(st.country.as_str()).chain(st.tags.iter().take(3).map(|t| t.as_str())).filter(|s| !s.is_empty()).collect();
    NowPlaying {
        has_song: true,
        title: st.name.clone().into(),
        artists: if sub.is_empty() { "Internet radio".into() } else { sub.join(" · ").into() },
        album: SharedString::default(),
        source: (if !playing { "RADIO PAUSED" } else if buffering { "TUNING IN…" } else { "LIVE RADIO" }).into(),
        cover: img,
        has_cover: has,
        tint: tint(&st.id),
        initial: initial(&st.name),
        liked,
        why: SharedString::default(),
        playing,
        position_ms: 0,
        duration_ms: 0,
        live: true,
        glow: st.favicon.as_deref().and_then(|u| covers.color(u)).map(|(r, g, b)| Color::from_rgb_u8(r, g, b)).unwrap_or_else(|| tint(&st.id)),
    }
}

trait AlbumOrId {
    fn album_or_id(&self) -> String;
}
impl AlbumOrId for UiTrack {
    fn album_or_id(&self) -> String {
        if self.album.is_empty() { self.id.clone() } else { self.album.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_like_a_clock() {
        assert_eq!(duration(61_000).as_str(), "1:01");
        assert_eq!(duration(3_599_000).as_str(), "59:59");
    }

    #[test]
    fn same_id_same_colour() {
        assert_eq!(tint("abc"), tint("abc"));
        assert_eq!(initial("  the band").as_str(), "T");
    }
}
