//! "Playlist from a mood": you describe it in a few words, Kickgate reads a mood
//! and a style from them (kickgate_core::mood_text) and lets Flow find the songs.

use super::*;
use kickgate_core::mood_text;

#[derive(Default)]
pub(super) struct MoodList {
    pub(super) text: String,
    pub(super) songs: Vec<UiTrack>,
    busy: bool,
}

fn title(text: &str) -> String {
    let mut c = text.trim().chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

impl App {
    pub(super) fn mood_make(&mut self, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return self.toast("Describe a mood first, for example \"rainy evening\"");
        }
        if !self.connected {
            return self.toast("Connect Spotify first");
        }
        if self.mood_list.busy {
            return;
        }
        let reading = mood_text::read(&text);
        self.mood_list.busy = true;
        self.mood_list.songs.clear();
        self.ui.set_mood_busy(true);
        self.ui.set_mood_ready(false);
        let liked: &Vec<UiTrack> = self.playlist_cache.get("liked").filter(|l| l.len() > self.home.liked.len()).unwrap_or(&self.home.liked);
        let liked: Vec<&UiTrack> = liked.iter().take(500).collect();
        let req = json!({
            "mood": reading.mood,
            "style": reading.style,
            "random": false,
            "recentStyles": [],
            "liked": liked,
            "exclude": [],
            "allowlist": self.allowlist(),
            "limit": 30,
        });
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            let res = match serde_json::from_value(req) {
                Ok(req) => kickgate_backend::flow_build::flow_next(ctx.clone(), ctx.storage(), ctx.features(), req).await,
                Err(e) => Err(e.to_string()),
            };
            later(move |app| {
                app.mood_list.busy = false;
                app.ui.set_mood_busy(false);
                let r = match res {
                    Ok(r) => r,
                    Err(e) => return app.toast(&friendly(&e)),
                };
                let songs: Vec<UiTrack> = r
                    .songs
                    .into_iter()
                    .map(|s| {
                        app.why.insert(s.id.clone(), s.why.join(" · "));
                        UiTrack { id: s.id, uri: s.uri, name: s.name, artists: s.artists, album: s.album, duration_ms: s.duration_ms, cover_url: s.cover_url, isrc: None }
                    })
                    .collect();
                let songs: Vec<UiTrack> = songs.into_iter().filter(|t| !app.hidden(t)).collect();
                if songs.is_empty() {
                    return app.toast("No songs found for that. Try other words, like \"gym\", \"focus\" or \"lofi\"");
                }
                let name = title(&text);
                app.mood_list = MoodList { text: name.clone(), songs: songs.clone(), busy: false };
                app.ui.set_mood_ready(true);
                app.play_list(songs, 0, &format!("Mood · {name}"), false);
            });
        });
    }

    /// Keeps the mood playlist in your Spotify library.
    pub(super) fn mood_save(&mut self) {
        if self.mood_list.songs.is_empty() {
            return;
        }
        let name = format!("{} · Kickgate", self.mood_list.text);
        let uris: Vec<String> = self.mood_list.songs.iter().map(|t| t.uri.clone()).filter(|u| u.starts_with("spotify:")).collect();
        let ctx = self.ctx.clone();
        self.ui.set_mood_ready(false);
        self.ctx.spawn(async move {
            let res = kickgate_backend::library::create_playlist(&ctx, &name, "Made by Kickgate from a mood.", &uris).await;
            later(move |app| match res {
                Ok(_) => {
                    app.toast(&format!("Saved \"{name}\" to your Spotify playlists"));
                    app.load_playlists();
                }
                Err(e) => {
                    app.ui.set_mood_ready(true);
                    app.toast(&format!("Could not save it: {}", friendly(&e)));
                }
            });
        });
    }
}
