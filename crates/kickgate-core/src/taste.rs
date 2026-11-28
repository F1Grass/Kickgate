//! What Kickgate learns from how you listen, kept on your own computer.
//!
//! Spotify only tells new apps what you played, not how you reacted. Kickgate
//! sees more: which songs you finish, which you skip after a few seconds and
//! which you like. From that it builds a [`Taste`]:
//!
//! - **artist and song affinity**: finished and liked counts for, early skips
//!   count against; old listens slowly count less (half-life 60 days)
//! - **"listened together"**: artists you enjoyed in the same listening session
//!   belong together for *you*, even if no database knows it
//! - **learned source weights**: for radio songs Kickgate remembers why each
//!   one was picked (ListenBrainz, Spotify radio, your playlists...). A tiny
//!   logistic regression learns which of those reasons lead to songs you finish
//!   and which to songs you skip, so the radio adapts to you over time
//! - **discovery**: artists you never heard get a small bonus, so the radio
//!   doesn't only replay what you already know

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::model::Track;
use crate::radio::Signals;

/// One song you listened to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayEvent {
    pub track_id: String,
    /// Artist IDs, main artist first.
    pub artists: Vec<String>,
    /// How long you actually listened.
    pub played_ms: u32,
    pub duration_ms: u32,
    /// How the song ended: "end" (played to the end), "next" (you skipped it)
    /// or "other" (you picked something else / closed the app).
    #[serde(default)]
    pub ended: String,
    /// The song is in your Liked Songs.
    #[serde(default)]
    pub liked: bool,
    /// Unix time in seconds.
    pub at: u64,
    /// "radio", "mix", "playlist", "search"... For a "dislike" event (the
    /// "Not for this mix" button) it is the artist ID the mix/radio is built
    /// around: the song leaves only that one. Empty = everywhere.
    #[serde(default)]
    pub source: String,
    /// Why the radio picked this song, if it came from the radio.
    #[serde(default)]
    pub signals: Option<Signals>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Skipped early: a clear "not now / not this".
    Skip,
    /// Listened a while, then moved on: a little positive.
    Partial,
    /// Listened (nearly) to the end.
    Complete,
}

impl PlayEvent {
    pub fn outcome(&self) -> Outcome {
        let dur = self.duration_ms.max(1) as f32;
        let frac = self.played_ms as f32 / dur;
        if self.ended == "end" || frac >= 0.8 {
            Outcome::Complete
        } else if self.ended == "next" && (self.played_ms < 30_000 || frac < 0.35) {
            Outcome::Skip
        } else if self.played_ms >= 30_000 {
            Outcome::Partial
        } else {
            // picked another song after a few seconds: say nothing
            Outcome::Partial
        }
    }

