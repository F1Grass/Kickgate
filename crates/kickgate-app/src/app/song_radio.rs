//! Song radio: after a song from Home or search, and when any list runs out,
//! Kickgate keeps playing songs like it. The songs are picked in Rust
//! (kickgate-backend radio_build: ListenBrainz, Spotify, your playlists and
//! what Kickgate learned about you).

use super::*;
use kickgate_backend::radio_build::{RadioRequest, UiPlaylist};

pub(crate) struct SongRadio {
    /// the song the radio started from: later songs keep its style, so the
    /// radio doesn't drift one step at a time
    pub seed: UiTrack,
    pub loading: bool,
}

/// How many of your playlists the radio looks at (like the web window).
const PLAYLISTS_LOOKED_AT: usize = 12;

impl App {
    /// Plays one song, then songs like it.
    pub(super) fn play_song_radio(&mut self, t: UiTrack) {
        let label = format!("Radio · {}", t.name);
        self.play_list(vec![t.clone()], 0, &label, false);
        if self.queue.current.as_ref().is_some_and(|c| c.id == t.id) {
            self.start_song_radio(t, false);
        }
    }

    /// Songs like `seed` come next (the "Start radio" menu line, or a list that ran out).
    pub(super) fn start_song_radio(&mut self, seed: UiTrack, then_next: bool) {
        if seed.uri.is_empty() || !self.connected {
            return;
        }
        self.flow.active = false;
        self.queue.clear_upcoming();
        self.queue.source = format!("Radio · {}", seed.name);
        self.song_radio = Some(SongRadio { seed: seed.clone(), loading: false });
        self.radio_fetch(seed, None, 20, then_next);
        self.refresh_player();
    }

    /// The queue ran out (not Flow): keep going with songs like the last one.
    pub(super) fn radio_continue(&mut self) {
        let Some(cur) = self.queue.current.clone() else { return };
        match &self.song_radio {
            Some(r) if r.loading => {}
            Some(r) => {
                let seed = r.seed.clone();
                self.radio_fetch(cur, Some(seed), 15, true);
            }
            None => self.start_song_radio(cur, true),
        }
    }

    /// Few songs left in a radio: add more like the one playing now.
    pub(super) fn radio_top_up(&mut self) {
        let Some(r) = &self.song_radio else { return };
        if r.loading || self.queue.upcoming.len() > 3 {
            return;
        }
        let seed = r.seed.clone();
        let Some(cur) = self.queue.current.clone() else { return };
        self.radio_fetch(cur, Some(seed), 15, false);
    }

