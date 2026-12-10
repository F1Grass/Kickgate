//! Mini player window, media keys and global shortcuts.
//! The buttons and keys do exactly what the main player's buttons do.

use super::*;
use crate::media::{Key, Media, Shown};
use crate::MiniWindow;

impl App {
    /// Starts listening to media keys (and shortcuts, if they are on).
    pub(super) fn media_start(&mut self, hotkeys: bool) {
        let mut media = Media::new(self.ui.window(), |key| later(move |app| app.media_key(key)));
        media.set_hotkeys(hotkeys);
        let ok = media.has_controls();
        self.media = Some(media);
        if !ok {
            self.retry_media(0);
        }
    }

    /// The window gets its Windows handle a moment after start (like the hidden
    /// player), so hook the media keys again every half second for 15 seconds.
    fn retry_media(&mut self, attempt: u32) {
        let window = self.ui.window();
        let Some(media) = self.media.as_mut() else { return };
        if media.retry_controls(window) {
            eprintln!("[keys] media keys ready (attempt {})", attempt + 2);
        } else if attempt < 30 {
            slint::Timer::single_shot(std::time::Duration::from_millis(500), move || {
                super::with_app(move |app| app.retry_media(attempt + 1))
            });
        }
    }

    pub(super) fn set_hotkeys(&mut self, on: bool) {
        if let Some(m) = self.media.as_mut() {
            m.set_hotkeys(on);
        }
    }

    fn media_key(&mut self, key: Key) {
        match key {
            Key::Toggle => self.ui.invoke_toggle(),
            Key::Play if !self.now_playing() => self.ui.invoke_toggle(),
            Key::Pause if self.now_playing() => self.ui.invoke_toggle(),
            Key::Play | Key::Pause => {}
            Key::Next => self.ui.invoke_next(),
            Key::Prev => self.ui.invoke_prev(),
            Key::VolumeUp | Key::VolumeDown => {
                let step = if key == Key::VolumeUp { 0.05 } else { -0.05 };
                let v = (self.ui.get_volume() + step).clamp(0.0, 1.0);
                self.ui.set_volume(v);
                self.ui.invoke_volume_changed(v);
                self.toast(&format!("Volume {}%", (v * 100.0).round()));
            }
            Key::Mini => {
                if self.mini.as_ref().is_some_and(|m| m.window().is_visible()) {
                    self.close_mini();
                } else {
                    self.open_mini();
                }
            }
        }
    }

    fn now_playing(&self) -> bool {
        if self.world.station.is_some() {
            self.world.playing
        } else {
            self.queue.playing
        }
    }

    /// Shows the small always-on-top window and tucks the big one away
    /// (minimized, not closed: the hidden Spotify player lives in it).
    pub(super) fn open_mini(&mut self) {
        if self.mini.is_none() {
            let Ok(mini) = MiniWindow::new() else { return self.toast("Could not open the mini player") };
            let main = self.ui.as_weak();
            let call = move |f: fn(&AppWindow)| {
                let main = main.clone();
                move || {
                    if let Some(ui) = main.upgrade() {
                        f(&ui)
                    }
                }
            };
            mini.on_toggle(call(|ui| ui.invoke_toggle()));
            mini.on_next(call(|ui| ui.invoke_next()));
            mini.on_prev(call(|ui| ui.invoke_prev()));
            mini.on_like(call(|ui| ui.invoke_like_current()));
            let main = self.ui.as_weak();
            mini.on_seek(move |ms| {
                if let Some(ui) = main.upgrade() {
                    ui.invoke_seek(ms)
                }
            });
            mini.on_back(|| with_app(|app| app.close_mini()));
            // the window's own × also brings the big window back
            mini.window().on_close_requested(|| {
                with_app(|app| app.close_mini());
                slint::CloseRequestResponse::HideWindow
            });
            self.mini = Some(mini);
        }
        self.refresh_now();
        if let Some(m) = &self.mini {
            if let Err(e) = m.show() {
                return self.toast(&format!("Could not open the mini player: {e}"));
            }
        }
        self.ui.window().set_minimized(true);
    }

    pub(super) fn close_mini(&mut self) {
        if let Some(m) = &self.mini {
            let _ = m.hide();
        }
        self.ui.window().set_minimized(false);
        let _ = self.ui.show();
    }

    /// Keeps the mini player and Windows' media overlay in step with the song.
    pub(super) fn refresh_mini(&mut self, now: &crate::NowPlaying) {
        if let Some(m) = &self.mini {
            if m.window().is_visible() {
                m.set_now(now.clone());
            }
        }
        let Some(media) = self.media.as_mut() else { return };
        let shown = if let Some(st) = &self.world.station {
            Some(Shown { title: st.name.clone(), artist: "Radio".into(), album: String::new(), cover_url: st.favicon.clone().unwrap_or_default(), duration_ms: 0 })
        } else {
            self.queue.current.as_ref().map(|t| Shown {
                title: t.name.clone(),
                artist: t.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
                album: t.album.clone(),
                cover_url: t.cover_url.clone().map(|u| covers::source_for(&u, covers::BIG)).unwrap_or_default(),
                duration_ms: t.duration_ms,
            })
        };
        media.show(shown, now.playing, now.position_ms.max(0) as u32);
    }
}
