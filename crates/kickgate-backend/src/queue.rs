//! What plays now, what plays next and what played before: the player's brain,
//! without any window or sound. The native window owns one [`Queue`], feeds it
//! clicks and what Spotify's player reports, and carries out the [`Action`]
//! that comes back (start a song, pause, seek...).

use crate::spotify::UiTrack;

/// What the window should tell Spotify's player to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Nothing,
    Play { uri: String, position_ms: u32 },
    Pause,
    Resume,
    Seek(u32),
    /// The queue ran dry: fetch more songs like the last one (radio) if wanted.
    OutOfSongs,
}

#[derive(Default)]
pub struct Queue {
    pub current: Option<UiTrack>,
    pub upcoming: Vec<UiTrack>,
    pub history: Vec<UiTrack>,
    pub position_ms: u32,
    pub playing: bool,
    pub repeat: bool,
    pub shuffle: bool,
    /// Where the music comes from, shown above the title ("Liked Songs", "Flow · your taste").
    pub source: String,
    /// Last position Spotify reported for the current song (to notice its end).
    last_reported: u32,
    /// Seconds past the song's end without word from Spotify.
    overrun: u8,
    /// Upcoming songs in their original order (to undo shuffle).
    unshuffled: Option<Vec<UiTrack>>,
}

impl Queue {
    /// Plays `list` from `start`; the rest becomes "Up next".
    pub fn play_list(&mut self, list: Vec<UiTrack>, start: usize, source: &str, shuffle_seed: u64) -> Action {
        if list.is_empty() {
            return Action::Nothing;
        }
        let start = start.min(list.len() - 1);
        if let Some(cur) = self.current.take() {
            self.history.push(cur);
        }
        let mut rest: Vec<UiTrack> = list[start + 1..].to_vec();
        self.unshuffled = None;
        if self.shuffle {
            self.unshuffled = Some(rest.clone());
            rest = shuffled(rest, shuffle_seed);
        }
        self.upcoming = rest;
        self.source = source.to_string();
        self.start(list[start].clone())
    }

    fn start(&mut self, t: UiTrack) -> Action {
        let uri = t.uri.clone();
        self.current = Some(t);
        self.position_ms = 0;
        self.last_reported = 0;
        self.overrun = 0;
        self.playing = true;
        Action::Play { uri, position_ms: 0 }
    }

    /// Next song. `auto` = the song ended by itself (repeat then replays it).
    pub fn next(&mut self, auto: bool) -> Action {
        let Some(cur) = self.current.clone() else { return Action::Nothing };
        if auto && self.repeat {
            return self.start(cur);
        }
        if self.upcoming.is_empty() {
            self.playing = false;
            self.position_ms = 0;
            return Action::OutOfSongs;
        }
        let t = self.upcoming.remove(0);
        if let Some(list) = self.unshuffled.as_mut() {
            list.retain(|x| x.id != t.id);
        }
        self.history.push(cur);
        self.start(t)
    }

    /// Back to the start of the song, or the previous song in the first 3 seconds.
    pub fn prev(&mut self) -> Action {
        let Some(cur) = self.current.clone() else { return Action::Nothing };
        if self.position_ms > 3000 || self.history.is_empty() {
            self.position_ms = 0;
            return Action::Seek(0);
        }
        let t = self.history.pop().expect("checked above");
        // also in the unshuffled order, or turning shuffle off would lose it
        if let Some(list) = self.unshuffled.as_mut() {
            list.insert(0, cur.clone());
        }
        self.upcoming.insert(0, cur);
        self.start(t)
    }

    pub fn toggle(&mut self) -> Action {
        if self.current.is_none() {
            return Action::Nothing;
        }
        self.playing = !self.playing;
        if self.playing { Action::Resume } else { Action::Pause }
    }

    pub fn seek(&mut self, position_ms: u32) -> Action {
        let Some(cur) = &self.current else { return Action::Nothing };
        self.position_ms = position_ms.min(cur.duration_ms);
        Action::Seek(self.position_ms)
    }

    /// Plays a song from "Up next" right away (the songs before it stay queued).
    pub fn jump_to(&mut self, index: usize) -> Action {
        if index >= self.upcoming.len() {
            return Action::Nothing;
        }
        let t = self.upcoming.remove(index);
        if let Some(list) = self.unshuffled.as_mut() {
            list.retain(|x| x.id != t.id);
        }
        if let Some(cur) = self.current.take() {
            self.history.push(cur);
        }
        self.start(t)
    }

    /// Plays a song from History again (`index` into `history`, oldest first).
    /// What was playing goes to History; Up next stays as it is.
    pub fn play_from_history(&mut self, index: usize) -> Action {
        if index >= self.history.len() {
            return Action::Nothing;
        }
        let t = self.history.remove(index);
        if let Some(cur) = self.current.take() {
            self.history.push(cur);
        }
        self.start(t)
    }

    pub fn remove_upcoming(&mut self, index: usize) {
        if index < self.upcoming.len() {
            let t = self.upcoming.remove(index);
            if let Some(list) = self.unshuffled.as_mut() {
                list.retain(|x| x.id != t.id);
            }
        }
    }

