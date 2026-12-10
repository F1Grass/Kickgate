//! World radio: about 50,000 free live stations (Radio Browser). Rust searches
//! the list; the hidden player page plays the stream with a plain audio element.
//! Radio and Spotify never play at the same time: starting one stops the other.

use super::*;
use kickgate_backend::world_radio::{self, Country, Station, StationQuery};

use crate::StationItem;

/// Same key as the web window, so saved stations show up in both.
const FAVS_KEY: &str = "kickgate-radio-favs";
const TAGS: &[&str] = &[
    "pop", "rock", "jazz", "classical", "electronic", "hip hop", "chillout", "dance", "lounge", "metal", "lo-fi", "country", "folk", "80s", "90s", "news", "talk",
    "ambient", "reggae", "latin",
];

#[derive(Default)]
pub(crate) struct World {
    pub station: Option<Station>,
    pub playing: bool,
    pub buffering: bool,
    /// the list the station was picked from (for previous / next station)
    list: Vec<Station>,
    results: Option<Vec<Station>>,
    favs: Vec<Station>,
    pub name: String,
    pub country: String,
    pub tag: String,
    loading: bool,
    error: String,
    countries: Vec<Country>,
    countries_asked: bool,
}

impl World {
    pub fn is_fav(&self, id: &str) -> bool {
        self.favs.iter().any(|s| s.id == id)
    }

    fn find(&self, id: &str) -> Option<Station> {
        self.results.iter().flatten().chain(self.favs.iter()).chain(self.station.iter()).find(|s| s.id == id).cloned()
    }
}

