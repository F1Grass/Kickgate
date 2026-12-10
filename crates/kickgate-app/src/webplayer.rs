//! The only web part left: a tiny invisible WebView2 that runs Spotify's
//! official web player, because Spotify plays music nowhere else for new
//! accounts (librespot gets no audio keys since November 2026).
//!
//! It lives inside the native window as a 1×1 pixel child (WebView2 keeps a
//! hidden view's audio but may slow down its timers, so it stays "visible" but
//! too small to see). Rust tells it what to do with `KG.cmd({...})`; it answers
//! with messages that become [`Event`]s.

use serde::Deserialize;

/// What the player page reports.
#[derive(Deserialize, Debug)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Event {
    PageReady,
    NeedToken,
    Ready { device_id: String },
    NotReady,
    State { uri: String, paused: bool, position: u32 },
    Error { kind: String, message: String },
    Log { level: String, message: String },
    /// world radio: "playing", "buffering" or "error"
    Stream { status: String },
}

#[cfg(windows)]
mod imp {
    use super::Event;
    use std::borrow::Cow;
    use wry::dpi::{LogicalPosition, LogicalSize};
    use wry::{http, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

    /// Browser switches for the hidden player. The first two are wry's own defaults
    /// (they must be repeated when adding more); the rest keep it small:
    /// - no GPU process (it only plays sound, nothing to draw; ~80 MB)
    /// - Spotify's player iframe shares the page's process instead of a second one
    /// - one page process, no extensions
    /// Component updates must stay on: Widevine arrives that way.
    /// KICKGATE_PLAYER_ARGS replaces them all (for testing).
    const ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,IsolateOrigins,site-per-process,HardwareMediaKeyHandling,MediaSessionService \
        --autoplay-policy=no-user-gesture-required \
        --disable-gpu --disable-gpu-compositing \
        --disable-site-isolation-trials --renderer-process-limit=1 --disable-extensions";

    const PAGE: &str = include_str!("webplayer.html");

    pub struct WebPlayer {
        view: WebView,
        _context: WebContext,
    }

    /// Tells WebView2 the page is in the background, so it frees memory it can
    /// rebuild later (needs WebView2 Runtime 114+, ignored on older ones).
    fn low_memory(view: &WebView) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW};
        use windows_core::Interface;
        let res = unsafe {
            view.controller()
                .CoreWebView2()
                .and_then(|w| w.cast::<ICoreWebView2_19>())
                .and_then(|w| w.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW))
        };
        if let Err(e) = res {
            eprintln!("[player] low memory mode not available: {e}");
        }
    }

    impl WebPlayer {
        /// Creates the player page inside `window`. `on_event` runs on the UI thread.
        pub fn new(window: &slint::Window, data_dir: std::path::PathBuf, on_event: impl Fn(Event) + 'static) -> Result<WebPlayer, String> {
            // its own WebView2 profile, so the old web window can run at the same time;
            // in Local (not Roaming) AppData, like the old window's EBWebView folder
            let profile = dirs::data_local_dir().map(|d| d.join("app.kickgate.desktop")).unwrap_or(data_dir).join("native-player");
            let handle = window.window_handle();
            {
                use wry::raw_window_handle::HasWindowHandle;
                handle.window_handle().map_err(|e| format!("window not ready: {e}"))?;
            }
            let mut context = WebContext::new(Some(profile));
            let view = WebViewBuilder::new_with_web_context(&mut context)
                .with_https_scheme(true)
                .with_autoplay(true)
                .with_additional_browser_args(std::env::var("KICKGATE_PLAYER_ARGS").unwrap_or_else(|_| ARGS.to_string()))
                .with_browser_accelerator_keys(false)
                .with_default_context_menus(false)
                .with_custom_protocol("kickgate".into(), |_id, _req| {
                    http::Response::builder()
                        .header(http::header::CONTENT_TYPE, "text/html; charset=utf-8")
                        .body(Cow::Borrowed(PAGE.as_bytes()))
                        .unwrap()
                })
                .with_url("https://kickgate.localhost/player.html")
                // the hidden player must never take the keyboard from the app
                .with_focused(false)
                .with_bounds(Rect { position: LogicalPosition::new(0, 0).into(), size: LogicalSize::new(1, 1).into() })
                .with_ipc_handler(move |req: http::Request<String>| match serde_json::from_str::<Event>(req.body()) {
                    Ok(ev) => on_event(ev),
                    Err(e) => eprintln!("[player] bad message {e}: {}", req.body()),
                })
                .build_as_child(&handle)
                .map_err(|e| e.to_string())?;
            low_memory(&view);
            Ok(WebPlayer { view, _context: context })
        }

        pub fn cmd(&self, json: serde_json::Value) {
            if let Err(e) = self.view.evaluate_script(&format!("KG.cmd({json})")) {
                eprintln!("[player] {e}");
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Event;

    /// Spotify's web player needs Widevine inside WebView2, so playback is
    /// Windows-only for now. Elsewhere the window works, but nothing plays.
    pub struct WebPlayer;

    impl WebPlayer {
        pub fn new(_window: &slint::Window, _data_dir: std::path::PathBuf, on_event: impl Fn(Event) + 'static) -> Result<WebPlayer, String> {
            on_event(Event::Error { kind: "platform".into(), message: "Playback works only on Windows for now".into() });
            Ok(WebPlayer)
        }

        pub fn cmd(&self, _json: serde_json::Value) {}
    }
}

pub use imp::WebPlayer;
