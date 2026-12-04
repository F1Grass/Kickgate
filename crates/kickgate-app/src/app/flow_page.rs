//! The Flow page: mood, style mode, and the style picker with every genre.

use super::*;

/// Saved like the web window's Flow settings, so both windows remember the same choice.
const FLOW_KEY: &str = "kickgate-flow";

/// The first styles shown in the picker; the search finds every other one.
const NICHE: &[&str] = &["shoegaze", "blackgaze", "city pop", "drift phonk", "midwest emo", "dungeon synth", "amapiano", "chalga", "vaporwave", "math rock", "jungle", "italo-disco"];

fn choices(list: &[&str]) -> ModelRc<Choice> {
    let v: Vec<Choice> = list.iter().map(|s| Choice { id: (*s).into(), label: (*s).into() }).collect();
    ModelRc::new(VecModel::from(v))
}

impl App {
    pub(super) fn load_flow_prefs(&mut self) {
        let Some(raw) = self.ctx.storage().get(FLOW_KEY) else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else { return };
        let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let mood = text("mood");
        // Discover is for one play (the Home tile); an older version saved it by mistake
        if MOODS.iter().any(|m| m.0 == mood) && mood != "discover" {
            self.flow.mood = mood;
        }
        let mode = text("mode");
        if ["taste", "random", "pick"].contains(&mode.as_str()) {
            self.flow.mode = mode;
        }
        self.flow.genre = text("style");
    }

    pub(super) fn save_flow_prefs(&self) {
        let v = json!({ "mood": self.flow.mood, "mode": self.flow.mode, "style": self.flow.genre });
        if let Err(e) = kickgate_backend::storage::store_set(self.ctx.storage(), FLOW_KEY.into(), v.to_string()) {
            eprintln!("[flow] could not save: {e}");
        }
    }

    pub(super) fn flow_open(&mut self) {
        if self.flow.mode == "pick" {
            self.load_genres();
        }
        self.load_my_styles();
        self.refresh_flow_page();
    }

    /// Changes the style; if Flow plays, what comes next follows it right away.
    pub(super) fn set_flow_style(&mut self, mode: &str, genre: &str) {
        let before = self.flow.style();
        self.flow.mode = mode.to_string();
        if mode != "pick" || !genre.is_empty() {
            self.flow.genre = genre.to_string();
        }
        if mode == "pick" {
            self.load_genres();
        }
        self.save_flow_prefs();
        self.refresh_flow_texts();
        if self.flow.active && self.flow.style() != before {
            self.flow_refill();
        }
    }

    pub(super) fn pick_mode(&mut self, mode: String) {
        // "Pick a style" keeps the style chosen before, if there was one
        let genre = if mode == "pick" { self.flow.genre.clone() } else { String::new() };
        self.set_flow_style(&mode, &genre);
    }

    /// A style name was clicked: choose it, or remove it if it was the chosen one.
    pub(super) fn pick_genre(&mut self, id: String) {
        let id = id.trim().to_lowercase();
        if id.is_empty() {
            return;
        }
        if self.flow.mode == "pick" && self.flow.genre == id {
            self.set_flow_style("taste", "");
        } else {
            self.set_flow_style("pick", &id);
        }
    }

    pub(super) fn genre_search(&mut self, q: String) {
        self.flow.query = q;
        self.refresh_genre_results();
    }

    /// Your own styles, from your top artists and Liked Songs: first at once from what this
    /// computer remembers, then again after asking about artists Kickgate doesn't know yet.
    fn load_my_styles(&mut self) {
        if self.flow.mine_asked {
            return;
        }
        if self.demo {
            self.flow.mine = crate::demo::my_styles();
            self.flow.mine_asked = true;
            return;
        }
        if !self.connected {
            return;
        }
        self.flow.mine_asked = true;
        let ctx = self.ctx.clone();
        let liked = self.home.liked.clone();
        self.ctx.spawn(async move {
            use kickgate_backend::genres::my_styles;
            let quick = my_styles(ctx.clone(), liked.clone(), 0).await;
            later(move |app| {
                app.flow.mine = quick;
                app.refresh_flow_page();
            });
            let full = my_styles(ctx, liked, 12).await;
            later(move |app| {
                app.flow.mine = full;
                app.refresh_flow_page();
            });
        });
    }

    fn load_genres(&mut self) {
        if self.flow.genres.is_some() || self.flow.genres_asked || self.demo {
            return;
        }
        self.flow.genres_asked = true;
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            let list = kickgate_backend::genres::genre_list(ctx).await;
            later(move |app| {
                app.flow.genres = Some(list);
                app.refresh_flow_page();
            });
        });
    }

    fn refresh_genre_results(&mut self) {
        let q = self.flow.query.trim().to_lowercase();
        if q.is_empty() {
            self.ui.set_genres_found(ModelRc::default());
            return;
        }
        let all: Vec<String> = match &self.flow.genres {
            Some(g) => g.clone(),
            None => STYLES.iter().chain(NICHE.iter()).map(|s| s.to_string()).collect(),
        };
        let starts = all.iter().filter(|g| g.starts_with(&q));
        let has = all.iter().filter(|g| !g.starts_with(&q) && g.contains(&q));
        let found: Vec<Choice> = starts.chain(has).take(84).map(|g| Choice { id: g.clone().into(), label: g.clone().into() }).collect();
        self.ui.set_genres_found(ModelRc::new(VecModel::from(found)));
    }

    pub(super) fn refresh_flow_page(&mut self) {
        let label = self.flow_label();
        self.ui.set_flow_active(self.flow.active);
        self.ui.set_flow_loading(self.flow.loading);
        self.ui.set_flow_page_note(if self.flow.active { format!("Playing: {label}") } else { format!("Will play: {label}") }.into());
        self.ui.set_flow_can_reroll(self.flow.active && self.flow.mode == "random" && !self.flow.recent_styles.is_empty());
        self.ui.set_flow_mode(self.flow.mode.clone().into());
        self.ui.set_flow_genre(if self.flow.mode == "pick" { self.flow.genre.clone() } else { String::new() }.into());
        let mine: Vec<&str> = self.flow.mine.mine.iter().map(String::as_str).collect();
        let close: Vec<&str> = self.flow.mine.close.iter().map(String::as_str).collect();
        self.ui.set_genres_mine(choices(&mine));
        self.ui.set_genres_close(choices(&close));
        if self.ui.get_genres_popular().row_count() == 0 {
            self.ui.set_genres_popular(choices(STYLES));
            self.ui.set_genres_niche(choices(NICHE));
        }
        self.ui.set_genres_note(
            match &self.flow.genres {
                Some(g) => format!("{} styles. Search for any of them.", g.len()),
                None if self.flow.genres_asked => "Loading every style…".into(),
                None => String::new(),
            }
            .into(),
        );
        self.refresh_genre_results();
    }
}
