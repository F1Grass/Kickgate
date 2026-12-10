//! Media keys, Windows' media overlay and shortcuts that work in any app.
//!
//! - The play/pause, next and previous keys on the keyboard (and on headphones)
//!   reach Kickgate through Windows' "System Media Transport Controls". The same
//!   thing shows the song, artist and cover in Windows' volume overlay.
//! - Global shortcuts (Ctrl+Alt+Space and friends) work while another app is in
//!   front. They can be turned off in Settings > Playback.
//!
//! Everything here only passes a [`Key`] on to the window; what a key does is
//! decided in app.rs, exactly like a click on the player's buttons.

#![cfg_attr(not(windows), allow(dead_code))]

/// What a media key or shortcut asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Toggle,
    Play,
    Pause,
    Next,
    Prev,
    VolumeUp,
    VolumeDown,
    Mini,
}

/// The song shown in Windows' media overlay.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: String,
    pub duration_ms: u32,
}

/// The shortcuts and what they do (also listed in Settings).
pub const SHORTCUTS: &[(&str, Key)] = &[
    ("Ctrl+Alt+Space", Key::Toggle),
    ("Ctrl+Alt+Right", Key::Next),
    ("Ctrl+Alt+Left", Key::Prev),
    ("Ctrl+Alt+Up", Key::VolumeUp),
    ("Ctrl+Alt+Down", Key::VolumeDown),
    ("Ctrl+Alt+M", Key::Mini),
];

#[cfg(windows)]
mod imp {
    use super::{Key, Shown, SHORTCUTS};
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
    use std::time::Duration;

    pub struct Media {
        controls: Option<MediaControls>,
        hotkeys: Option<GlobalHotKeyManager>,
        registered: Vec<HotKey>,
        on_key: std::sync::Arc<dyn Fn(Key) + Send + Sync>,
        shown: Option<Shown>,
        playing: Option<bool>,
    }

    fn hotkey(text: &str) -> HotKey {
        let code = match text.rsplit('+').next().unwrap_or("") {
            "Space" => Code::Space,
            "Right" => Code::ArrowRight,
            "Left" => Code::ArrowLeft,
            "Up" => Code::ArrowUp,
            "Down" => Code::ArrowDown,
            _ => Code::KeyM,
        };
        HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), code)
    }

    impl Media {
        /// `on_key` may run on any thread.
        pub fn new(window: &slint::Window, on_key: impl Fn(Key) + Send + Sync + 'static) -> Media {
            let on_key: std::sync::Arc<dyn Fn(Key) + Send + Sync> = std::sync::Arc::new(on_key);
            let mut media = Media { controls: None, hotkeys: None, registered: Vec::new(), on_key, shown: None, playing: None };
            media.controls = media_controls(window, media.on_key.clone());
            media
        }

        /// True once the media keys are hooked to the window.
        pub fn has_controls(&self) -> bool {
            self.controls.is_some()
        }

        /// Right after start the window may have no Windows handle yet: try again.
        pub fn retry_controls(&mut self, window: &slint::Window) -> bool {
            if self.controls.is_none() {
                self.controls = media_controls(window, self.on_key.clone());
                self.shown = None;
                self.playing = None;
            }
            self.controls.is_some()
        }

        /// Turns the global shortcuts on or off. A shortcut another app already
        /// uses is skipped (and noted in the log), the others still work.
        pub fn set_hotkeys(&mut self, on: bool) {
            if !on {
                if let Some(m) = &self.hotkeys {
                    let _ = m.unregister_all(&self.registered);
                }
                self.registered.clear();
                self.hotkeys = None;
                return;
            }
            if self.hotkeys.is_some() {
                return;
            }
            let manager = match GlobalHotKeyManager::new() {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("[keys] shortcuts not available: {e}");
                    return;
                }
            };
            let mut ids = Vec::new();
            for (text, key) in SHORTCUTS {
                let hk = hotkey(text);
                match manager.register(hk) {
                    Ok(()) => {
                        self.registered.push(hk);
                        ids.push((hk.id(), *key));
                    }
                    Err(e) => eprintln!("[keys] {text} is used by another app: {e}"),
                }
            }
            let on_key = self.on_key.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
                if ev.state() != HotKeyState::Pressed {
                    return;
                }
                if let Some((_, key)) = ids.iter().find(|(id, _)| *id == ev.id()) {
                    on_key(*key);
                }
            }));
            self.hotkeys = Some(manager);
        }

        /// Shows the song in Windows' media overlay (only when something changed).
        pub fn show(&mut self, song: Option<Shown>, playing: bool, position_ms: u32) {
            let Some(c) = self.controls.as_mut() else { return };
            if song != self.shown {
                let res = match &song {
                    Some(s) => c.set_metadata(MediaMetadata {
                        title: Some(&s.title),
                        artist: Some(&s.artist),
                        album: Some(&s.album),
                        cover_url: if s.cover_url.is_empty() { None } else { Some(&s.cover_url) },
                        duration: Some(Duration::from_millis(s.duration_ms as u64)),
                    }),
                    None => c.set_metadata(MediaMetadata::default()),
                };
                if let Err(e) = res {
                    eprintln!("[keys] media overlay: {e:?}");
                }
                self.shown = song.clone();
                self.playing = None;
            }
            if self.playing != Some(playing) {
                let progress = Some(MediaPosition(Duration::from_millis(position_ms as u64)));
                let state = if song.is_none() {
                    MediaPlayback::Stopped
                } else if playing {
                    MediaPlayback::Playing { progress }
                } else {
                    MediaPlayback::Paused { progress }
                };
                let _ = c.set_playback(state);
                self.playing = Some(playing);
            }
        }
    }

    fn media_controls(window: &slint::Window, on_key: std::sync::Arc<dyn Fn(Key) + Send + Sync>) -> Option<MediaControls> {
        use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let handle = window.window_handle();
        let hwnd = match handle.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as *mut std::ffi::c_void,
            _ => {
                eprintln!("[keys] no window handle for the media keys");
                return None;
            }
        };
        let config = PlatformConfig { display_name: "Kickgate", dbus_name: "kickgate", hwnd: Some(hwnd) };
        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[keys] media keys not available: {e:?}");
                return None;
            }
        };
        let res = controls.attach(move |ev: MediaControlEvent| {
            let key = match ev {
                MediaControlEvent::Play => Key::Play,
                MediaControlEvent::Pause | MediaControlEvent::Stop => Key::Pause,
                MediaControlEvent::Toggle => Key::Toggle,
                MediaControlEvent::Next => Key::Next,
                MediaControlEvent::Previous => Key::Prev,
                _ => return,
            };
            on_key(key);
        });
        if let Err(e) = res {
            eprintln!("[keys] media keys not available: {e:?}");
            return None;
        }
        Some(controls)
    }
}

/// Elsewhere (the Linux demo used for screenshots) there are no media keys yet.
#[cfg(not(windows))]
mod imp {
    use super::{Key, Shown};

    pub struct Media;

    impl Media {
        pub fn new(_window: &slint::Window, _on_key: impl Fn(Key) + Send + Sync + 'static) -> Media {
            Media
        }
        pub fn set_hotkeys(&mut self, _on: bool) {}
        pub fn has_controls(&self) -> bool {
            true
        }
        pub fn retry_controls(&mut self, _window: &slint::Window) -> bool {
            true
        }
        pub fn show(&mut self, _song: Option<Shown>, _playing: bool, _position_ms: u32) {}
    }
}

pub use imp::Media;
