//! The interface every audio backend implements, so the rest of the app does
//! not care how sound is actually produced. Which backends exist and their
//! trade-offs are explained in docs/PLAYBACK.md.
//!
//! Rule for all backends: audio is only ever played, never written to disk.
//! Pull requests that add saving/exporting audio will be rejected.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlaybackError {
    #[error("not logged in to Spotify")]
    NotLoggedIn,
    #[error("Spotify Premium is required")]
    NotPremium,
    #[error("backend error: {0}")]
    Backend(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// Simple volume crossfade between songs.
    Crossfade,
    /// Changing tempo of a song to line up beats (needs direct audio access).
    TempoMatch,
}

pub trait PlaybackBackend {
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> &[Capability];
    fn play(&mut self, track_id: &str) -> Result<(), PlaybackError>;
    fn pause(&mut self) -> Result<(), PlaybackError>;
    fn resume(&mut self) -> Result<(), PlaybackError>;
    fn seek(&mut self, position_ms: u32) -> Result<(), PlaybackError>;
    /// 0.0 ..= 1.0
    fn set_volume(&mut self, volume: f32) -> Result<(), PlaybackError>;
}
