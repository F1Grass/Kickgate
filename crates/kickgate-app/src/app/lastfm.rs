//! Last.fm scrobbling: "now playing" when a song starts, a scrobble when it was
//! listened to long enough (see kickgate_backend::lastfm).

use super::*;
use kickgate_backend::lastfm::{self, Played};

#[derive(Default)]
pub(super) struct LastFm {
    /// scrobbles that failed (no internet): sent again with the next one
    pending: Vec<Played>,
    /// a login is waiting for you to allow Kickgate on Last.fm
    logging_in: bool,
}

fn played(t: &UiTrack, started: u64) -> Option<Played> {
    let artist = t.artists.first().map(|a| a.name.clone()).unwrap_or_default();
    if artist.is_empty() || t.name.is_empty() {
        return None;
    }
    Some(Played { artist, track: t.name.clone(), album: t.album.clone(), duration_ms: t.duration_ms, started })
}

impl App {
    /// Your keys and session, when scrobbling is on and you are logged in.
    fn lastfm_ready(&self) -> Option<(lastfm::Keys, String)> {
        if self.demo {
            return None;
        }
        let s = lastfm::saved(self.ctx.storage());
        if !s.enabled || s.session.is_empty() {
            return None;
        }
        lastfm::keys(&s).map(|k| (k, s.session))
    }

    pub(super) fn lastfm_now_playing(&mut self, t: &UiTrack) {
        let Some((keys, sk)) = self.lastfm_ready() else { return };
        let Some(p) = played(t, kickgate_backend::storage::now()) else { return };
        self.ctx.spawn(async move {
            if let Err(e) = lastfm::now_playing(&keys, &sk, &p).await {
                eprintln!("[last.fm] now playing: {e}");
            }
        });
    }

    pub(super) fn lastfm_finished(&mut self, t: &UiTrack, played_ms: u32, started: u64) {
        if !lastfm::should_scrobble(played_ms, t.duration_ms) {
            return;
        }
        let Some((keys, sk)) = self.lastfm_ready() else { return };
        let Some(p) = played(t, started) else { return };
        let mut batch = std::mem::take(&mut self.lastfm.pending);
        batch.push(p);
        self.ctx.spawn(async move {
            let mut failed = Vec::new();
            for p in batch {
                if let Err(e) = lastfm::scrobble(&keys, &sk, &p).await {
                    eprintln!("[last.fm] scrobble: {e}");
                    failed.push(p);
                }
            }
            if !failed.is_empty() {
                later(move |app| {
                    app.lastfm.pending.extend(failed);
                    // keep at most a day's worth
                    let n = app.lastfm.pending.len();
                    if n > 300 {
                        app.lastfm.pending.drain(..n - 300);
                    }
                });
            }
        });
    }

    pub(super) fn lastfm_save_keys(&mut self, key: String, secret: String) {
        let mut s = lastfm::saved(self.ctx.storage());
        s.key = key.trim().to_string();
        s.secret = secret.trim().to_string();
        match lastfm::save(self.ctx.storage(), &s) {
            Ok(()) => self.toast(if s.key.is_empty() { "Last.fm key removed" } else { "Last.fm key saved. Now press Connect" }),
            Err(e) => self.toast(&e),
        }
        self.ui.set_lastfm_key("".into());
        self.ui.set_lastfm_secret("".into());
        self.refresh_settings();
    }

    pub(super) fn lastfm_connect(&mut self) {
        let s = lastfm::saved(self.ctx.storage());
        let Some(keys) = lastfm::keys(&s) else {
            return self.toast("Paste your Last.fm API key and secret first");
        };
        if self.lastfm.logging_in {
            return;
        }
        self.lastfm.logging_in = true;
        self.refresh_settings();
        self.ctx.spawn(async move {
            let res = async {
                let (token, url) = lastfm::start_login(&keys).await?;
                lastfm::open_page(&url)?;
                // wait up to 3 minutes for you to press "Yes, allow access"
                for _ in 0..60 {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    if let Some(found) = lastfm::finish_login(&keys, &token).await? {
                        return Ok(found);
                    }
                }
                Err("Last.fm login timed out. Press Connect to try again".to_string())
            }
            .await;
            later(move |app| {
                app.lastfm.logging_in = false;
                match res {
                    Ok((name, session)) => {
                        let mut s = lastfm::saved(app.ctx.storage());
                        s.name = name.clone();
                        s.session = session;
                        s.enabled = true;
                        match lastfm::save(app.ctx.storage(), &s) {
                            Ok(()) => app.toast(&format!("Last.fm connected as {name}")),
                            Err(e) => app.toast(&e),
                        }
                    }
                    Err(e) => app.toast(&e),
                }
                app.refresh_settings();
            });
        });
    }

    pub(super) fn lastfm_disconnect(&mut self) {
        let mut s = lastfm::saved(self.ctx.storage());
        s.name.clear();
        s.session.clear();
        if let Err(e) = lastfm::save(self.ctx.storage(), &s) {
            self.toast(&e);
        }
        self.lastfm.pending.clear();
        self.refresh_settings();
    }

    pub(super) fn lastfm_set_enabled(&mut self, on: bool) {
        let mut s = lastfm::saved(self.ctx.storage());
        s.enabled = on;
        if let Err(e) = lastfm::save(self.ctx.storage(), &s) {
            self.toast(&e);
        }
    }

    pub(super) fn refresh_lastfm_settings(&mut self) {
        let s = lastfm::saved(self.ctx.storage());
        let connected = !s.session.is_empty();
        self.ui.set_lastfm_connected(connected);
        self.ui.set_lastfm_enabled(s.enabled);
        self.ui.set_lastfm_needs_key(lastfm::keys(&s).is_none());
        self.ui.set_lastfm_own_key(!s.key.is_empty());
        self.ui.set_lastfm_status(
            if self.lastfm.logging_in {
                "Waiting for you to allow Kickgate on the Last.fm page in your browser…".to_string()
            } else if connected {
                format!("Connected as {}", s.name)
            } else {
                "Not connected".to_string()
            }
            .into(),
        );
    }
}
