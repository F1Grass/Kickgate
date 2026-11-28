//! Kickgate core: everything that does not depend on the UI or the operating system.
//!
//! - [`model`]     shared data types (tracks, artists, audio features)
//! - [`account`]   Premium-only check
//! - [`ai_filter`] blocks AI-generated songs (community blocklist + heuristics)
//! - [`dj`]        orders a playlist and plans DJ-style transitions
//! - [`recommend`] Kickgate's own recommendation algorithm (first version)
//! - [`playback`]  the interface every audio backend must implement

pub mod account;
pub mod ai_filter;
pub mod dj;
pub mod model;
pub mod playback;
pub mod recommend;
