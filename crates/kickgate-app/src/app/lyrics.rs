//! Synced lyrics in the full screen view (from LRCLIB, see kickgate_backend::lyrics).

use super::*;
use kickgate_backend::lyrics::Lyrics;
use kickgate_core::lyrics::current;

/// Lines shown before and after the one being sung.
const BEFORE: usize = 2;
const AFTER: usize = 4;

#[derive(Default)]
pub(super) struct LyricsState {
    /// looked up before: song id -> lyrics (None = LRCLIB has none)
    cache: HashMap<String, Option<Lyrics>>,
    asked: HashSet<String>,
    /// the position last reported by the queue, and when it was seen
    mark: (u32, Option<std::time::Instant>),
    shown_key: (String, Option<usize>),
}

impl App {
    pub(super) fn lyrics_toggle(&mut self) {
        let on = !self.ui.get_lyrics_on();
        self.ui.set_lyrics_on(on);
        self.save_lyrics_setting(on);
        self.lyrics_state.shown_key = Default::default();
        self.lyrics_tick();
    }

    /// Runs 4 times a second: fetches lyrics for a new song and moves the highlight.
    pub(super) fn lyrics_tick(&mut self) {
        if !self.ui.get_full_open() || !self.ui.get_lyrics_on() {
            return;
        }
        let Some(t) = self.queue.current.clone() else {
            return self.lyrics_show(Vec::new(), 0, "");
        };
        if self.world.station.is_some() {
            return self.lyrics_show(Vec::new(), 0, "");
        }
        let Some(found) = self.lyrics_state.cache.get(&t.id).cloned() else {
            self.lyrics_fetch(&t);
            return self.lyrics_show(Vec::new(), 0, "Looking for lyrics…");
        };
        let Some(ly) = found else {
            return self.lyrics_show(Vec::new(), 0, "No lyrics found for this song.");
        };
        if ly.instrumental {
            return self.lyrics_show(Vec::new(), 0, "Instrumental");
        }
        if ly.synced.is_empty() {
            // only plain lyrics: shown as they are, without a highlight
            let lines: Vec<SharedString> = ly.plain.lines().take(40).map(|l| l.into()).collect();
            return self.lyrics_show(lines, -1, "These lyrics have no timing, so they don't follow the song.");
        }
        let pos = self.lyrics_position();
        let at = current(&ly.synced, pos);
        if self.lyrics_state.shown_key == (t.id.clone(), at) {
            return;
        }
        self.lyrics_state.shown_key = (t.id.clone(), at);
        let i = at.unwrap_or(0);
        let from = i.saturating_sub(BEFORE);
        let to = (i + AFTER + 1).min(ly.synced.len());
        let lines: Vec<SharedString> = ly.synced[from..to].iter().map(|l| if l.text.is_empty() { "♪".into() } else { l.text.clone().into() }).collect();
        let hl = if at.is_some() { (i - from) as i32 } else { -1 };
        self.lyrics_show(lines, hl, "");
    }

    /// Where the song is now: the queue's last position plus the time since then.
    fn lyrics_position(&mut self) -> u32 {
        let now = std::time::Instant::now();
        let st = &mut self.lyrics_state;
        if st.mark.0 != self.queue.position_ms || st.mark.1.is_none() {
            st.mark = (self.queue.position_ms, Some(now));
        }
        let since = st.mark.1.map(|t| now.duration_since(t).as_millis() as u32).unwrap_or(0);
        if self.queue.playing {
            // the queue's clock moves once a second; never run more than a second ahead of it
            st.mark.0 + since.min(1000)
        } else {
            st.mark.0
        }
    }

    fn lyrics_show(&mut self, lines: Vec<SharedString>, highlight: i32, note: &str) {
        self.ui.set_lyrics(ModelRc::new(VecModel::from(lines)));
        self.ui.set_lyrics_at(highlight);
        self.ui.set_lyrics_note(note.into());
    }

    fn lyrics_fetch(&mut self, t: &UiTrack) {
        if !self.lyrics_state.asked.insert(t.id.clone()) {
            return;
        }
        if self.demo {
            // made-up lines for screenshots (nothing is asked from the internet)
            let lrc: String = ["Streetlights hum a quiet tune", "We drive until the morning comes", "Windows down and nothing said", "The radio is all we need", "Hold the wheel, hold on to me", "Another mile, another dream", "Glass and rivers, gold and grey", "We'll find the words another day"]
                .iter()
                .enumerate()
                .map(|(i, l)| format!("[00:{:02}.00]{l}\n", 2 + i * 5))
                .collect();
            let ly = Lyrics { synced: kickgate_core::lyrics::parse_lrc(&lrc), plain: String::new(), instrumental: false };
            self.lyrics_state.cache.insert(t.id.clone(), Some(ly));
            return;
        }
        let (id, title, album, dur) = (t.id.clone(), t.name.clone(), t.album.clone(), t.duration_ms);
        let artist = t.artists.first().map(|a| a.name.clone()).unwrap_or_default();
        self.ctx.spawn(async move {
            let res = kickgate_backend::lyrics::fetch(&artist, &title, &album, dur).await;
            later(move |app| {
                match res {
                    Ok(found) => {
                        app.lyrics_state.cache.insert(id, found);
                    }
                    Err(e) => {
                        eprintln!("[lyrics] {e}");
                        // try again next time the song plays
                        app.lyrics_state.asked.remove(&id);
                        app.lyrics_state.cache.insert(id, None);
                    }
                }
                app.lyrics_state.shown_key = Default::default();
                app.lyrics_tick();
            });
        });
    }
}