    /// Keeps only the upcoming songs `keep` says yes to (in both orders).
    pub fn retain_upcoming(&mut self, mut keep: impl FnMut(&UiTrack) -> bool) {
        self.upcoming.retain(|t| keep(t));
        if let Some(list) = self.unshuffled.as_mut() {
            list.retain(|t| keep(t));
        }
    }

    pub fn clear_upcoming(&mut self) {
        self.upcoming.clear();
        self.unshuffled = None;
    }

    /// Adds songs to the end of "Up next" (radio / Flow top-ups).
    pub fn extend(&mut self, songs: Vec<UiTrack>) {
        let known: std::collections::HashSet<String> =
            self.upcoming.iter().chain(self.current.iter()).map(|t| t.id.clone()).collect();
        let fresh: Vec<UiTrack> = songs.into_iter().filter(|t| !known.contains(&t.id)).collect();
        if let Some(list) = self.unshuffled.as_mut() {
            list.extend(fresh.iter().cloned());
        }
        self.upcoming.extend(fresh);
    }

    /// Shuffle on: "Up next" in a new random order. Off: back to the original order.
    pub fn set_shuffle(&mut self, on: bool, seed: u64) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.unshuffled = Some(self.upcoming.clone());
            self.upcoming = shuffled(std::mem::take(&mut self.upcoming), seed);
        } else if let Some(list) = self.unshuffled.take() {
            self.upcoming = list;
        }
    }

    /// Called every second while the app runs. Moves the clock on and, if Spotify
    /// stays quiet for 3 seconds after the song should have ended, moves on.
    pub fn tick(&mut self, ms: u32) -> Action {
        let Some(cur) = &self.current else { return Action::Nothing };
        if !self.playing {
            return Action::Nothing;
        }
        let dur = cur.duration_ms;
        self.position_ms = (self.position_ms + ms).min(dur.max(1));
        if dur > 0 && self.position_ms >= dur {
            self.overrun += 1;
            if self.overrun >= 3 {
                return self.next(true);
            }
        }
        Action::Nothing
    }

    /// What Spotify's player reports. `uri` is the song it has loaded.
    /// Spotify signals the end of a song by stopping at 0 right after being near the end.
    pub fn on_player_state(&mut self, uri: &str, paused: bool, position_ms: u32) -> Action {
        let Some(cur) = &self.current else { return Action::Nothing };
        if !uri.is_empty() && uri != cur.uri {
            // Spotify moved on by itself to the song we had next (a playlist it plays
            // as a whole): follow it instead of starting that song again
            // (only at the end of ours: right after "previous" the song we left is
            // next in line, and its late reports must not pull us back to it)
            let ending = cur.duration_ms > 0 && self.last_reported.max(self.position_ms) + 5000 > cur.duration_ms;
            if ending && self.upcoming.first().is_some_and(|t| t.uri == uri) && !self.repeat {
                let t = self.upcoming.remove(0);
                if let Some(list) = self.unshuffled.as_mut() {
                    list.retain(|x| x.id != t.id);
                }
                if let Some(cur) = self.current.take() {
                    self.history.push(cur);
                }
                self.current = Some(t);
                self.last_reported = position_ms;
                self.overrun = 0;
                self.playing = !paused;
                self.position_ms = position_ms;
            }
            return Action::Nothing; // otherwise an old song's late report
        }
        let dur = cur.duration_ms;
        let near_end = dur > 0 && self.last_reported.max(self.position_ms) + 4000 > dur;
        if paused && (position_ms == 0 || position_ms + 1500 >= dur) && near_end {
            return self.next(true);
        }
        self.last_reported = position_ms;
        self.overrun = 0;
        self.playing = !paused;
        self.position_ms = position_ms;
        Action::Nothing
    }
}

