//! Everything Kickgate does that is not drawing the screen: talking to Spotify,
//! the AI filter, Flow, radio, stats, saved data, the visualizer's audio.
//!
//! None of this knows which window shows it. Today two front ends use it:
//! the old web window (`src-tauri`, Tauri commands are thin wrappers around the
//! functions here) and the new native Rust window (`crates/kickgate-app`).
//! Both create one [`Ctx`] at start and pass it around.

pub mod features;
pub mod filters;
pub mod flow_build;
pub mod genres;
pub mod home_load;
pub mod library;
pub mod lastfm;
pub mod listenbrainz;
pub mod lyrics;
pub mod made_for_you;
pub mod player;
pub mod queue;
pub mod radio_build;
pub mod setup;
pub mod sp_limit;
pub mod spotify;
pub mod storage;
pub mod style_lookup;
pub mod viz;
pub mod world_radio;

/// Opens a file or web page with what the system uses for it (a picture viewer, the browser).
pub fn open_in_system(target: &str) -> Result<(), String> {
    open::that(target).map_err(|e| format!("Could not open {target}: {e}"))
}

/// An error with its causes ("error sending request" alone does not say if it was a timeout,
/// a refused connection or a TLS problem).
pub fn why(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut src = e.source();
    while let Some(s) = src {
        out.push_str(": ");
        out.push_str(&s.to_string());
        src = s.source();
    }
    out
}

use std::path::PathBuf;
use std::sync::Arc;

use kickgate_core::dj::{order_playlist, plan_transitions, Transition};
use kickgate_core::model::Track;
use serde::Serialize;

/// The community AI-artist list shipped with the app (updated online at start).
pub const BLOCKLIST: &str = include_str!("../../../blocklist/ai-artists.toml");

/// Something that wants to hear about events (song changed, visualizer levels...).
/// The web window forwards them to the page; the native window updates itself.
pub type EventSink = dyn Fn(&str, serde_json::Value) + Send + Sync;

struct Inner {
    data_dir: PathBuf,
    runtime: tokio::runtime::Handle,
    events: Box<EventSink>,
    storage: storage::Storage,
    player: player::PlayerState,
    features: features::FeatureState,
}

/// Shared state of the running app. Cheap to clone (it is one pointer).
#[derive(Clone)]
pub struct Ctx(Arc<Inner>);

impl Ctx {
    /// Loads everything saved in `data_dir` (on Windows `%APPDATA%\app.kickgate.desktop`).
    /// `runtime` runs Kickgate's background work; `events` receives events.
    pub fn new(data_dir: PathBuf, runtime: tokio::runtime::Handle, events: Box<EventSink>) -> Ctx {
        let _ = std::fs::create_dir_all(&data_dir);
        let storage = storage::Storage::load(&data_dir);
        let ctx = Ctx(Arc::new(Inner {
            data_dir,
            runtime,
            events,
            storage,
            player: player::PlayerState::default(),
            features: features::FeatureState::default(),
        }));
        filters::install(&ctx);
        ctx
    }

    /// Kept so the moved code reads like before: `app.path().app_data_dir()`.
    pub fn path(&self) -> Paths<'_> {
        Paths(self)
    }

    pub fn data_dir(&self) -> PathBuf {
        self.0.data_dir.clone()
    }

    /// Sends an event to whichever window is listening.
    pub fn emit<T: Serialize>(&self, name: &str, payload: T) -> Result<(), String> {
        let value = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        (self.0.events)(name, value);
        Ok(())
    }

    /// Runs a task in the background.
    pub fn spawn<F>(&self, task: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.0.runtime.spawn(task)
    }

    pub fn spawn_blocking<F, R>(&self, task: F) -> tokio::task::JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        self.0.runtime.spawn_blocking(task)
    }

    pub fn runtime(&self) -> &tokio::runtime::Handle {
        &self.0.runtime
    }

    pub fn storage(&self) -> &storage::Storage {
        &self.0.storage
    }

    pub fn player(&self) -> &player::PlayerState {
        &self.0.player
    }

    pub fn features(&self) -> &features::FeatureState {
        &self.0.features
    }
}

/// See [`Ctx::path`].
pub struct Paths<'a>(&'a Ctx);

impl Paths<'_> {
    pub fn app_data_dir(&self) -> Result<PathBuf, std::convert::Infallible> {
        Ok(self.0.data_dir())
    }
}

#[derive(Serialize)]
pub struct AppInfo {
    pub version: &'static str,
    pub blocked_artists: usize,
}

pub fn app_info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        blocked_artists: filters::ai_filter(Vec::new()).blocklist.len(),
    }
}

#[derive(Serialize)]
pub struct BlockedArtist {
    pub id: String,
    pub name: String,
    pub evidence: String,
}

/// The community AI blocklist, used to hide songs and to list it in Settings.
pub fn blocklist() -> Vec<BlockedArtist> {
    filters::ai_filter(Vec::new())
        .blocklist
        .confirmed()
        .into_iter()
        .map(|e| BlockedArtist { id: e.id, name: e.name, evidence: e.evidence })
        .collect()
}

/// Orders radio candidates (see kickgate-core/src/radio.rs). Returns track IDs.
pub fn radio_plan(
    ctx: &Ctx,
    candidates: Vec<kickgate_core::radio::Candidate>,
    exclude: Vec<String>,
    allowlist: Vec<String>,
    seed_artist: Option<String>,
    limit: usize,
) -> Vec<String> {
    let filter = filters::ai_filter(allowlist);
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    // small random nudge per song, so every radio is a bit different
    let jitter = |id: &str| {
        let mut h = seed ^ 0x9E37_79B9_7F4A_7C15;
        for b in id.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01B3);
        }
        (h % 1000) as f32 / 1000.0
    };
    let taste = ctx.storage().taste();
    kickgate_core::radio::plan(candidates, &exclude.into_iter().collect(), &filter, &taste, seed_artist.as_deref(), jitter, limit)
}

#[derive(Serialize)]
pub struct MixPlan {
    /// Track IDs in mix order.
    pub order: Vec<String>,
    pub transitions: Vec<Transition>,
}

/// Orders a playlist DJ-style and plans the blends.
pub fn plan_mix(tracks: Vec<Track>) -> MixPlan {
    let ordered = order_playlist(&tracks);
    MixPlan {
        order: ordered.iter().map(|t| t.id.clone()).collect(),
        transitions: plan_transitions(&ordered),
    }
}
