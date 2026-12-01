//! Spotify's "slow down" rule, shared by every Spotify Web API call made from Rust.
//!
//! A personal Spotify app may only make so many requests in a short time. When it
//! makes too many, Spotify answers "429 Too Many Requests" and says in the
//! `Retry-After` header how many seconds to wait. Before this file, each part of
//! Kickgate (search, radio, Home) kept its own idea of that, so one part could keep
//! asking while another was already being told to wait, which made the wait longer.
//!
//! Now there is one clock:
//! - after a 429, every Rust call waits for exactly as long as Spotify asked;
//! - background work (radio) also leaves room for the searches you type, by
//!   stepping back when Kickgate already made many requests in the last 30 seconds.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long to wait when Spotify says 429 but gives no Retry-After.
const DEFAULT_WAIT: Duration = Duration::from_secs(30);
/// Never believe a wait longer than this (a broken header shouldn't stop Kickgate for hours).
const MAX_WAIT: Duration = Duration::from_secs(600);
/// Spotify counts requests over a rolling 30 second window.
const WINDOW: Duration = Duration::from_secs(30);
/// Background work (radio searches) stops for a moment once this many requests
/// were made in the window, so your own searches still get through.
const BACKGROUND_BUDGET: usize = 25;

struct Limit {
    paused_until: Option<Instant>,
    recent: VecDeque<Instant>,
}

static LIMIT: Mutex<Limit> = Mutex::new(Limit { paused_until: None, recent: VecDeque::new() });

fn lock() -> std::sync::MutexGuard<'static, Limit> {
    LIMIT.lock().unwrap_or_else(|e| e.into_inner())
}

/// How long Spotify still wants Kickgate to wait, if at all.
pub fn wait_left() -> Option<Duration> {
    let until = lock().paused_until?;
    until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
}

/// Whole seconds left to wait, rounded up (for messages), or 0.
pub fn secs_left() -> u64 {
    wait_left().map(|d| d.as_secs() + u64::from(d.subsec_nanos() > 0)).unwrap_or(0)
}

/// Reads Retry-After (seconds) from a 429 answer.
pub fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let secs: u64 = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()?;
    Some(Duration::from_secs(secs))
}

/// Spotify said 429: everyone waits. Returns how long.
pub fn hit(wait: Option<Duration>) -> Duration {
    let wait = wait.unwrap_or(DEFAULT_WAIT).clamp(Duration::from_secs(1), MAX_WAIT);
    let until = Instant::now() + wait;
    let mut l = lock();
    // never shorten a wait that is already running
    if l.paused_until.map_or(true, |t| t < until) {
        l.paused_until = Some(until);
    }
    eprintln!("[spotify] too many requests: waiting {} s before asking Spotify again", wait.as_secs());
    wait
}

/// Remember that a request is about to be sent.
pub fn record() {
    let now = Instant::now();
    let mut l = lock();
    while l.recent.front().is_some_and(|t| now.duration_since(*t) > WINDOW) {
        l.recent.pop_front();
    }
    l.recent.push_back(now);
}

/// May background work (radio) send a request now?
pub fn background_ok() -> bool {
    if wait_left().is_some() {
        return false;
    }
    let now = Instant::now();
    let l = lock();
    l.recent.iter().filter(|t| now.duration_since(**t) <= WINDOW).count() < BACKGROUND_BUDGET
}

/// The page hit a 429 itself (its own requests count toward the same limit).
#[tauri::command]
pub fn spotify_limit_hit(secs: Option<u64>) {
    hit(secs.map(Duration::from_secs));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_is_read_and_clamped() {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert(reqwest::header::RETRY_AFTER, "7".parse().unwrap());
        assert_eq!(retry_after(&h), Some(Duration::from_secs(7)));
        h.insert(reqwest::header::RETRY_AFTER, "soon".parse().unwrap());
        assert_eq!(retry_after(&h), None);
    }
}