/// "Bulgaria · pop · rock"
fn station_sub(st: &Station) -> String {
    std::iter::once(st.country.as_str()).chain(st.tags.iter().take(2).map(|t| t.as_str())).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

impl App {
    pub(super) fn world_load_favs(&mut self) {
        if let Some(raw) = self.ctx.storage().get(FAVS_KEY) {
            self.world.favs = serde_json::from_str(&raw).unwrap_or_default();
        }
    }

    fn world_save_favs(&self) {
        let list: Vec<&Station> = self.world.favs.iter().take(100).collect();
        if let Ok(raw) = serde_json::to_string(&list) {
            if let Err(e) = kickgate_backend::storage::store_set(self.ctx.storage(), FAVS_KEY.into(), raw) {
                eprintln!("[radio] could not save stations: {e}");
            }
        }
    }

    /// The Radio page opened: show the most listened stations the first time.
    pub(super) fn world_open(&mut self) {
        if self.world.results.is_none() && !self.world.loading {
            self.world_search();
        }
        if !self.world.countries_asked && !self.demo {
            self.world.countries_asked = true;
            self.ctx.spawn(async move {
                let res = world_radio::radio_countries().await;
                later(move |app| match res {
                    Ok(list) => {
                        app.world.countries = list;
                        app.refresh_world();
                    }
                    Err(e) => {
                        eprintln!("[radio] countries: {e}");
                        app.world.countries_asked = false;
                    }
                });
            });
        }
        self.refresh_world();
    }

    pub(super) fn world_search(&mut self) {
        let q = (self.world.name.clone(), self.world.country.clone(), self.world.tag.clone());
        self.world.loading = true;
        self.world.error.clear();
        self.refresh_world();
        if self.demo {
            self.world.results = Some(crate::demo::stations());
            self.world.loading = false;
            self.refresh_world();
            return;
        }
        let query = StationQuery { name: q.0.clone(), country: q.1.clone(), tag: q.2.clone(), offset: 0 };
        self.ctx.spawn(async move {
            let res = world_radio::radio_stations(query).await;
            later(move |app| {
                if (app.world.name.clone(), app.world.country.clone(), app.world.tag.clone()) != q {
                    return; // a newer search is on its way
                }
                app.world.loading = false;
                match res {
                    Ok(list) => app.world.results = Some(list),
                    Err(e) => {
                        app.world.error = format!("Radio Browser didn't answer: {e}");
                        app.world.results = Some(Vec::new());
                    }
                }
                app.refresh_world();
            });
        });
    }

    /// A station was clicked ("fav:<id>" when clicked in Your stations).
    pub(super) fn world_play_id(&mut self, id: &str) {
        let (id, from_favs) = match id.strip_prefix("fav:") {
            Some(rest) => (rest, true),
            None => (id, false),
        };
        let Some(st) = self.world.find(id) else { return };
        let list = if from_favs { self.world.favs.clone() } else { self.world.results.clone().unwrap_or_default() };
        self.world_play(st, Some(list));
    }

    fn world_play(&mut self, st: Station, list: Option<Vec<Station>>) {
        if let Some(list) = list {
            self.world.list = list;
        }
        if self.world.station.as_ref().is_some_and(|s| s.id == st.id) {
            return self.world_toggle();
        }
        self.pause_spotify();
        let c = json!({ "type": "stream", "url": st.stream, "volume": self.ui.get_volume() });
        if self.player.is_none() {
            // Tidal mode keeps the hidden radio page closed until a station is played
            self.pending_stream = Some(c);
            self.start_player();
        } else {
            self.cmd(c);
        }
        let id = st.id.clone();
        self.world.station = Some(st);
        self.world.playing = true;
        self.world.buffering = true;
        // Radio Browser asks apps to count plays
        if !self.demo {
            self.ctx.spawn(async move {
                let _ = world_radio::radio_click(id).await;
            });
        }
        self.refresh_world();
        self.refresh_player();
    }

    fn pause_spotify(&mut self) {
        if self.queue.playing {
            self.queue.playing = false;
            self.cmd(json!({ "type": "pause" }));
        }
    }

    pub(super) fn world_toggle(&mut self) {
        if self.world.station.is_none() {
            return;
        }
        if self.world.playing {
            self.cmd(json!({ "type": "stream-pause" }));
            self.world.playing = false;
        } else {
            self.pause_spotify();
            self.cmd(json!({ "type": "stream-resume" }));
            self.world.playing = true;
            self.world.buffering = true;
        }
        self.refresh_world();
        self.refresh_player();
    }

    /// Stops the station (Spotify is about to play, or the stop button).
    pub(super) fn world_stop(&mut self) {
        if self.world.station.take().is_none() {
            return;
        }
        self.cmd(json!({ "type": "stream-stop" }));
        self.world.playing = false;
        self.world.buffering = false;
        self.refresh_world();
        self.refresh_player();
    }

    /// Previous (-1) or next (1) station of the list it was picked from.
    pub(super) fn world_step(&mut self, dir: i32) {
        let Some(cur) = self.world.station.clone() else { return };
        let list = self.world.list.clone();
        if list.len() < 2 {
            return;
        }
        let i = list.iter().position(|s| s.id == cur.id).unwrap_or(0) as i32;
        let n = list.len() as i32;
        let next = list[((i + dir) % n + n) as usize % list.len()].clone();
        self.world_play(next, None);
    }

    pub(super) fn world_fav(&mut self, id: &str) {
        if self.world.is_fav(id) {
            self.world.favs.retain(|s| s.id != id);
        } else if let Some(st) = self.world.find(id) {
            self.world.favs.insert(0, st);
        }
        self.world_save_favs();
        self.refresh_world();
        self.refresh_now();
    }

    pub(super) fn world_stream_status(&mut self, status: &str) {
        match status {
            "playing" => self.world.buffering = false,
            "buffering" => self.world.buffering = true,
            "error" => {
                if let Some(st) = self.world.station.clone() {
                    self.world_stop();
                    self.toast(&format!("“{}” is not playing right now. Try another station", st.name));
                }
            }
            _ => {}
        }
        self.refresh_world();
        self.refresh_now();
    }

    fn station_item(&mut self, st: &Station) -> StationItem {
        let (logo, has) = model::cover(&mut self.covers, st.favicon.as_deref());
        let on = self.world.station.as_ref().is_some_and(|s| s.id == st.id);
        StationItem {
            id: st.id.clone().into(),
            name: st.name.clone().into(),
            sub: station_sub(st).into(),
            logo,
            has_logo: has,
            tint: model::tint(&st.id),
            initial: model::initial(&st.name),
            fav: self.world.is_fav(&st.id),
            on,
            playing: on && self.world.playing,
        }
    }

    pub(super) fn refresh_world(&mut self) {
        let favs: Vec<StationItem> = self.world.favs.clone().iter().map(|s| self.station_item(s)).collect();
        let results: Vec<StationItem> = self.world.results.clone().unwrap_or_default().iter().map(|s| self.station_item(s)).collect();
        self.ui.set_radio_favs(ModelRc::new(VecModel::from(favs)));
        self.ui.set_radio_stations(ModelRc::new(VecModel::from(results)));
        let w = &self.world;
        let status = if !w.error.is_empty() {
            w.error.clone()
        } else if w.loading && w.results.as_ref().is_none_or(|r| r.is_empty()) {
            "Tuning in…".into()
        } else if w.results.as_ref().is_some_and(|r| r.is_empty()) {
            "No stations found. Try another name, country or style.".into()
        } else {
            String::new()
        };
        self.ui.set_radio_status(status.into());
        self.ui.set_radio_list_title(
            if !w.name.is_empty() {
                format!("“{}”", w.name)
            } else if !w.tag.is_empty() {
                title_case(&w.tag)
            } else {
                "Most listened".into()
            }
            .into(),
        );
        let mut countries = vec![Choice { id: "".into(), label: "All countries".into() }];
        countries.extend(w.countries.iter().map(|c| Choice { id: c.code.clone().into(), label: format!("{} ({})", c.name, c.stations).into() }));
        let country_label = w.countries.iter().find(|c| c.code == w.country).map(|c| c.name.clone()).unwrap_or_else(|| "All".into());
        let mut tags = vec![Choice { id: "".into(), label: "Any style".into() }];
        tags.extend(TAGS.iter().map(|t| Choice { id: (*t).into(), label: title_case(t).into() }));
        let tag_label = if w.tag.is_empty() { "Any".to_string() } else { title_case(&w.tag) };
        let country = w.country.clone();
        let tag = w.tag.clone();
        // only when the list changed: a new model would close an open dropdown
        if self.ui.get_radio_countries().row_count() != countries.len() {
            self.ui.set_radio_countries(ModelRc::new(VecModel::from(countries)));
        }
        self.ui.set_radio_country(country.into());
        self.ui.set_radio_country_label(country_label.into());
        if self.ui.get_radio_tags().row_count() != tags.len() {
            self.ui.set_radio_tags(ModelRc::new(VecModel::from(tags)));
        }
        self.ui.set_radio_tag(tag.into());
        self.ui.set_radio_tag_label(tag_label.into());
        self.fetch_covers();
    }
}
