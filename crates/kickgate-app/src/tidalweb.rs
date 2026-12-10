//! Tidal's own web player (listen.tidal.com) in a hidden WebView2, for Tidal
//! keys that may not stream songs to Kickgate directly (official
//! developer.tidal.com keys get only 30-second previews). Same idea as
//! Spotify's hidden player: the sound is Tidal's, protected songs are unlocked
//! by the browser's licensed Widevine module, Kickgate never touches the audio.
//! So no DJ Mix with songs played this way.
//!
//! The first time, you log in to Tidal in this view: it then shows as a small
//! window inside Kickgate and hides again once you are in.
//! Commands go in with `KGT.cmd({...})` (tidalweb.js); reports come back as [`Event`]s.

use serde::Deserialize;

#[derive(Deserialize, Debug)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Event {
    /// the page (Tidal or its login page) started
    Loaded { host: String },
    /// on Tidal's player page (tidal.com, formerly listen.tidal.com): logged in or not
    Page { logged_in: bool },
    State { id: String, paused: bool, position_ms: u32, quality: String, bit_depth: u32, sample_rate: u32 },
    Error { message: String },
    Log { message: String },
}

#[cfg(windows)]
mod imp {
    use super::Event;
    use wry::dpi::{LogicalPosition, LogicalSize};
    use wry::{http, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

    const SCRIPT: &str = include_str!("tidalweb.js");
    /// Same switches as Spotify's hidden player (see webplayer.rs), minus the
    /// ones that would break Tidal's site.
    const ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
        --autoplay-policy=no-user-gesture-required --disable-extensions";

    /// Out of sight but desktop-sized, so Tidal shows its desktop page (its
    /// buttons are what Kickgate presses) and keeps running at full speed.
    fn hidden() -> Rect {
        Rect { position: LogicalPosition::new(-4000, -4000).into(), size: LogicalSize::new(1280, 800).into() }
    }

    pub struct TidalWeb {
        view: WebView,
        _context: WebContext,
    }

    impl TidalWeb {
        pub fn new(window: &slint::Window, data_dir: std::path::PathBuf, on_event: impl Fn(Event) + 'static) -> Result<TidalWeb, String> {
            let profile = dirs::data_local_dir().map(|d| d.join("app.kickgate.desktop")).unwrap_or(data_dir).join("tidal-player");
            let handle = window.window_handle();
            {
                use wry::raw_window_handle::HasWindowHandle;
                handle.window_handle().map_err(|e| format!("window not ready: {e}"))?;
            }
            let mut context = WebContext::new(Some(profile));
            let view = WebViewBuilder::new_with_web_context(&mut context)
                .with_autoplay(true)
                .with_additional_browser_args(ARGS)
                .with_browser_accelerator_keys(false)
                .with_initialization_script(SCRIPT)
                .with_url("https://listen.tidal.com/")
                .with_bounds(hidden())
                .with_focused(false)
                .with_ipc_handler(move |req: http::Request<String>| match serde_json::from_str::<Event>(req.body()) {
                    Ok(ev) => on_event(ev),
                    Err(e) => eprintln!("[tidal web] bad message {e}: {}", req.body()),
                })
                .build_as_child(&handle)
                .map_err(|e| e.to_string())?;
            Ok(TidalWeb { view, _context: context })
        }

        pub fn cmd(&self, json: serde_json::Value) {
            if json.get("type").and_then(|t| t.as_str()) != Some("volume") {
                eprintln!("[tidal web] cmd {json}");
            }
            if let Err(e) = self.view.evaluate_script(&format!("window.KGT && KGT.cmd({json})")) {
                eprintln!("[tidal web] {e}");
            }
        }

        /// Shows the page as a login window (`true`) or hides it again.
        pub fn show_login(&self, show: bool) {
            let rect = if show {
                Rect { position: LogicalPosition::new(260, 60).into(), size: LogicalSize::new(520, 680).into() }
            } else {
                hidden()
            };
            if let Err(e) = self.view.set_bounds(rect) {
                eprintln!("[tidal web] {e}");
            }
            if show {
                let _ = self.view.focus();
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Event;

    /// Needs WebView2 (Windows). Elsewhere nothing plays this way.
    pub struct TidalWeb;

    impl TidalWeb {
        pub fn new(_window: &slint::Window, _data_dir: std::path::PathBuf, on_event: impl Fn(Event) + 'static) -> Result<TidalWeb, String> {
            on_event(Event::Error { message: "Tidal's web player works only on Windows for now".into() });
            Ok(TidalWeb)
        }
        pub fn cmd(&self, _json: serde_json::Value) {}
        pub fn show_login(&self, _show: bool) {}
    }
}

pub use imp::TidalWeb;