    /// True if this event says nothing useful (a song you clicked away from at once
    /// without pressing Next, e.g. while browsing).
    fn is_noise(&self) -> bool {
        self.ended != "dislike" && self.ended != "next" && self.ended != "end" && self.played_ms < 10_000
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Stat {
    pos: f32,
    neg: f32,
}

impl Stat {
    /// -1 (always skipped) .. +1 (always finished/liked), pulled towards 0 while
    /// there is little evidence.
    fn affinity(&self) -> f32 {
        (self.pos - self.neg) / (self.pos + self.neg + 2.0)
    }
    fn evidence(&self) -> f32 {
        self.pos + self.neg
    }
}

/// Features the learned radio weights look at.
const N_FEATURES: usize = 7;

fn features(s: &Signals) -> [f32; N_FEATURES] {
    [
        s.lb_rank.map_or(0.0, |r| 1.0 - (r as f32 / 60.0).min(1.0) * 0.5),
        s.spotify_rank.map_or(0.0, |r| 1.0 - (r as f32 / 60.0).min(1.0) * 0.5),
        s.top_artist as u8 as f32,
        (1.0 + s.shared_playlists as f32).ln().min(2.5) / 2.5,
        s.shared_genres.min(4) as f32 / 4.0,
        s.collaborator as u8 as f32,
        s.same_artist as u8 as f32,
    ]
}

/// Everything Kickgate learned about your taste. Build it with [`Taste::learn`].
#[derive(Debug, Default)]
pub struct Taste {
    artists: HashMap<String, Stat>,
    tracks: HashMap<String, Stat>,
    /// artist pair (sorted) -> how often you enjoyed both in one session
    together: HashMap<(String, String), f32>,
    /// learned correction per radio feature; empty until there is enough data
    weights: Option<[f32; N_FEATURES]>,
    plays: usize,
    /// (mix artist, song) pairs you removed; mix artist "" = everywhere
    disliked: HashSet<(String, String)>,
}

/// Listens older than this many days count half as much.
const HALF_LIFE_DAYS: f32 = 60.0;
/// A pause longer than this starts a new listening session.
const SESSION_GAP_S: u64 = 30 * 60;
/// Removing a song from this many mixes/radios hides it everywhere...
const HIDE_AFTER: u32 = 3;
/// ...for 30 days.
const HIDE_FOR_S: u64 = 30 * 86_400;
/// Labelled radio plays needed before the learned weights are used.
const MIN_TRAINING: usize = 12;

impl Taste {
    /// Learns from your listening history. `now` is the current Unix time in seconds.
    pub fn learn(events: &[PlayEvent], now: u64) -> Taste {
        let mut t = Taste::default();
        let mut sorted: Vec<&PlayEvent> = events.iter().filter(|e| !e.is_noise()).collect();
        sorted.sort_by_key(|e| e.at);

        let decay = |at: u64| {
            let days = now.saturating_sub(at) as f32 / 86_400.0;
            0.5f32.powf(days / HALF_LIFE_DAYS)
        };

        // "Not for this mix": the song leaves that mix/radio, and everywhere else
        // it simply comes up less often (a soft "no" that fades with time)
        let mut times: HashMap<&str, (u32, u64)> = HashMap::new();
        for e in sorted.iter().filter(|e| e.ended == "dislike") {
            t.disliked.insert((e.source.clone(), e.track_id.clone()));
            t.tracks.entry(e.track_id.clone()).or_default().neg += 1.5 * decay(e.at);
            let n = times.entry(&e.track_id).or_default();
            n.0 += 1;
            n.1 = n.1.max(e.at);
        }
        // removed again and again: gone everywhere for a month, then it gets another chance
        for (id, (n, last)) in times {
            if n >= HIDE_AFTER && now < last + HIDE_FOR_S {
                t.disliked.insert((String::new(), id.to_string()));
            }
        }
        sorted.retain(|e| e.ended != "dislike");
        t.plays = sorted.len();

        // affinity
        for e in &sorted {
            let w = decay(e.at);
            let (pos, neg) = match e.outcome() {
                Outcome::Complete => (1.0, 0.0),
                Outcome::Partial => (0.3, 0.0),
                // skipping within 10 s is a stronger "no"
                Outcome::Skip => (0.0, if e.played_ms < 10_000 { 1.3 } else { 1.0 }),
            };
            let like = if e.liked { 0.5 } else { 0.0 };
            let s = t.tracks.entry(e.track_id.clone()).or_default();
            s.pos += w * (pos + like);
            s.neg += w * neg;
            for (i, a) in e.artists.iter().enumerate() {
                // featured artists count less than the main artist
                let k = if i == 0 { 1.0 } else { 0.4 };
                let s = t.artists.entry(a.clone()).or_default();
                s.pos += w * k * (pos + like);
                s.neg += w * k * neg;
            }
        }

        // listened together: main artists you enjoyed in the same session
        let mut session: Vec<&PlayEvent> = Vec::new();
        let flush = |session: &mut Vec<&PlayEvent>, t: &mut Taste| {
            let good: Vec<&str> = session
                .iter()
                .filter(|e| e.outcome() != Outcome::Skip)
                .filter_map(|e| e.artists.first().map(String::as_str))
                .collect::<HashSet<_>>()
                .into_iter()
                .take(40)
                .collect();
            if let Some(last) = session.last() {
                let w = decay(last.at);
                for (i, a) in good.iter().enumerate() {
                    for b in &good[i + 1..] {
                        *t.together.entry(pair(a, b)).or_default() += w;
                    }
                }
            }
            session.clear();
        };
        for e in &sorted {
            if let Some(last) = session.last() {
                if e.at.saturating_sub(last.at) > SESSION_GAP_S {
                    flush(&mut session, &mut t);
                }
            }
            session.push(e);
        }
        flush(&mut session, &mut t);

        t.weights = train(&sorted, decay);
        t
    }

    /// You removed this song from the mix/radio built around `mix_artist`
    /// (or from everywhere).
    pub fn is_disliked(&self, track: &str, mix_artist: Option<&str>) -> bool {
        self.disliked.contains(&(String::new(), track.to_string()))
            || mix_artist.is_some_and(|m| self.disliked.contains(&(m.to_string(), track.to_string())))
    }

    /// How many listens it learned from.
    pub fn plays(&self) -> usize {
        self.plays
    }

    /// -1..1: how much you like this artist (0 = unknown).
    pub fn artist_affinity(&self, artist: &str) -> f32 {
        self.artists.get(artist).map_or(0.0, Stat::affinity)
    }

    /// -1..1: how much you like this exact song (0 = unknown).
    pub fn track_affinity(&self, track: &str) -> f32 {
        self.tracks.get(track).map_or(0.0, Stat::affinity)
    }

    /// 0..1: how strongly you listen to these two artists together.
    pub fn together(&self, a: &str, b: &str) -> f32 {
        if a == b {
            return 0.0;
        }
        let c = self.together.get(&pair(a, b)).copied().unwrap_or(0.0);
        c / (c + 2.0)
    }

    /// Learned extra score for a radio song picked for these reasons (0 until
    /// Kickgate has seen enough radio plays).
    pub fn learned(&self, s: &Signals) -> f32 {
        let Some(w) = self.weights else { return 0.0 };
        let x = features(s);
        (0..N_FEATURES).map(|i| w[i] * x[i]).sum::<f32>() * 2.5
    }

    /// Personal extra score for a candidate song, added to its match score.
    /// `seed_artist`: the artist the radio/mix is built around.
    pub fn boost(&self, track: &Track, seed_artist: Option<&str>) -> f32 {
        let main = track.artists.first().map(|a| a.id.as_str()).unwrap_or("");
        let artist = self.artist_affinity(main);
        let song = self.track_affinity(&track.id);
        let mut v = 3.0 * artist + 2.5 * song;
        // a song you keep skipping should go, however well it matches
        if self.tracks.get(&track.id).is_some_and(|s| s.neg >= 2.0 && s.neg > s.pos) {
            v -= 3.0;
        }
        if let Some(seed) = seed_artist {
            v += 3.0 * track.artists.iter().map(|a| self.together(seed, &a.id)).fold(0.0, f32::max);
        }
        // discovery: a small bonus for artists you never (or barely) heard
        let seen = self.artists.get(main).map_or(0.0, Stat::evidence);
        v += 0.8 / (1.0 + seen).sqrt() - 0.2;
        v
    }
}

fn pair(a: &str, b: &str) -> (String, String) {
    if a < b { (a.into(), b.into()) } else { (b.into(), a.into()) }
}

/// Logistic regression on radio plays: finished (1) vs skipped (0).
/// Returns per-feature weights centred on the average, or None with too little data.
fn train(events: &[&PlayEvent], decay: impl Fn(u64) -> f32) -> Option<[f32; N_FEATURES]> {
    let data: Vec<([f32; N_FEATURES], f32, f32)> = events
        .iter()
        .filter_map(|e| {
            let s = e.signals.as_ref()?;
            let y = match e.outcome() {
                Outcome::Complete => 1.0,
                Outcome::Skip => 0.0,
                Outcome::Partial => return None,
            };
            Some((features(s), y, decay(e.at).max(0.1)))
        })
        .collect();
    if data.len() < MIN_TRAINING {
        return None;
    }
    let mut w = [0.0f32; N_FEATURES];
    let mut bias = 0.0f32;
    let lr = 0.3;
    let l2 = 0.02; // keeps weights small: the hand-made score stays the base
    for _ in 0..200 {
        let mut gw = [0.0f32; N_FEATURES];
        let mut gb = 0.0;
        let mut total = 0.0;
        for (x, y, k) in &data {
            let z = bias + (0..N_FEATURES).map(|i| w[i] * x[i]).sum::<f32>();
            let p = 1.0 / (1.0 + (-z).exp());
            let err = (p - y) * k;
            for i in 0..N_FEATURES {
                gw[i] += err * x[i];
            }
            gb += err;
            total += k;
        }
        for i in 0..N_FEATURES {
            w[i] -= lr * (gw[i] / total + l2 * w[i]);
        }
        bias -= lr * gb / total;
    }
    Some(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Artist;

    const DAY: u64 = 86_400;

    fn ev(track: &str, artist: &str, played_s: u32, ended: &str, at: u64) -> PlayEvent {
        PlayEvent {
            track_id: track.into(),
            artists: vec![artist.into()],
            played_ms: played_s * 1000,
            duration_ms: 200_000,
            ended: ended.into(),
            liked: false,
            at,
            source: "radio".into(),
            signals: None,
        }
    }

    fn track(id: &str, artist: &str) -> Track {
        Track { id: id.into(), name: id.into(), artists: vec![Artist { id: artist.into(), name: artist.into() }], duration_ms: 1, features: None }
    }

    #[test]
    fn outcomes() {
        assert_eq!(ev("a", "x", 5, "next", 0).outcome(), Outcome::Skip);
        assert_eq!(ev("a", "x", 190, "next", 0).outcome(), Outcome::Complete);
        assert_eq!(ev("a", "x", 50, "end", 0).outcome(), Outcome::Complete);
        assert_eq!(ev("a", "x", 90, "next", 0).outcome(), Outcome::Partial);
    }

    #[test]
    fn finished_artists_rise_and_skipped_ones_fall() {
        let now = 100 * DAY;
        let events = vec![
            ev("a1", "loved", 200, "end", now - 100),
            ev("a2", "loved", 200, "end", now - 90),
            ev("b1", "meh", 4, "next", now - 80),
            ev("b2", "meh", 6, "next", now - 70),
        ];
        let t = Taste::learn(&events, now);
        assert!(t.artist_affinity("loved") > 0.3);
        assert!(t.artist_affinity("meh") < -0.3);
        assert_eq!(t.artist_affinity("unknown"), 0.0);
        assert!(t.boost(&track("new", "loved"), None) > t.boost(&track("new2", "unknown"), None));
        assert!(t.boost(&track("new2", "unknown"), None) > t.boost(&track("new3", "meh"), None));
    }

    #[test]
    fn old_listens_count_less() {
        let now = 400 * DAY;
        let old = Taste::learn(&[ev("a", "x", 200, "end", now - 300 * DAY)], now);
        let new = Taste::learn(&[ev("a", "x", 200, "end", now)], now);
        assert!(new.artist_affinity("x") > old.artist_affinity("x"));
    }

    #[test]
    fn artists_enjoyed_in_one_session_belong_together() {
        let now = 10 * DAY;
        let events = vec![
            ev("1", "a", 200, "end", now - 600),
            ev("2", "b", 200, "end", now - 400),
            // hours later, another session
            ev("3", "c", 200, "end", now + 4 * 3600),
        ];
        let t = Taste::learn(&events, now);
        assert!(t.together("a", "b") > 0.0);
        assert_eq!(t.together("a", "c"), 0.0);
    }

    #[test]
    fn learns_which_radio_sources_work_for_you() {
        let now = 10 * DAY;
        let mut events = Vec::new();
        for i in 0..20 {
            // songs from Spotify's radio get finished, playlist-only matches skipped
            let mut good = ev(&format!("g{i}"), &format!("ga{i}"), 200, "end", now - i);
            good.signals = Some(Signals { spotify_rank: Some(3), ..Default::default() });
            let mut bad = ev(&format!("b{i}"), &format!("ba{i}"), 5, "next", now - i);
            bad.signals = Some(Signals { shared_playlists: 2, ..Default::default() });
            events.push(good);
            events.push(bad);
        }
        let t = Taste::learn(&events, now);
        let sp = Signals { spotify_rank: Some(3), ..Default::default() };
        let pl = Signals { shared_playlists: 2, ..Default::default() };
        assert!(t.learned(&sp) > 0.5, "{}", t.learned(&sp));
        assert!(t.learned(&pl) < -0.5, "{}", t.learned(&pl));
        // too little data: nothing learned
        assert_eq!(Taste::learn(&events[..4], now).learned(&sp), 0.0);
    }

    #[test]
    fn not_for_this_mix_only_leaves_that_mix() {
        let mut e = ev("a", "x", 0, "dislike", 0);
        e.source = "mixA".into();
        let t = Taste::learn(&[e], 0);
        assert!(t.is_disliked("a", Some("mixA")));
        assert!(!t.is_disliked("a", Some("mixB")));
        assert!(!t.is_disliked("a", None));
        // elsewhere it only comes up less often
        assert!(t.track_affinity("a") < 0.0);
        assert!(t.boost(&track("a", "x"), None) < t.boost(&track("b", "x"), None));
        assert_eq!(t.artist_affinity("x"), 0.0);
        assert_eq!(t.plays(), 0);
    }

    #[test]
    fn removed_three_times_hides_it_everywhere_for_30_days() {
        let mut events = Vec::new();
        for (i, mix) in ["m1", "m2", "m3"].iter().enumerate() {
            let mut e = ev("a", "x", 0, "dislike", 1000 + i as u64);
            e.source = mix.to_string();
            events.push(e);
        }
        assert!(!Taste::learn(&events[..2], 2000).is_disliked("a", None));
        assert!(Taste::learn(&events, 2000).is_disliked("a", None));
        assert!(Taste::learn(&events, 2000).is_disliked("a", Some("other")));
        assert!(!Taste::learn(&events, 1002 + 31 * DAY).is_disliked("a", None));
    }

    #[test]
    fn clicking_away_at_once_is_ignored() {
        let t = Taste::learn(&[ev("a", "x", 2, "other", 0)], 0);
        assert_eq!(t.plays(), 0);
    }
}
