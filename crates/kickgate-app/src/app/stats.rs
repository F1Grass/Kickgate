//! The Stats page: what Kickgate counted from your listening (kept on your
//! computer) and Spotify's own top songs and artists.

use super::*;
use kickgate_backend::filters::{self, StatsView, TopRow};

use crate::{StatTile, TopItem};

/// Kickgate's ranges and the Spotify range that matches each.
fn spotify_range(range: &str) -> &'static str {
    match range {
        "28" => "short_term",
        "182" => "medium_term",
        _ => "long_term",
    }
}

fn tile(label: &str, value: String, unit: String) -> StatTile {
    StatTile { label: label.into(), value: value.into(), unit: unit.into() }
}

fn plays_text(r: &TopRow) -> String {
    format!("{} play{} · {} min", r.plays, if r.plays == 1 { "" } else { "s" }, r.minutes)
}

fn bars(v: &[u32]) -> ModelRc<f32> {
    let max = v.iter().copied().max().unwrap_or(0).max(1) as f32;
    ModelRc::new(VecModel::from(v.iter().map(|m| *m as f32 / max).collect::<Vec<f32>>()))
}

impl App {
    pub(super) fn stats_open(&mut self) {
        let range = self.ui.get_stats_range().to_string();
        self.stats_pick_range(range);
    }

    pub(super) fn stats_pick_range(&mut self, range: String) {
        self.ui.set_stats_range(range.clone().into());
        let days = range.parse::<u32>().ok();
        let offset = chrono::Local::now().offset().local_minus_utc() / 60;
        let view = if self.demo { crate::demo::stats() } else { filters::stats(self.ctx.storage(), days, offset) };
        self.stats_view = Some(view);
        self.stats_sp = None;
        self.refresh_stats();
        // Spotify's own counts (kept 30 minutes by the backend)
        if !self.connected {
            return;
        }
        let ctx = self.ctx.clone();
        let sp = spotify_range(&range).to_string();
        self.ctx.spawn(async move {
            let res = filters::stats_spotify(ctx, sp).await;
            later(move |app| {
                if app.ui.get_stats_range().as_str() != range {
                    return;
                }
                match res {
                    Ok(v) => {
                        app.stats_sp = Some(v);
                        app.refresh_stats();
                    }
                    Err(e) => eprintln!("[stats] spotify top: {e}"),
                }
            });
        });
    }

    /// Draws the page again (also when covers arrive).
    pub(super) fn refresh_stats(&mut self) {
        if let Some(v) = self.stats_view.take() {
            self.show_stats(&v);
            self.stats_view = Some(v);
        }
        match self.stats_sp.take() {
            Some(v) => {
                self.show_spotify_top(&v);
                self.stats_sp = Some(v);
            }
            None => {
                self.ui.set_stats_sp_songs(ModelRc::default());
                self.ui.set_stats_sp_artists(ModelRc::default());
            }
        }
    }

    fn top_item(&mut self, id: &str, name: &str, sub: String, cover: Option<&str>) -> TopItem {
        let (img, has) = model::cover(&mut self.covers, cover);
        TopItem { name: name.into(), sub: sub.into(), cover: img, has_cover: has, tint: model::tint(id), initial: model::initial(name) }
    }

    fn show_stats(&mut self, v: &StatsView) {
        let s = &v.stats;
        if s.plays == 0 {
            self.ui.set_stats_status("Nothing counted for this period yet. Kickgate counts every song you play from now on.".into());
            self.ui.set_stats_tiles(ModelRc::default());
            return;
        }
        self.ui.set_stats_status("".into());
        let (time, unit) = if s.minutes >= 120 { ((s.minutes as f32 / 60.0).round().to_string(), "h") } else { (s.minutes.to_string(), "min") };
        let skip = if s.plays > 0 { (s.skips as f32 / s.plays as f32 * 100.0).round() as u32 } else { 0 };
        let tiles = vec![
            tile("Listening time", time, unit.into()),
            tile("Songs", s.songs.to_string(), format!("{} plays", s.plays)),
            tile("Artists", s.artists.to_string(), String::new()),
            tile("Streak", s.streak_days.to_string(), format!("days · best {}", s.best_streak_days)),
            tile("Skipped early", skip.to_string(), "%".into()),
        ];
        self.ui.set_stats_tiles(ModelRc::new(VecModel::from(tiles)));
        let songs: Vec<TopItem> = v.tracks.iter().map(|r| self.top_item(&r.id, &r.name, format!("{} · {}", r.artist, plays_text(r)), r.cover.as_deref())).collect();
        let artists: Vec<TopItem> = v.artist_rows.iter().map(|r| self.top_item(&r.id, &r.name, plays_text(r), None)).collect();
        self.ui.set_stats_songs(ModelRc::new(VecModel::from(songs)));
        self.ui.set_stats_artists(ModelRc::new(VecModel::from(artists)));
        self.ui.set_stats_hours(bars(&s.by_hour));
        self.ui.set_stats_days(bars(&s.by_weekday));
        self.fetch_covers();
    }

