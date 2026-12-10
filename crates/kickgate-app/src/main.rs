//! Kickgate's window (Slint, all Rust). Spotify only plays inside its official
//! web player, so that alone runs in a tiny hidden WebView2 (webplayer.rs).
//! See docs/NATIVE-UI.md.
//!
//! Run it with `cargo run -p kickgate-app`. `KICKGATE_DEMO=1` fills it with
//! made-up songs (for screenshots, nothing is asked from Spotify).

// Hides the extra console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod app;
mod clock;
mod covers;
mod demo;
mod media;
mod wrapped;
mod model;
mod webplayer;

use kickgate_backend::Ctx;

/// The same folder the old web window used ("app.kickgate.desktop"), so people who
/// update keep their settings, login and what Kickgate learned.
fn data_dir() -> std::path::PathBuf {
    dirs::data_dir().unwrap_or_else(|| std::path::PathBuf::from(".")).join("app.kickgate.desktop")
}

fn main() -> Result<(), slint::PlatformError> {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("could not start the async runtime");
    let demo = std::env::var_os("KICKGATE_DEMO").is_some();
    let dir = if demo { std::env::temp_dir().join("kickgate-demo") } else { data_dir() };
    // events from the backend: the visualizer's levels (librespot's events aren't used here)
    let ctx = Ctx::new(
        dir,
        runtime.handle().clone(),
        Box::new(|name, payload| {
            if name == "viz-levels" {
                app::later(move |app| app.viz_feed(payload));
            }
        }),
    );

    // Drawn by the CPU by default: for a mostly still window it uses far less
    // memory than the GPU path (no OpenGL driver loaded). KICKGATE_GPU=1 switches
    // to the GPU renderer; SLINT_BACKEND overrides both.
    if std::env::var_os("SLINT_BACKEND").is_none() {
        let renderer = if std::env::var_os("KICKGATE_GPU").is_some() { "femtovg" } else { "software" };
        slint::BackendSelector::new().backend_name("winit".into()).renderer_name(renderer.into()).select()?;
    }

    let ui = AppWindow::new()?;
    ui.show()?;
    // the hidden Spotify player needs the window to exist, so start right after it appears
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(0), move || {
        if let Some(ui) = weak.upgrade() {
            app::start(ui, ctx, demo);
        }
    });
    let res = slint::run_event_loop();
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    res
}
