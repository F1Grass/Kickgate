//! Kickgate core: everything that does not depend on the UI or the operating system.
//!
//! - [`model`]     shared data types (tracks, artists, audio features)
//! - [`account`]   Premium-only check
//! - [`ai_filter`] blocks AI-generated songs (community blocklist + heuristics)
//! - [`dj`]        orders a playlist and plans DJ-style transitions
//! - [`recommend`] Kickgate's own recommendation algorithm (first version)
//! - [`home`]      "Made for you" mixes for the home page
//! - [`radio`]     "more songs like this one" from style signals
//! - [`taste`]     what Kickgate learns from how you listen (finish, skip, like)
//! - [`shuffle`]   true shuffle (every song once, truly random)
//! - [`stats`]     your listening stats, any time
//! - [`setup`]     first-run setup: checks the Spotify Client ID the user pastes
//! - [`playback`]  the interface every audio backend must implement

pub mod account;
pub mod ai_filter;
pub mod dj;
pub mod home;
pub mod model;
pub mod playback;
pub mod radio;
pub mod recommend;
pub mod setup;
pub mod shuffle;
pub mod stats;
pub mod taste;
