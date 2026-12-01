//! Your listening stats, any day of the year (no waiting for "Wrapped").
//!
//! Built only from what Kickgate saw you listen to (`listening.json`, see
//! [`crate::taste::PlayEvent`]): minutes, top songs and artists, when you
//! listen, how often you skip, your listening streak.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::taste::PlayEvent;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Top {
    pub id: String,
    pub plays: u32,
    pub minutes: u32,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Stats {
    /// Minutes listened.
    pub minutes: u32,
    /// Songs started (anything listened to for at least 5 seconds).
    pub plays: u32,
    /// Songs skipped in the first 30 seconds.
    pub skips: u32,
    /// Songs played to the end.
    pub finished: u32,
    pub songs: u32,
    pub artists: u32,
    pub top_tracks: Vec<Top>,
    pub top_artists: Vec<Top>,
    /// Minutes per hour of the day (0..24, UTC offset applied).
    pub by_hour: Vec<u32>,
    /// Minutes per weekday, Monday first.
    pub by_weekday: Vec<u32>,
    /// Days in a row (ending today or yesterday) with at least one song.
    pub streak_days: u32,
    /// Most days in a row ever, in this period.
    pub best_streak_days: u32,
    /// Unix time of the first listen in this period.
    pub since: u64,
}

/// `days` = how far back (None = everything). `utc_offset_min` = the user's
/// time zone, so "listening by hour" matches their clock.
pub fn compute(
    events: &[PlayEvent],
    now: u64,
    days: Option<u32>,
    utc_offset_min: i32,
    top_n: usize,
) -> Stats {
    let from = days
        .map(|d| now.saturating_sub(d as u64 * 86_400))
        .unwrap_or(0);
    let mut s = Stats {
        by_hour: vec![0; 24],
        by_weekday: vec![0; 7],
        ..Default::default()
    };
    let mut tracks: HashMap<&str, Top> = HashMap::new();
    let mut artists: HashMap<&str, Top> = HashMap::new();
    let mut day_set: HashSet<i64> = HashSet::new();
    let mut ms_total: u64 = 0;
    for e in events
        .iter()
        .filter(|e| e.at >= from && e.ended != "dislike" && e.played_ms >= 5_000)
    {
        let min = (e.played_ms as f64 / 60_000.0).round() as u32;
        ms_total += e.played_ms as u64;
        s.plays += 1;
        if e.ended == "end" {
            s.finished += 1;
        } else if e.played_ms < 30_000 {
            s.skips += 1;
        }
        if s.since == 0 || e.at < s.since {
            s.since = e.at;
        }
        let t = tracks.entry(&e.track_id).or_insert_with(|| Top {
            id: e.track_id.clone(),
            plays: 0,
            minutes: 0,
        });
        t.plays += 1;
        t.minutes += min;
        for a in e.artists.iter().take(1) {
            let t = artists.entry(a).or_insert_with(|| Top {
                id: a.clone(),
                plays: 0,
                minutes: 0,
            });
            t.plays += 1;
            t.minutes += min;
        }
        let local = e.at as i64 + utc_offset_min as i64 * 60;
        let day = local.div_euclid(86_400);
        day_set.insert(day);
        s.by_hour[(local.rem_euclid(86_400) / 3600) as usize] += min;
        // 1970-01-01 was a Thursday (index 3 when Monday = 0)
        s.by_weekday[((day + 3).rem_euclid(7)) as usize] += min;
    }
    s.minutes = (ms_total / 60_000) as u32;
    s.songs = tracks.len() as u32;
    s.artists = artists.len() as u32;
    let rank = |m: HashMap<&str, Top>| {
        let mut v: Vec<Top> = m.into_values().collect();
        v.sort_by(|a, b| {
            b.plays
                .cmp(&a.plays)
                .then(b.minutes.cmp(&a.minutes))
                .then(a.id.cmp(&b.id))
        });
        v.truncate(top_n);
        v
    };
    s.top_tracks = rank(tracks);
    s.top_artists = rank(artists);

    let mut days_sorted: Vec<i64> = day_set.into_iter().collect();
    days_sorted.sort_unstable();
    let mut run = 0;
    let mut prev = i64::MIN;
    for &d in &days_sorted {
        run = if d == prev + 1 { run + 1 } else { 1 };
        s.best_streak_days = s.best_streak_days.max(run);
        prev = d;
    }
    let today = (now as i64 + utc_offset_min as i64 * 60).div_euclid(86_400);
    if let Some(&last) = days_sorted.last() {
        if last >= today - 1 {
            s.streak_days = run;
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(track: &str, artist: &str, played_s: u32, ended: &str, at: u64) -> PlayEvent {
        PlayEvent {
            track_id: track.into(),
            artists: vec![artist.into()],
            played_ms: played_s * 1000,
            duration_ms: 200_000,
            ended: ended.into(),
            liked: false,
            at,
            source: String::new(),
            signals: None,
        }
    }

    const DAY: u64 = 86_400;

    #[test]
    fn counts_and_tops() {
        let now = 100 * DAY;
        let events = vec![
            ev("a", "x", 200, "end", now - 3 * DAY),
            ev("a", "x", 200, "end", now - 2 * DAY),
            ev("b", "y", 10, "next", now - DAY),
            ev("c", "y", 120, "other", now - 10),
            ev("old", "z", 200, "end", now - 60 * DAY),
            ev("d", "x", 0, "dislike", now),
        ];
        let s = compute(&events, now, Some(30), 0, 10);
        assert_eq!(s.plays, 4);
        assert_eq!(s.skips, 1);
        assert_eq!(s.finished, 2);
        assert_eq!(s.top_tracks[0].id, "a");
        assert_eq!(s.top_artists[0].id, "x");
        assert_eq!(s.artists, 2);
        assert_eq!(s.streak_days, 3);
        let all = compute(&events, now, None, 0, 10);
        assert_eq!(all.plays, 5);
        assert_eq!(all.best_streak_days, 3);
    }

    #[test]
    fn broken_streak() {
        let now = 100 * DAY;
        let events = vec![
            ev("a", "x", 100, "end", now - 5 * DAY),
            ev("a", "x", 100, "end", now - 4 * DAY),
        ];
        let s = compute(&events, now, None, 0, 5);
        assert_eq!(s.streak_days, 0);
        assert_eq!(s.best_streak_days, 2);
    }
}