    fn show_spotify_top(&mut self, v: &serde_json::Value) {
        let text = |x: &serde_json::Value, k: &str| x.get(k).and_then(|s| s.as_str()).unwrap_or("").to_string();
        let list = |k: &str| v.get(k).and_then(|a| a.as_array()).cloned().unwrap_or_default();
        let songs: Vec<TopItem> = list("tracks").iter().map(|x| self.top_item(&text(x, "id"), &text(x, "name"), text(x, "artist"), x.get("cover").and_then(|c| c.as_str()))).collect();
        let artists: Vec<TopItem> = list("artists").iter().map(|x| self.top_item(&text(x, "id"), &text(x, "name"), "Artist".into(), x.get("cover").and_then(|c| c.as_str()))).collect();
        self.ui.set_stats_sp_songs(ModelRc::new(VecModel::from(songs)));
        self.ui.set_stats_sp_artists(ModelRc::new(VecModel::from(artists)));
        self.fetch_covers();
    }

    /// Draws the Wrapped picture from the Stats shown, saves it in your Pictures
    /// folder (Pictures/Kickgate) and opens it.
    pub(super) fn make_wrapped(&mut self) {
        let Some(v) = self.stats_view.as_ref() else { return };
        if v.stats.plays == 0 {
            return self.toast("Listen to a few songs first");
        }
        let period = match self.ui.get_stats_range().as_str() {
            "28" => "Last 4 weeks",
            "182" => "Last 6 months",
            "365" => "This year",
            _ => "All time",
        }
        .to_string();
        let songs: Vec<(String, String, Option<String>)> = v.tracks.iter().take(5).map(|r| (r.name.clone(), r.artist.clone(), r.cover.clone())).collect();
        let artists: Vec<String> = v.artist_rows.iter().take(5).map(|r| r.name.clone()).collect();
        let (minutes, n_songs, n_artists, streak) = (v.stats.minutes, v.stats.songs, v.stats.artists, v.stats.streak_days);
        self.ui.set_wrapped_busy(true);
        let http = self.http.clone();
        self.ctx.spawn(async move {
            // covers for the top songs (a song without one gets a plain square)
            let mut rows = Vec::new();
            for (title, sub, cover) in songs {
                let mut img = None;
                if let Some(url) = cover {
                    if let Ok(r) = http.get(covers::source_for(&url, covers::BIG)).send().await {
                        if let Ok(b) = r.bytes().await {
                            img = image::load_from_memory(&b).ok();
                        }
                    }
                }
                rows.push(crate::wrapped::Row { title, sub, cover: img });
            }
            let summary = crate::wrapped::Summary { period, minutes, songs: n_songs, artists: n_artists, streak, top_songs: rows, top_artists: artists };
            let res = tokio::task::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
                let img = crate::wrapped::render(&summary);
                let dir = dirs::picture_dir().or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir).join("Kickgate");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let path = dir.join(format!("kickgate-wrapped-{}.png", chrono::Local::now().format("%Y-%m-%d")));
                img.save(&path).map_err(|e| e.to_string())?;
                Ok(path)
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            later(move |app| {
                app.ui.set_wrapped_busy(false);
                match res {
                    Ok(path) => {
                        let p = path.display().to_string();
                        app.toast(&format!("Saved to {p}"));
                        if let Err(e) = kickgate_backend::open_in_system(&p) {
                            eprintln!("[wrapped] {e}");
                        }
                    }
                    Err(e) => app.toast(&format!("Could not make the picture: {e}")),
                }
            });
        });
    }
}
