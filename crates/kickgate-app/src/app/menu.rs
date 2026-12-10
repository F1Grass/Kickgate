//! The song menu: start a radio, hide a song or an artist forever, report an
//! artist as AI, or say an artist is real. Same choices as the web window.

use super::*;
use kickgate_backend::filters;

use crate::MenuItem;

fn item(id: String, icon: &str, title: String, note: &str) -> MenuItem {
    MenuItem { id: id.into(), icon: icon.into(), title: title.into(), note: note.into() }
}

impl App {
    pub(super) fn open_song_menu(&mut self, list: &str, i: usize) {
        let t = match list {
            "playlist" => self.playlist_songs.get(i).cloned(),
            "search" => self.search_songs.get(i).cloned(),
            "now" => self.queue.current.clone(),
            _ => None,
        };
        let Some(t) = t else { return };
        let mut items = Vec::new();
        if !t.uri.is_empty() {
            items.push(item("radio".into(), "radio", "Start radio from this song".into(), "Songs like this one play next"));
        }
        items.push(item("hide-song".into(), "eyeOff", "Hide this song forever".into(), "It never plays again: not in playlists, radio or mixes"));
        for a in t.artists.iter().filter(|a| !a.id.is_empty()) {
            items.push(item(format!("hide-artist:{}", a.id), "ban", format!("Hide {} forever", a.name), "None of their songs play again"));
        }
        for a in t.artists.iter().filter(|a| !a.id.is_empty()) {
            match self.filter.artists.get(&a.id) {
                Some(m) if m.status != "hidden" => items.push(item(format!("allow:{}", a.id), "check", format!("{} is a real artist", a.name), &format!("{}. Show their songs anyway", m.why))),
                _ => items.push(item(format!("report:{}", a.id), "flag", format!("Report {} as AI", a.name), "Hidden for you right away, and you can share it with everyone")),
            }
        }
        self.ui.set_menu_title(t.name.clone().into());
        self.ui.set_menu_sub(model::artists(&t).into());
        self.ui.set_menu_items(ModelRc::new(VecModel::from(items)));
        self.ui.set_menu_open(true);
        self.menu_song = Some(t);
    }

    pub(super) fn close_menu(&mut self) {
        self.ui.set_menu_open(false);
        self.menu_song = None;
    }

    pub(super) fn menu_pick(&mut self, id: &str) {
        let Some(t) = self.menu_song.clone() else { return self.close_menu() };
        let (what, arg) = id.split_once(':').unwrap_or((id, ""));
        let artist = t.artists.iter().find(|a| a.id == arg).cloned();
        let artist_name = artist.as_ref().map(|a| a.name.clone()).unwrap_or_default();
        match what {
            // the report asks one more thing: share it with everyone, or only hide it here
            "report" => {
                self.ui.set_menu_title(format!("Report {artist_name} as AI").into());
                self.ui.set_menu_sub("Their songs are hidden for you right away.".into());
                let items = vec![
                    item(format!("report-share:{arg}"), "flag", "Hide and share with everyone".into(), "Opens a ready-filled report on GitHub. Add a link that shows it's AI"),
                    item(format!("report-only:{arg}"), "eyeOff", "Only hide it for me".into(), "Nobody else is told"),
                ];
                self.ui.set_menu_items(ModelRc::new(VecModel::from(items)));
                return;
            }
            "radio" => {
                self.close_menu();
                if self.queue.current.as_ref().is_some_and(|c| c.id == t.id) {
                    self.start_song_radio(t, false);
                } else {
                    self.play_song_radio(t);
                }
                return;
            }
            _ => {}
        }
        self.close_menu();
        let first_artist = t.artists.first().map(|a| a.name.clone()).unwrap_or_default();
        let res = match what {
            "hide-song" => filters::filter_set("hidden_track".into(), t.id.clone(), t.name.clone(), first_artist, true).map(|s| (s, format!("“{}” is hidden", t.name))),
            "hide-artist" => filters::filter_set("hidden_artist".into(), arg.into(), artist_name.clone(), t.name.clone(), true).map(|s| (s, format!("{artist_name} is hidden"))),
            "allow" => filters::filter_set("allow".into(), arg.into(), artist_name.clone(), String::new(), true).map(|s| (s, format!("{artist_name} shows again"))),
            "report-share" | "report-only" => {
                let share = what == "report-share";
                let song = json!({ "id": t.id, "name": t.name, "artists": t.artists, "uri": t.uri });
                let res = serde_json::from_value(song.clone())
                    .map_err(|e| e.to_string())
                    .and_then(|song| filters::filter_report(song, arg.into(), String::new(), false))
                    .map(|s| (s, if share { format!("{artist_name} is hidden. Opening the report in your browser…") } else { format!("{artist_name} is hidden as AI") }));
                if share && res.is_ok() {
                    // someone reported this artist already: a 👍 on that report counts as yours
                    let id = arg.to_string();
                    self.ctx.spawn(async move {
                        let found = filters::existing_report(&id).await;
                        later(move |app| {
                            let res = match found {
                                Some(url) => filters::open_page(&url).map(|_| app.toast("Already reported by someone: press 👍 on that page to add your report")),
                                None => serde_json::from_value(song).map_err(|e| e.to_string()).and_then(|song| filters::filter_report(song, id, String::new(), true)).map(|_| ()),
                            };
                            if let Err(e) = res {
                                app.toast(&e);
                            }
                        });
                    });
                }
                res
            }
            _ => return,
        };
        match res {
            Ok((snap, msg)) => {
                self.apply_filter(snap);
                self.toast(&msg);
            }
            Err(e) => self.toast(&e),
        }
    }

    /// The AI filter / hidden lists changed: drop what is now hidden everywhere.
    pub(super) fn apply_filter(&mut self, snap: filters::Snapshot) {
        self.filter = snap;
        self.refresh_filter_note();
        let hidden: std::collections::HashSet<String> = self.queue.upcoming.iter().filter(|t| self.hidden(t)).map(|t| t.id.clone()).collect();
        self.queue.retain_upcoming(|t| !hidden.contains(&t.id));
        let songs: Vec<UiTrack> = self.playlist_songs.iter().filter(|t| !self.hidden(t)).cloned().collect();
        if songs.len() != self.playlist_songs.len() {
            self.playlist_songs = songs;
            self.rebuild_playlist_rows();
        }
        let found: Vec<UiTrack> = self.search_songs.iter().filter(|t| !self.hidden(t)).cloned().collect();
        self.search_songs = found;
        if self.queue.current.as_ref().is_some_and(|t| self.hidden(t)) {
            self.listen.ended = "next";
            let a = self.queue.next(false);
            self.act(a);
        }
        self.refresh_all();
    }
}