    fn radio_fetch(&mut self, seed: UiTrack, anchor: Option<UiTrack>, limit: usize, then_next: bool) {
        if self.demo {
            return;
        }
        if let Some(r) = self.song_radio.as_mut() {
            r.loading = true;
        }
        let radio_id = self.song_radio.as_ref().map(|r| r.seed.id.clone()).unwrap_or_default();
        // your playlists: the ones opened before are known; the others are read now
        let wanted: Vec<String> = std::iter::once("liked".to_string())
            .chain(self.playlists.iter().filter(|p| p.id != "liked").take(PLAYLISTS_LOOKED_AT).map(|p| p.id.clone()))
            .collect();
        let known: HashMap<String, Vec<UiTrack>> = wanted.iter().filter_map(|id| self.playlist_cache.get(id).map(|l| (id.clone(), l.clone()))).collect();
        let missing: Vec<String> = wanted.iter().filter(|id| !known.contains_key(*id)).cloned().collect();
        let mut exclude: Vec<String> = self.queue.history.iter().chain(self.queue.current.iter()).chain(self.queue.upcoming.iter()).map(|t| t.id.clone()).collect();
        exclude.truncate(500);
        let allowlist = self.allowlist();
        let top_artists = self.top_artists.clone();
        let seed_artist = seed.artists.first().map(|a| a.id.clone());
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            // read the missing playlists side by side, but wait at most 5 seconds
            let jobs: Vec<_> = missing
                .into_iter()
                .map(|id| {
                    let c = ctx.clone();
                    tokio::spawn(async move { (id.clone(), kickgate_backend::library::playlist_tracks(&c, &id).await) })
                })
                .collect();
            let mut read: Vec<(String, Vec<UiTrack>)> = Vec::new();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            for job in jobs {
                if let Ok(Ok((id, Ok(list)))) = tokio::time::timeout_at(deadline, job).await {
                    read.push((id, list));
                }
            }
            let top = match top_artists {
                Some(t) => t,
                None => top_artists_of(&ctx).await,
            };
            let mut liked = Vec::new();
            let mut lists = Vec::new();
            for (id, list) in known.iter().map(|(a, b)| (a.clone(), b.clone())).chain(read.iter().cloned()) {
                if id == "liked" {
                    liked = list.into_iter().take(500).collect();
                } else {
                    lists.push(UiPlaylist { tracks: list });
                }
            }
            let req = RadioRequest {
                seed,
                anchor,
                playlists: lists,
                liked,
                top_artists: top.clone(),
                exclude,
                allowlist,
                seed_artist,
                limit,
            };
            let res = kickgate_backend::radio_build::radio_build(ctx.clone(), ctx.player(), ctx.storage(), ctx.features(), req).await;
            later(move |app| {
                for (id, list) in read {
                    app.playlist_cache.entry(id).or_insert(list);
                }
                app.top_artists = Some(top);
                // the radio was stopped or another one started meanwhile
                let same = app.song_radio.as_ref().is_some_and(|r| r.seed.id == radio_id);
                if !same {
                    return;
                }
                if let Some(r) = app.song_radio.as_mut() {
                    r.loading = false;
                }
                match res {
                    Ok(r) => {
                        if r.need_token && !app.token_warned {
                            app.token_warned = true;
                            app.toast("For a better radio, add your free ListenBrainz token in the old window's Settings");
                        }
                        let songs: Vec<UiTrack> = r
                            .songs
                            .into_iter()
                            .map(|s| {
                                app.why.insert(s.id.clone(), s.why.join(" · "));
                                UiTrack { id: s.id, uri: s.uri, name: s.name, artists: s.artists, album: s.album, duration_ms: s.duration_ms, cover_url: s.cover_url, isrc: None }
                            })
                            .collect();
                        let known: HashSet<String> = app.queue.upcoming.iter().chain(app.queue.history.iter()).chain(app.queue.current.iter()).map(|t| t.id.clone()).collect();
                        let songs: Vec<UiTrack> = songs.into_iter().filter(|t| !app.hidden(t) && !known.contains(&t.id)).collect();
                        if songs.is_empty() {
                            app.toast("Could not find similar songs");
                        } else {
                            let ended = app.queue.upcoming.is_empty() && !app.queue.playing;
                            app.queue.extend(songs);
                            if then_next && ended {
                                app.listen.ended = "end";
                                let a = app.queue.next(false);
                                app.act(a);
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("[radio] {e}");
                        app.toast("Could not find similar songs");
                    }
                }
                app.refresh_player();
            });
        });
    }
}

/// Your most played artists on Spotify (the radio prefers them a little).
async fn top_artists_of(ctx: &Ctx) -> Vec<String> {
    let res = async {
        let api = Api::new(ctx).await?;
        api.get::<serde_json::Value>("/me/top/artists?limit=50&time_range=medium_term").await
    }
    .await;
    match res {
        Ok(v) => v
            .get("items")
            .and_then(|i| i.as_array())
            .map(|a| a.iter().filter_map(|x| x.get("id").and_then(|i| i.as_str()).map(String::from)).collect())
            .unwrap_or_default(),
        Err(e) => {
            eprintln!("[radio] top artists: {e}");
            Vec::new()
        }
    }
}