fn shuffled(list: Vec<UiTrack>, seed: u64) -> Vec<UiTrack> {
    let items: Vec<kickgate_core::shuffle::Item> = list
        .iter()
        .map(|t| kickgate_core::shuffle::Item { id: t.id.clone(), artist: t.artists.first().map(|a| a.id.clone()).unwrap_or_default() })
        .collect();
    let order = kickgate_core::shuffle::shuffle(&items, seed);
    let mut by_id: std::collections::HashMap<String, UiTrack> = list.into_iter().map(|t| (t.id.clone(), t)).collect();
    order.into_iter().filter_map(|id| by_id.remove(&id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(n: u32) -> UiTrack {
        UiTrack {
            id: format!("sp-{n}"),
            uri: format!("spotify:track:{n}"),
            name: format!("Song {n}"),
            artists: vec![],
            album: String::new(),
            duration_ms: 10_000,
            cover_url: None,
            isrc: None,
        }
    }

    #[test]
    fn history_song_plays_again_and_up_next_stays() {
        let mut q = Queue::default();
        q.play_list((1..=4).map(song).collect(), 0, "x", 1);
        q.next(false);
        q.next(false); // history 1, 2; playing 3; up next 4
        assert!(matches!(q.play_from_history(0), Action::Play { .. }));
        assert_eq!(q.current.as_ref().unwrap().id, "sp-1");
        assert_eq!(q.history.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["sp-2", "sp-3"]);
        assert_eq!(q.upcoming.len(), 1);
        assert_eq!(q.play_from_history(9), Action::Nothing);
    }

    #[test]
    fn plays_from_the_clicked_song_and_queues_the_rest() {
        let mut q = Queue::default();
        let a = q.play_list((1..=4).map(song).collect(), 1, "Test", 1);
        assert_eq!(a, Action::Play { uri: "spotify:track:2".into(), position_ms: 0 });
        assert_eq!(q.upcoming.len(), 2);
        assert_eq!(q.next(false), Action::Play { uri: "spotify:track:3".into(), position_ms: 0 });
        assert_eq!(q.history.len(), 1);
    }

    #[test]
    fn previous_restarts_after_three_seconds_otherwise_goes_back() {
        let mut q = Queue::default();
        q.play_list((1..=3).map(song).collect(), 0, "", 1);
        q.next(false);
        q.position_ms = 5000;
        assert_eq!(q.prev(), Action::Seek(0));
        assert_eq!(q.prev(), Action::Play { uri: "spotify:track:1".into(), position_ms: 0 });
        assert!(q.playing, "the previous song plays even if the current one was paused");
        assert_eq!(q.upcoming[0].id, "sp-2");
    }

    #[test]
    fn songs_stay_queued_when_shuffle_goes_off_after_previous_or_jump() {
        let mut q = Queue::default();
        q.play_list((1..=5).map(song).collect(), 0, "", 1);
        q.next(false); // plays 2
        q.set_shuffle(true, 7);
        q.prev(); // back to 1, 2 queued again
        let jumped = q.upcoming.iter().position(|t| t.id == "sp-4").unwrap();
        q.jump_to(jumped); // plays 4
        q.set_shuffle(false, 0);
        let ids: Vec<&str> = q.upcoming.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["sp-2", "sp-3", "sp-5"]);
    }

    #[test]
    fn follows_spotify_when_it_moves_on_to_our_next_song() {
        let mut q = Queue::default();
        q.play_list((1..=3).map(song).collect(), 0, "", 1);
        // early on, a report of the next song is ignored (a late one, after "previous")
        q.on_player_state("spotify:track:2", false, 500);
        assert_eq!(q.current.as_ref().unwrap().id, "sp-1");
        q.on_player_state("spotify:track:1", false, 8000);
        assert_eq!(q.on_player_state("spotify:track:2", false, 500), Action::Nothing);
        assert_eq!(q.current.as_ref().unwrap().id, "sp-2");
        assert_eq!(q.upcoming.len(), 1);
        // a stray report of some other song changes nothing
        assert_eq!(q.on_player_state("spotify:track:9", false, 500), Action::Nothing);
        assert_eq!(q.current.as_ref().unwrap().id, "sp-2");
    }

    #[test]
    fn spotify_stopping_at_zero_near_the_end_means_next_song() {
        let mut q = Queue::default();
        q.play_list((1..=2).map(song).collect(), 0, "", 1);
        q.on_player_state("spotify:track:1", false, 8000);
        assert_eq!(q.on_player_state("spotify:track:1", true, 0), Action::Play { uri: "spotify:track:2".into(), position_ms: 0 });
    }

    #[test]
    fn pausing_in_the_middle_is_not_the_end() {
        let mut q = Queue::default();
        q.play_list((1..=2).map(song).collect(), 0, "", 1);
        q.on_player_state("spotify:track:1", false, 3000);
        assert_eq!(q.on_player_state("spotify:track:1", true, 3000), Action::Nothing);
        assert!(!q.playing);
    }

    #[test]
    fn quiet_player_after_the_end_still_moves_on() {
        let mut q = Queue::default();
        q.play_list((1..=2).map(song).collect(), 0, "", 1);
        q.position_ms = 10_000;
        assert_eq!(q.tick(1000), Action::Nothing);
        assert_eq!(q.tick(1000), Action::Nothing);
        assert!(matches!(q.tick(1000), Action::Play { .. }));
    }

    #[test]
    fn repeat_replays_and_empty_queue_asks_for_more() {
        let mut q = Queue::default();
        q.play_list(vec![song(1)], 0, "", 1);
        q.repeat = true;
        assert_eq!(q.next(true), Action::Play { uri: "spotify:track:1".into(), position_ms: 0 });
        q.repeat = false;
        assert_eq!(q.next(true), Action::OutOfSongs);
    }

    #[test]
    fn shuffle_off_restores_the_order() {
        let mut q = Queue::default();
        q.play_list((1..=20).map(song).collect(), 0, "", 1);
        let before: Vec<String> = q.upcoming.iter().map(|t| t.id.clone()).collect();
        q.set_shuffle(true, 42);
        q.set_shuffle(false, 0);
        let after: Vec<String> = q.upcoming.iter().map(|t| t.id.clone()).collect();
        assert_eq!(before, after);
    }
}
