//! The native window's controller: keeps what is on screen, answers clicks,
//! starts background work and carries out what the player queue decides.
//!
//! Everything here runs on the UI thread. Background work (Spotify, covers)
//! runs on the tokio runtime and comes back with [`later`].

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use kickgate_backend::filters::Snapshot;
use kickgate_backend::library::Playlist;
use kickgate_backend::queue::{Action, Queue};
use kickgate_backend::spotify::{Api, UiTrack};
use kickgate_backend::Ctx;
use kickgate_core::source::MusicSource;
use serde_json::json;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::covers::{self, Covers};
use crate::model;
use crate::webplayer::{Event, WebPlayer};
use crate::{AppWindow, Choice, MixCard, MixRow, Page, PlaylistItem, PlaylistRow, Song};

mod flow_page;
mod menu;
mod settings;
mod song_radio;
mod stats;
mod viz;
mod world;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the app, on the UI thread.
pub fn with_app(f: impl FnOnce(&mut App) + 'static) {
    APP.with(|a| {
        if let Ok(mut guard) = a.try_borrow_mut() {
            if let Some(app) = guard.as_mut() {
                f(app);
            }
        } else {
            // called while the app is busy (should not happen): try again right after
            slint::Timer::single_shot(Duration::ZERO, move || with_app(f));
        }
    })
}

/// Comes back to the UI thread from background work.
pub fn later(f: impl FnOnce(&mut App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with_app(f));
}

const MOODS: &[(&str, &str)] = &[("any", "Any mood"), ("chill", "Chill"), ("energy", "Energy"), ("focus", "Focus"), ("party", "Party"), ("discover", "Discover")];
const STYLES: &[&str] = &[
    "pop", "rock", "hip hop", "electronic", "house", "techno", "r&b", "jazz", "indie rock", "lo-fi hip hop", "metal", "drum and bass", "k-pop",
    "reggaeton", "afrobeats", "classical", "ambient", "punk rock", "trap", "synthwave", "soul", "funk", "country", "folk",
];

/// One "Made for you" tile.
#[derive(Clone)]
struct Card {
    title: String,
    subtitle: String,
    label: &'static str,
    tracks: Vec<UiTrack>,
    /// starts Flow in the Discover mood instead of playing `tracks`
    discover: bool,
}

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
}

#[derive(Default)]
struct Home {
    mixes: Vec<(String, Vec<UiTrack>)>,
    /// Kickgate's other mixes: one per style you listen to, and new songs from your artists
    extra: Vec<kickgate_backend::made_for_you::ExtraMix>,
    /// most played + Liked Songs (style mixes and the Discover tile are made from it)
    pool: Vec<UiTrack>,
    /// the "Made for you" tiles as shown, in order (what a click plays)
    cards: Vec<Card>,
    on_repeat: Vec<UiTrack>,
    recent: Vec<UiTrack>,
    /// the newest Liked Songs (for Flow's "my taste" and your own styles)
    liked: Vec<UiTrack>,
}

#[derive(Default)]
struct Flow {
    active: bool,
    loading: bool,
    mood: String,
    /// "taste", "random" or "pick" (then `genre` is the style, if one is chosen)
    mode: String,
    genre: String,
    recent_styles: Vec<String>,
    /// every genre for the style picker (asked once)
    genres: Option<Vec<String>>,
    genres_asked: bool,
    /// styles worked out from what you listen to (asked when Flow opens)
    mine: kickgate_backend::genres::MyStyles,
    mine_asked: bool,
    query: String,
    /// the choice changed: the next songs that arrive replace Up next
    replace: bool,
}

impl Flow {
    /// "taste", "random" or a genre: what Flow plays now
    fn style(&self) -> String {
        match self.mode.as_str() {
            "random" => "random".into(),
            "pick" if !self.genre.is_empty() => self.genre.clone(),
            _ => "taste".into(),
        }
    }
}

#[derive(Default)]
struct Listen {
    track: Option<UiTrack>,
    played_ms: u32,
    ended: &'static str,
    source: String,
}

pub struct App {
    pub ui: AppWindow,
    ctx: Ctx,
    http: Arc<reqwest::Client>,
    covers: Covers,
    covers_dirty: bool,
    player: Option<WebPlayer>,
    /// Tidal's own web player, for Tidal keys that can't stream to Kickgate directly
    tidal_web: Option<crate::tidalweb::TidalWeb>,
    tidal_web_ready: bool,
    /// the Tidal page is shown as a login window right now
    tidal_login_shown: bool,
    /// what Tidal's web player says it plays, e.g. "FLAC 24-bit/96 kHz"
    tidal_quality: Option<String>,
    /// a Tidal song waiting for the web player to load / for the Tidal login
    tidal_pending: Option<serde_json::Value>,
    /// a world radio command waiting for the hidden page to start (Tidal mode
    /// starts the page only when a station is played)
    pending_stream: Option<serde_json::Value>,
    device_id: Option<String>,
    transferred: bool,
    connected: bool,
    queue: Queue,
    why: HashMap<String, String>,
    liked: HashSet<String>,
    filter: Snapshot,
    home: Home,
    playlists: Vec<Playlist>,
    playlist_songs: Vec<UiTrack>,
    search_query: String,
    search_songs: Vec<UiTrack>,
    search_playlists: Vec<Playlist>,
    /// songs of playlists opened before, so opening them again is instant
    playlist_cache: HashMap<String, Vec<UiTrack>>,
    /// the rows on screen, changed in place (new pages are appended)
    playlist_model: Rc<VecModel<Song>>,
    /// covers that arrived since the screens were last updated
    new_covers: HashSet<String>,
    open_playlist: String,
    flow: Flow,
    world: world::World,
    song_radio: Option<song_radio::SongRadio>,
    /// your most played artists on Spotify (asked once, for the radio)
    top_artists: Option<Vec<String>>,
    token_warned: bool,
    menu_song: Option<UiTrack>,
    stats_view: Option<kickgate_backend::filters::StatsView>,
    stats_sp: Option<serde_json::Value>,
    volume_dirty: bool,
    viz: viz::Viz,
    listen: Listen,
    toast_until: Option<std::time::Instant>,
    demo: bool,
    _timers: Vec<slint::Timer>,
}

pub fn start(ui: AppWindow, ctx: Ctx, demo: bool) {
    let app = App {
        ui: ui.clone_strong(),
        ctx,
        http: Arc::new(reqwest::Client::builder().timeout(Duration::from_secs(20)).build().expect("http client")),
        covers: Covers::default(),
        covers_dirty: false,
        player: None,
        tidal_web: None,
        tidal_web_ready: false,
        tidal_login_shown: false,
        tidal_quality: None,
        tidal_pending: None,
        pending_stream: None,
        device_id: None,
        transferred: false,
        connected: false,
        queue: Queue::default(),
        why: HashMap::new(),
        liked: HashSet::new(),
        filter: kickgate_backend::filters::filter_snapshot(),
        home: Home::default(),
        playlists: Vec::new(),
        playlist_songs: Vec::new(),
        search_query: String::new(),
        search_songs: Vec::new(),
        search_playlists: Vec::new(),
        playlist_cache: HashMap::new(),
        playlist_model: Rc::new(VecModel::default()),
        new_covers: HashSet::new(),
        open_playlist: String::new(),
        flow: Flow { mood: "any".into(), mode: "taste".into(), ..Default::default() },
        world: world::World::default(),
        song_radio: None,
        top_artists: None,
        token_warned: false,
        menu_song: None,
        stats_view: None,
        stats_sp: None,
        volume_dirty: false,
        viz: viz::Viz::default(),
        listen: Listen::default(),
        toast_until: None,
        demo,
        _timers: Vec::new(),
    };
    APP.with(|a| *a.borrow_mut() = Some(app));
    wire(&ui);
    kickgate_backend::tidal_player::set_listener(|e| later(move |app| app.on_tidal_event(e)));
    with_app(move |app| {
        app.load_settings();
        app.load_flow_prefs();
        app.world_load_favs();
        app.static_texts();
        app.start_timers();
        if demo {
            crate::demo::fill(app);
        } else {
            app.boot();
        }
    });
}

/// Connects every button of the window to the app.
fn wire(ui: &AppWindow) {
    ui.on_go(|p| with_app(move |app| app.go(p)));
    ui.on_open(|id| with_app(move |app| app.open_playlist(id.to_string())));
    ui.on_search(|q| with_app(move |app| app.search(q.to_string())));
    ui.on_play_search(|i| with_app(move |app| {
        if let Some(t) = app.search_songs.get(i as usize).cloned() {
            app.play_song_radio(t)
        }
    }));
    ui.on_like_search(|i| with_app(move |app| {
        if let Some(t) = app.search_songs.get(i as usize).cloned() {
            app.like(&t)
        }
    }));
    ui.on_search_row_shown(|_i| with_app(move |app| app.fetch_covers()));
    ui.on_flow_toggle(|| with_app(move |app| app.flow_toggle()));
    ui.on_pick_mood(|id| with_app(move |app| app.pick_mood(id.to_string())));
    ui.on_pick_style(|id| with_app(move |app| app.pick_style(id.to_string())));
    ui.on_play_mix(|i| with_app(move |app| app.play_mix(i as usize)));
    // a single song from Home or search plays with songs like it after it (like the web window)
    ui.on_play_on_repeat(|i| with_app(move |app| {
        let list: Vec<UiTrack> = app.home.on_repeat.iter().filter(|t| !app.hidden(t)).take(9).cloned().collect();
        if let Some(t) = list.get(i as usize).cloned() {
            app.play_song_radio(t)
        }
    }));
    ui.on_play_recent(|i| with_app(move |app| {
        let list: Vec<UiTrack> = app.home.recent.iter().filter(|t| !app.hidden(t)).take(9).cloned().collect();
        if let Some(t) = list.get(i as usize).cloned() {
            app.play_song_radio(t)
        }
    }));
    ui.on_play_playlist(|i| with_app(move |app| {
        if app.playlist_songs.is_empty() {
            // someone else's playlist: Spotify hides its songs, but can still play it
            return app.play_locked_playlist();
        }
        let list = app.playlist_songs.clone();
        let name = app.ui.get_playlist_title().to_string();
        app.play_list(list, i as usize, &name, false)
    }));
    ui.on_playlist_row_shown(|i| with_app(move |app| app.playlist_row_shown(i.max(0) as usize)));
    ui.on_like_playlist_song(|i| with_app(move |app| {
        if let Some(t) = app.playlist_songs.get(i as usize).cloned() {
            app.like(&t)
        }
    }));
    // while a world radio station is on, the player buttons work on the station
    ui.on_toggle(|| with_app(move |app| {
        if app.world.station.is_some() {
            return app.world_toggle();
        }
        let a = app.queue.toggle();
        app.act(a)
    }));
    ui.on_next(|| with_app(move |app| {
        if app.world.station.is_some() {
            return app.world_step(1);
        }
        app.listen.ended = "next";
        let a = app.queue.next(false);
        app.act(a)
    }));
    ui.on_prev(|| with_app(move |app| {
        if app.world.station.is_some() {
            return app.world_step(-1);
        }
        let a = app.queue.prev();
        app.act(a)
    }));
    ui.on_seek(|ms| with_app(move |app| { let a = app.queue.seek(ms.max(0) as u32); app.act(a) }));
    ui.on_set_shuffle(|on| with_app(move |app| {
        // the same button is "Stop the radio" while a station is on
        if app.world.station.is_some() {
            return app.world_stop();
        }
        app.queue.set_shuffle(on, seed());
        app.refresh_player()
    }));
    ui.on_set_repeat(|on| with_app(move |app| { app.queue.repeat = on; app.refresh_player() }));
    ui.on_like_current(|| with_app(move |app| {
        if let Some(st) = app.world.station.clone() {
            return app.world_fav(&st.id);
        }
        if let Some(t) = app.queue.current.clone() {
            app.like(&t)
        }
    }));
    ui.on_play_queued(|i| with_app(move |app| { app.listen.ended = "next"; let a = app.queue.jump_to(i as usize); app.act(a) }));
    ui.on_remove_queued(|i| with_app(move |app| { app.queue.remove_upcoming(i as usize); app.refresh_player() }));
    ui.on_clear_queue(|| with_app(move |app| { app.queue.clear_upcoming(); app.refresh_player() }));
    // full screen "now playing" view, in a full screen window
    ui.on_fullscreen(|| with_app(move |app| {
        app.ui.set_full_open(true);
        app.ui.window().set_fullscreen(true);
    }));
    ui.on_setup_link(|n| with_app(move |app| {
        if let Err(e) = kickgate_backend::setup::open_link(n.to_string()) {
            app.toast(&e)
        }
    }));
    ui.on_setup_connect(|id| with_app(move |app| app.setup_connect(id.to_string())));
    ui.on_close_full(|| with_app(move |app| {
        app.ui.set_full_open(false);
        app.ui.window().set_fullscreen(false);
    }));
    ui.on_volume_changed(|v| with_app(move |app| {
        app.cmd(json!({ "type": "volume", "value": v }));
        app.volume_dirty = true; // saved by the next tick, not on every pixel of a drag
    }));
    ui.on_pick_mode(|id| with_app(move |app| app.pick_mode(id.to_string())));
    ui.on_pick_genre(|id| with_app(move |app| app.pick_genre(id.to_string())));
    ui.on_clear_genre(|| with_app(move |app| app.pick_mode("taste".into())));
    ui.on_genre_search(|q| with_app(move |app| app.genre_search(q.to_string())));
    ui.on_flow_reroll(|| with_app(move |app| app.flow_refill()));
    ui.on_radio_search(|q| with_app(move |app| { app.world.name = q.trim().to_string(); app.world_search() }));
    ui.on_radio_pick_country(|id| with_app(move |app| { app.world.country = id.to_string(); app.world_search() }));
    ui.on_radio_pick_tag(|id| with_app(move |app| { app.world.tag = id.to_string(); app.world_search() }));
    ui.on_radio_play(|id| with_app(move |app| app.world_play_id(&id)));
    ui.on_radio_fav(|id| with_app(move |app| app.world_fav(id.trim_start_matches("fav:"))));
    ui.on_song_menu(|list, i| with_app(move |app| app.open_song_menu(&list, i.max(0) as usize)));
    ui.on_menu_pick(|id| with_app(move |app| app.menu_pick(&id)));
    ui.on_menu_close(|| with_app(move |app| app.close_menu()));
    ui.on_stats_pick_range(|r| with_app(move |app| app.stats_pick_range(r.to_string())));
    ui.on_settings_pick_tab(|t| with_app(move |app| app.settings_open(&t)));
    ui.on_settings_action(|a| with_app(move |app| app.settings_action(&a)));
    ui.on_set_setting(|k, v| with_app(move |app| app.set_setting(&k, v)));
    ui.on_connect_spotify(|id| with_app(move |app| app.connect_spotify(id.to_string())));
    ui.on_connect_tidal(|id, secret| with_app(move |app| app.connect_tidal(id.to_string(), secret.to_string())));
    ui.on_save_lb(|t| with_app(move |app| app.save_lb(t.to_string())));
    ui.on_open_filter(|| with_app(move |app| app.settings_open("ai")));
}

impl App {
    fn static_texts(&mut self) {
        let moods: Vec<Choice> = MOODS.iter().map(|(id, l)| Choice { id: (*id).into(), label: (*l).into() }).collect();
        let mut styles = vec![
            Choice { id: "taste".into(), label: "My taste".into() },
            Choice { id: "random".into(), label: "Surprise me".into() },
        ];
        styles.extend(STYLES.iter().map(|s| Choice { id: (*s).into(), label: title_case(s).into() }));
        self.ui.set_moods(ModelRc::new(VecModel::from(moods)));
        self.ui.set_styles(ModelRc::new(VecModel::from(styles)));
        let (date, greeting) = crate::clock::date_and_greeting();
        self.ui.set_date(date.into());
        self.ui.set_greeting(format!("{greeting}.").into());
        self.refresh_flow_texts();
        self.refresh_filter_note();
    }

    fn start_timers(&mut self) {
        // the song clock, saving what was listened to, and the toast
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || with_app(move |app| app.tick()));
        // redraw lists when new covers came in (not for every single cover)
        let c = slint::Timer::default();
        c.start(slint::TimerMode::Repeated, Duration::from_millis(250), || with_app(move |app| {
            if app.covers_dirty {
                app.covers_dirty = false;
                app.refresh_all();
                app.new_covers.clear();
            }
        }));
        self._timers = vec![t, c];
    }

    // ---------- start-up ----------

    fn boot(&mut self) {
        if self.source() == MusicSource::Tidal {
            return self.boot_tidal();
        }
        let setup = kickgate_backend::setup::setup_status(self.ctx.clone());
        if !setup.connected {
            // first start: the setup page shows on Home until Spotify is connected
            self.ui.set_setup_needed(true);
            self.ui.set_setup_client_id(setup.client_id.into());
            return;
        }
        self.ui.set_setup_needed(false);
        self.connected = true;
        self.ui.set_home_status("Loading your music…".into());
        let ctx = self.ctx.clone();
        // newest community AI list (new AI artists without a new app version)
        self.ctx.spawn(async move {
            if let Ok(snap) = kickgate_backend::filters::blocklist_refresh().await {
                later(move |app| {
                    app.filter = snap;
                    app.refresh_filter_note();
                    app.refresh_all();
                });
            }
        });
        let c = ctx.clone();
        self.ctx.spawn(async move {
            let name = kickgate_backend::library::display_name(&c).await.unwrap_or_default();
            later(move |app| {
                let first = name.split_whitespace().next().unwrap_or("").to_string();
                let (_, greeting) = crate::clock::date_and_greeting();
                app.ui.set_greeting(if first.is_empty() { format!("{greeting}.") } else { format!("{greeting}, {first}.") }.into());
                app.ui.set_avatar(model::initial(&name));
            });
        });
        self.load_home();
        self.load_playlists();
        if self.player.is_none() {
            self.start_player();
        }
    }

    fn source(&self) -> MusicSource {
        kickgate_backend::library::source(&self.ctx)
    }

    /// Start with Tidal as the music source: your Tidal playlists and search.
    /// Home, Flow and Radio still need Spotify, so Home says so.
    fn boot_tidal(&mut self) {
        self.ui.set_setup_needed(false);
        let st = kickgate_backend::tidal::status(&self.ctx);
        self.connected = st.connected;
        if !st.connected {
            self.ui.set_home_status("Connect Tidal in Settings > Account to see your music.".into());
            self.ui.set_library_note("Connect Tidal in Settings > Account.".into());
            return;
        }
        self.ui.set_home_status("Loading your Tidal favorites…".into());
        let first = st.username.split(|c: char| c.is_whitespace() || c == '@').next().unwrap_or("").to_string();
        let (_, greeting) = crate::clock::date_and_greeting();
        self.ui.set_greeting(if first.is_empty() { format!("{greeting}.") } else { format!("{greeting}, {first}.") }.into());
        self.ui.set_avatar(model::initial(&st.username));
        self.load_playlists();
        self.load_home();
        // open Tidal's hidden player now, so the first song starts at once
        self.warm_tidal_web(0);
        // no hidden Spotify page in Tidal mode (memory, keyboard focus); world
        // radio starts it when a station is played
    }

    /// Settings > Account > Music source.
    pub(super) fn switch_source(&mut self, to: MusicSource) {
        if to == self.source() {
            return;
        }
        if let Err(e) = kickgate_backend::library::set_source(&self.ctx, to) {
            return self.toast(&e);
        }
        // stop what plays and forget the other source's lists
        if self.queue.playing {
            self.cmd(json!({ "type": "pause" }));
            self.queue.playing = false;
        }
        kickgate_backend::tidal_player::stop();
        if to == MusicSource::Spotify {
            // closes Tidal's web player
            self.tidal_web = None;
            self.tidal_web_ready = false;
            self.tidal_pending = None;
        } else {
            // closes the hidden Spotify page
            self.player = None;
            self.device_id = None;
            self.transferred = false;
        }
        self.playlists.clear();
        self.playlist_cache.clear();
        // Home shows the other source's songs: empty it until it loads again
        self.home = Home::default();
        self.refresh_home();
        self.search_songs.clear();
        self.search_playlists.clear();
        self.open_playlist.clear();
        self.refresh_playlists();
        self.refresh_search();
        self.toast(&format!("Music source: {}", to.label()));
        self.boot();
    }

    /// Keys that log in with a code stream to Kickgate's own player; other keys
    /// (official developer keys get only previews) play in Tidal's web player.
    fn tidal_uses_web(&self) -> bool {
        kickgate_backend::tidal::status(&self.ctx).kind != "code"
    }

    fn ensure_tidal_web(&mut self) {
        if let Err(e) = self.open_tidal_web() {
            self.toast(&format!("Tidal's player could not start: {e}"));
        }
    }

    fn open_tidal_web(&mut self) -> Result<(), String> {
        if self.tidal_web.is_some() {
            return Ok(());
        }
        self.tidal_web_ready = false;
        let w = crate::tidalweb::TidalWeb::new(self.ui.window(), self.ctx.data_dir(), |ev| later(move |app| app.on_tidal_web(ev)))?;
        self.tidal_web = Some(w);
        self.tidal_login_shown = false;
        Ok(())
    }

    /// At start with Tidal as the source: loads Tidal's page in the background
    /// (the window may not be ready yet, so it tries again for a few seconds).
    fn warm_tidal_web(&mut self, attempt: u32) {
        if self.source() != MusicSource::Tidal || !self.tidal_uses_web() || self.tidal_web.is_some() {
            return;
        }
        match self.open_tidal_web() {
            Ok(()) => eprintln!("[tidal web] warmed up at start (attempt {})", attempt + 1),
            Err(e) if attempt < 30 => {
                eprintln!("[tidal web] not created yet: {e}");
                slint::Timer::single_shot(Duration::from_millis(500), move || with_app(move |app| app.warm_tidal_web(attempt + 1)));
            }
            Err(e) => eprintln!("[tidal web] could not start: {e}"),
        }
    }

    fn tidal_show_login(&mut self, show: bool) {
        if show == self.tidal_login_shown {
            return;
        }
        if let Some(w) = &self.tidal_web {
            w.show_login(show);
            self.tidal_login_shown = show;
        }
    }

    fn on_tidal_web(&mut self, ev: crate::tidalweb::Event) {
        use crate::tidalweb::Event as W;
        match ev {
            W::Loaded { host } => {
                eprintln!("[tidal web] loaded {host}");
                if !matches!(host.as_str(), "listen.tidal.com" | "tidal.com" | "www.tidal.com") {
                    // Tidal's login page
                    self.tidal_show_login(true);
                    self.toast("Log in to Tidal in the small window. Kickgate remembers it next time");
                }
            }
            W::Page { logged_in } => {
                eprintln!("[tidal web] logged in: {logged_in}");
                self.tidal_show_login(!logged_in);
                if let Some(w) = &self.tidal_web {
                    if logged_in {
                        w.cmd(json!({ "type": "volume", "value": self.ui.get_volume() }));
                        // follow Kickgate's "Normalize volume" setting (off by default)
                        w.cmd(json!({ "type": "normalize", "on": kickgate_backend::player::get_normalize(self.ctx.clone()) }));
                    }
                }
                if logged_in {
                    self.tidal_web_ready = true;
                    if let (Some(c), Some(w)) = (self.tidal_pending.take(), &self.tidal_web) {
                        w.cmd(c);
                    }
                } else {
                    self.tidal_web_ready = false;
                    self.toast("Log in to Tidal in the small window. Kickgate remembers it next time");
                }
            }
            W::State { id, paused, position_ms, quality, bit_depth, sample_rate } => {
                // playing means logged in: make sure the login window is gone
                self.tidal_show_login(false);
                let q = quality_text(&quality, bit_depth, sample_rate);
                if q.is_some() && q != self.tidal_quality {
                    eprintln!("[tidal web] quality {}", q.as_deref().unwrap_or(""));
                    self.tidal_quality = q;
                }
                if self.playing_tidal() {
                    self.on_player_event(Event::State { uri: kickgate_core::source::tidal_uri(&id), paused, position: position_ms });
                }
            }
            W::Log { message } => eprintln!("[tidal web js] {message}"),
            W::Error { message } => {
                eprintln!("[tidal web] {message}");
                self.toast(&message);
            }
        }
    }

    fn playing_tidal(&self) -> bool {
        self.queue.current.as_ref().is_some_and(|t| MusicSource::of_uri(&t.uri) == MusicSource::Tidal)
    }

    /// What the Tidal player reports, handled like Spotify's player.
    fn on_tidal_event(&mut self, e: kickgate_backend::tidal_player::PlayerEvent) {
        use kickgate_backend::tidal_player::PlayerEvent as T;
        match e {
            T::State { uri, paused, position_ms } => {
                if self.playing_tidal() {
                    self.on_player_event(Event::State { uri, paused, position: position_ms });
                }
            }
            T::Loading { .. } => {}
            T::Started { uri, quality } => eprintln!("[tidal] playing {uri} ({quality})"),
            T::Error(msg) => {
                eprintln!("[tidal] {msg}");
                self.queue.playing = false;
                self.toast(&msg);
                self.refresh_player();
            }
        }
    }

    fn allowlist(&self) -> Vec<String> {
        self.filter.allowlist.iter().map(|a| a.id.clone()).collect()
    }

    fn load_home(&mut self) {
        let ctx = self.ctx.clone();
        let allow = self.allowlist();
        self.ctx.spawn(async move {
            let res = if kickgate_backend::library::source(&ctx) == MusicSource::Tidal {
                kickgate_backend::home_load::home_load_tidal(ctx.clone(), ctx.storage(), allow).await
            } else {
                kickgate_backend::home_load::home_load(ctx.clone(), ctx.storage(), allow).await
            };
            later(move |app| match res {
                Ok(d) => {
                    app.liked.extend(d.liked_ids.iter().cloned());
                    app.home.liked = d.liked;
                    app.home.pool = d.pool;
                    app.load_extra_mixes();
                    app.home.on_repeat = d.on_repeat;
                    app.home.recent = d.recent;
                    app.home.mixes = d.mixes.into_iter().map(|m| (m.artist_name, m.tracks)).collect();
                    app.ui.set_home_status("".into());
                    app.refresh_home();
                }
                Err(e) => app.ui.set_home_status(friendly(&e).into()),
            });
        });
    }

    fn load_playlists(&mut self) {
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            let res = kickgate_backend::library::playlists(&ctx).await;
            later(move |app| match res {
                Ok(list) => {
                    app.playlists = list;
                    app.ui.set_library_note("".into());
                    app.refresh_playlists();
                    app.refresh_home();
                }
                Err(e) => app.ui.set_library_note(friendly(&e).into()),
            });
        });
    }

    // ---------- the hidden Spotify player ----------

    /// Creates the hidden player. Right after start the window may not have a
    /// Windows handle yet, so it tries again every half second for 15 seconds.
    fn start_player(&mut self) {
        self.try_start_player(0);
    }

    fn try_start_player(&mut self, attempt: u32) {
        let window = self.ui.window();
        match WebPlayer::new(window, self.ctx.data_dir(), |ev| later(move |app| app.on_player_event(ev))) {
            Ok(p) => {
                eprintln!("[player] page created (attempt {})", attempt + 1);
                self.player = Some(p);
            }
            Err(e) if attempt < 30 => {
                eprintln!("[player] not created yet: {e}");
                slint::Timer::single_shot(Duration::from_millis(500), move || with_app(move |app| app.try_start_player(attempt + 1)));
            }
            Err(e) => {
                eprintln!("[player] could not start: {e}");
                self.toast(&format!("Spotify's player could not start: {e}"));
            }
        }
    }

    fn cmd(&self, c: serde_json::Value) {
        use kickgate_backend::tidal_player as tp;
        let kind = c.get("type").and_then(|t| t.as_str()).unwrap_or("");
        if kind == "volume" {
            tp::set_volume(c.get("value").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32);
        }
        if kind == "volume" {
            if let Some(w) = &self.tidal_web {
                w.cmd(c.clone());
            }
        }
        if self.playing_tidal() && self.tidal_uses_web() {
            match kind {
                "pause" | "resume" | "seek" => {
                    if let Some(w) = &self.tidal_web {
                        w.cmd(c);
                    }
                    return;
                }
                "activate" => return,
                _ => {}
            }
        }
        if self.playing_tidal() {
            match kind {
                "pause" => return tp::pause(),
                "resume" => return tp::resume(),
                "seek" => return tp::seek(c.get("ms").and_then(|v| v.as_u64()).unwrap_or(0) as u32),
                "activate" => return,
                _ => {}
            }
        }
        if let Some(p) = &self.player {
            p.cmd(c);
        }
    }

    fn on_player_event(&mut self, ev: Event) {
        match ev {
            // with Tidal as the source the page only plays world radio: no Spotify login
            Event::PageReady if self.source() == MusicSource::Tidal => {
                if let Some(c) = self.pending_stream.take() {
                    self.cmd(c);
                }
            }
            Event::PageReady => self.cmd(json!({ "type": "start" })),
            Event::NeedToken => {
                let ctx = self.ctx.clone();
                self.ctx.spawn(async move {
                    let res = kickgate_backend::player::web_token(ctx).await;
                    later(move |app| match res {
                        Ok(t) => app.cmd(json!({ "type": "token", "token": t.access_token, "expires_in_secs": t.expires_in_secs })),
                        Err(e) => {
                            app.cmd(json!({ "type": "token-failed" }));
                            app.toast(&format!("Spotify login: {e}"));
                        }
                    });
                });
            }
            Event::Ready { device_id } => {
                eprintln!("[player] ready");
                self.device_id = Some(device_id);
                self.transferred = false;
                self.cmd(json!({ "type": "volume", "value": self.ui.get_volume() }));
            }
            Event::NotReady => self.device_id = None,
            Event::State { uri, paused, position } => {
                let a = self.queue.on_player_state(&uri, paused, position);
                if a != Action::Nothing {
                    self.listen.ended = "end";
                }
                self.act(a);
                self.refresh_player();
            }
            Event::Error { kind, message } => {
                eprintln!("[player] {kind}: {message}");
                if kind == "account_error" {
                    self.toast("Kickgate works only with Spotify Premium");
                } else if kind != "platform" {
                    self.toast(&format!("Player: {message}"));
                }
            }
            Event::Log { level, message } => eprintln!("[player {level}] {message}"),
            Event::Stream { status } => self.world_stream_status(&status),
        }
    }

    /// Carries out what the queue decided.
    fn act(&mut self, a: Action) {
        match a {
            Action::Nothing => {}
            Action::Play { uri, position_ms } => {
                self.world_stop();
                self.play_uri(uri, position_ms);
                self.radio_top_up();
                // Flow asks for more while a few songs are still left, so the music never stops
                if self.flow.active && !self.flow.loading && self.queue.upcoming.len() <= 3 {
                    self.flow_fetch(false);
                }
            }
            Action::Pause => self.cmd(json!({ "type": "pause" })),
            Action::Resume => {
                self.world_stop();
                self.cmd(json!({ "type": "resume" }))
            }
            Action::Seek(ms) => self.cmd(json!({ "type": "seek", "ms": ms })),
            Action::OutOfSongs => self.out_of_songs(),
        }
        self.refresh_player();
    }

    fn play_uri(&mut self, uri: String, position_ms: u32) {
        if MusicSource::of_uri(&uri) == MusicSource::Tidal {
            if let Some(p) = &self.player {
                p.cmd(json!({ "type": "pause" }));
            }
            if self.tidal_uses_web() {
                kickgate_backend::tidal_player::stop();
                let id = kickgate_core::source::tidal_track_id(&uri).unwrap_or_default().to_string();
                let c = json!({ "type": "play", "id": id, "position_ms": position_ms });
                self.ensure_tidal_web();
                if self.tidal_web_ready {
                    if let Some(w) = &self.tidal_web {
                        w.cmd(c);
                        // let Tidal load the next songs now, so Next starts them at once
                        let ids: Vec<String> = self.queue.upcoming.iter().take(3).filter_map(|t| kickgate_core::source::tidal_track_id(&t.uri).map(|s| s.to_string())).collect();
                        if !ids.is_empty() {
                            w.cmd(json!({ "type": "preload", "ids": ids }));
                        }
                    }
                } else {
                    self.tidal_pending = Some(c);
                }
                return;
            }
            kickgate_backend::tidal_player::set_volume(self.ui.get_volume());
            kickgate_backend::tidal_player::play(&self.ctx, uri, position_ms);
            return;
        }
        kickgate_backend::tidal_player::stop();
        if let Some(w) = &self.tidal_web {
            w.cmd(json!({ "type": "stop" }));
        }
        let Some(device) = self.device_id.clone() else {
            self.toast(if self.connected { "Spotify's player is still starting, try again in a moment" } else { "Connect Spotify first" });
            self.queue.playing = false;
            return;
        };
        self.cmd(json!({ "type": "activate" }));
        let ctx = self.ctx.clone();
        let transferred = self.transferred;
        self.ctx.spawn(async move {
            let res = play_on_device(&ctx, &device, &uri, position_ms, transferred).await;
            later(move |app| match res {
                Ok(()) => app.transferred = true,
                Err(e) => {
                    app.transferred = false;
                    app.toast(&friendly(&e));
                }
            });
        });
    }

    /// The queue ran out: Flow fetches more of the same; anything else keeps
    /// going with songs like the last one (like a radio).
    fn out_of_songs(&mut self) {
        if self.flow.active {
            self.flow_fetch(false);
        } else {
            self.radio_continue();
        }
    }

    // ---------- clicks ----------

    fn go(&mut self, p: Page) {
        self.ui.set_page(p);
        match p {
            Page::Radio => self.world_open(),
            Page::Flow => self.flow_open(),
            Page::Stats => self.stats_open(),
            Page::Settings => self.settings_open("account"),
            _ => {}
        }
    }

    pub fn play_list(&mut self, list: Vec<UiTrack>, start: usize, source: &str, keep_flow: bool) {
        let list: Vec<UiTrack> = list.into_iter().filter(|t| !self.hidden(t)).collect();
        if !keep_flow {
            self.flow.active = false;
            self.song_radio = None;
            self.refresh_flow_texts();
        }
        self.listen.ended = "other";
        let a = self.queue.play_list(list, start, source, seed());
        self.act(a);
    }

    /// Plays a playlist whose songs Spotify won't list for Kickgate (made by someone
    /// else): Spotify starts it, and Kickgate learns what is in it from Spotify's queue.
    fn play_locked_playlist(&mut self) {
        let id = self.open_playlist.clone();
        if id.is_empty() || id == "liked" || self.demo {
            return;
        }
        let Some(device) = self.device_id.clone() else {
            self.toast(if self.connected { "Spotify's player is still starting, try again in a moment" } else { "Connect Spotify first" });
            return;
        };
        let name = self.ui.get_playlist_title().to_string();
        self.flow.active = false;
        self.song_radio = None;
        self.refresh_flow_texts();
        self.world_stop();
        self.cmd(json!({ "type": "activate" }));
        let ctx = self.ctx.clone();
        let transferred = self.transferred;
        self.ctx.spawn(async move {
            let res = play_playlist_on_device(&ctx, &device, &id, transferred).await;
            later(move |app| match res {
                Ok(list) => {
                    app.transferred = true;
                    if app.open_playlist == id && app.playlist_songs.is_empty() {
                        app.playlist_songs = list.clone();
                        app.rebuild_playlist_rows();
                        app.ui.set_playlist_status("Spotify doesn't list this playlist for personal apps; these are the songs coming up, read from Spotify's queue.".into());
                    }
                    app.listen.ended = "other";
                    // Spotify already plays the first one: only take over the queue
                    let _ = app.queue.play_list(list, 0, &name, seed());
                    app.refresh_player();
                }
                Err(e) => {
                    app.transferred = false;
                    app.toast(&friendly(&e));
                }
            });
        });
    }

    fn play_mix(&mut self, i: usize) {
        let Some(card) = self.home.cards.get(i).cloned() else { return };
        if card.discover {
            // Discover = Flow in the Discover mood: new artists close to what you like
            // only for this play: your saved mood stays (so a style picked later isn't stuck on Discover)
            self.set_flow_style("taste", "");
            self.flow.mood = "discover".into();
            if self.flow.active {
                self.flow_refill();
            } else {
                self.flow_fetch(true);
            }
            self.refresh_flow_texts();
            return;
        }
        let name = if card.label == "MIX" { format!("{} Mix", card.title) } else { card.title.clone() };
        self.play_list(card.tracks, 0, &name, false);
    }

    /// Style mixes and new songs, made after Home has loaded (they need its songs).
    fn load_extra_mixes(&mut self) {
        let ctx = self.ctx.clone();
        let pool = self.home.pool.clone();
        self.ctx.spawn(async move {
            use kickgate_backend::made_for_you::{new_releases, style_mixes};
            // style mixes need no Spotify calls: right away
            let styles = style_mixes(&ctx, &pool).await;
            later(move |app| {
                app.home.extra.retain(|m| m.title == "New for you");
                app.home.extra.extend(styles);
                app.refresh_home();
            });
            // "New for you" comes from Spotify
            if kickgate_backend::library::source(&ctx) == MusicSource::Tidal {
                return;
            }
            // new songs wait a little, so Home and a first Flow get Spotify's attention first
            tokio::time::sleep(Duration::from_secs(20)).await;
            if let Some(fresh) = new_releases(&ctx).await {
                later(move |app| {
                    app.home.extra.retain(|m| m.title != "New for you");
                    app.home.extra.insert(0, fresh);
                    app.refresh_home();
                });
            }
        });
    }

    /// The "Made for you" tiles: Discover, new songs, your styles, then the artist mixes.
    fn build_cards(&self) -> Vec<Card> {
        let mut cards = Vec::new();
        let pool: Vec<&UiTrack> = self.home.pool.iter().chain(&self.home.on_repeat).chain(&self.home.liked).collect();
        if !pool.is_empty() {
            // four covers from different artists, a new pick every day
            let day = seed() / 86_400_000_000_000;
            let mut picks: Vec<&UiTrack> = pool.clone();
            picks.sort_by_key(|t| t.id.bytes().fold(day, |x, c| x.wrapping_mul(31).wrapping_add(c as u64)));
            let mut seen = HashSet::new();
            let four: Vec<UiTrack> = picks.into_iter().filter(|t| t.artists.first().is_some_and(|a| seen.insert(a.id.clone()))).take(4).cloned().collect();
            cards.push(Card { title: "Discover".into(), subtitle: "New artists close to what you like".into(), label: "FLOW", tracks: four, discover: true });
        }
        for m in &self.home.extra {
            let label = if m.title == "New for you" { "NEW" } else { "MIX" };
            cards.push(Card { title: m.title.clone(), subtitle: m.subtitle.clone(), label, tracks: m.tracks.clone(), discover: false });
        }
        for (name, songs) in &self.home.mixes {
            let mut uniq: Vec<String> = Vec::new();
            for n in songs.iter().flat_map(|t| t.artists.first()).map(|a| a.name.clone()).filter(|n| n != name) {
                if !uniq.contains(&n) {
                    uniq.push(n);
                }
            }
            cards.push(Card { title: name.clone(), subtitle: uniq.into_iter().take(3).collect::<Vec<_>>().join(", "), label: "MIX", tracks: songs.clone(), discover: false });
        }
        cards.truncate(8);
        cards
    }

    fn open_playlist(&mut self, id: String) {
        let Some(p) = self.playlists.iter().chain(self.search_playlists.iter()).find(|p| p.id == id).cloned() else { return };
        self.open_playlist = id.clone();
        self.ui.set_open_playlist(id.clone().into());
        self.ui.set_page(Page::Playlist);
        self.ui.set_playlist_title(p.name.clone().into());
        self.ui.set_playlist_subtitle(format!("{} · {} songs", p.owner, p.total).into());
        if self.demo {
            self.playlist_songs = crate::demo::songs(p.total as usize);
            self.ui.set_playlist_status("".into());
            self.rebuild_playlist_rows();
            return;
        }
        // opened before: show it right away, then refresh it quietly
        let cached = self.playlist_cache.get(&id).cloned();
        let had_cache = cached.is_some();
        self.playlist_songs = cached.unwrap_or_default();
        self.ui.set_playlist_status(if had_cache { "".into() } else { "Loading…".into() });
        self.rebuild_playlist_rows();
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            let mut fresh: Vec<UiTrack> = Vec::new();
            let mut first = true;
            let res = kickgate_backend::library::playlist_tracks_paged(&ctx, &id, |page| {
                fresh.extend(page.iter().cloned());
                if had_cache {
                    return; // swap in the whole list at the end instead of flickering
                }
                let (id, replace) = (id.clone(), first);
                first = false;
                later(move |app| {
                    if app.open_playlist == id {
                        app.append_playlist_rows(page, replace);
                    }
                });
            })
            .await;
            later(move |app| {
                match &res {
                    Ok(()) => {
                        if id == "liked" {
                            app.liked.extend(fresh.iter().map(|t| t.id.clone()));
                        }
                        app.playlist_cache.insert(id.clone(), fresh.clone());
                    }
                    Err(_) => {}
                }
                if app.open_playlist != id {
                    return;
                }
                match res {
                    Ok(()) => {
                        let ids: Vec<&String> = app.playlist_songs.iter().map(|t| &t.id).collect();
                        let fresh_vis: Vec<UiTrack> = fresh.into_iter().filter(|t| !app.hidden(t)).collect();
                        if ids != fresh_vis.iter().map(|t| &t.id).collect::<Vec<_>>() {
                            app.playlist_songs = fresh_vis;
                            app.rebuild_playlist_rows();
                        }
                        app.ui.set_playlist_status(if app.playlist_songs.is_empty() { "No songs here.".into() } else { "".into() });
                    }
                    Err(e) if e == "LOCKED" => app.ui.set_playlist_status(
                        "Spotify doesn't show this playlist's songs to personal apps like Kickgate (playlists made by others).".into(),
                    ),
                    Err(e) => app.ui.set_playlist_status(friendly(&e).into()),
                }
            });
        });
    }

    fn search(&mut self, q: String) {
        let q = q.trim().to_string();
        self.ui.set_page(Page::Search);
        if q.is_empty() {
            return;
        }
        self.search_query = q.clone();
        self.ui.set_search_query(q.clone().into());
        self.ui.set_search_status("Searching…".into());
        if self.demo {
            self.search_songs = crate::demo::songs(10);
            self.search_playlists = self.playlists.iter().skip(1).take(5).cloned().collect();
            self.ui.set_search_status("".into());
            self.refresh_search();
            return;
        }
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            let res = kickgate_backend::library::search(&ctx, &q).await;
            later(move |app| {
                if app.search_query != q {
                    return; // a newer search started
                }
                match res {
                    Ok(r) => {
                        app.search_songs = r.tracks.into_iter().filter(|t| !app.hidden(t)).collect();
                        app.search_playlists = r.playlists;
                        let empty = app.search_songs.is_empty() && app.search_playlists.is_empty();
                        app.ui.set_search_status(if empty { "Nothing found.".into() } else { "".into() });
                    }
                    Err(e) => {
                        app.search_songs.clear();
                        app.search_playlists.clear();
                        // Spotify asked to slow down: search again by itself when allowed
                        if let Some(secs) = e.strip_prefix("LIMIT:").and_then(|s| s.parse::<u64>().ok()) {
                            let again = q.clone();
                            slint::Timer::single_shot(Duration::from_millis(secs * 1000 + 300), move || {
                                with_app(move |app| {
                                    if app.search_query == again {
                                        app.search(again.clone())
                                    }
                                })
                            });
                        }
                        app.ui.set_search_status(friendly(&e).into());
                    }
                }
                app.refresh_search();
            });
        });
    }

    fn refresh_search(&mut self) {
        let list = self.search_songs.clone();
        let m = self.songs(&list);
        self.ui.set_search_songs(m);
        let rows: Vec<PlaylistItem> = self.search_playlists.clone().iter().map(|p| self.playlist_item(p)).collect();
        self.ui.set_search_playlists(tile_rows(rows, 5));
        self.fetch_covers();
    }

    fn playlist_item(&mut self, p: &Playlist) -> PlaylistItem {
        // drawn as a big tile: the sharper picture
        let (cover, has) = match p.cover_url.as_deref().and_then(|u| self.covers.get_medium(u)) {
            Some(img) => (img, true),
            None => (slint::Image::default(), false),
        };
        PlaylistItem {
            id: p.id.clone().into(),
            name: p.name.clone().into(),
            count: p.total as i32,
            cover,
            has_cover: has,
            tint: model::tint(&p.id),
            initial: model::initial(&p.name),
        }
    }

    /// A page of songs arrived: add it below the ones shown (`replace` = first page).
    fn append_playlist_rows(&mut self, page: Vec<UiTrack>, replace: bool) {
        if replace {
            self.playlist_songs.clear();
            self.playlist_model.clear();
        }
        let page: Vec<UiTrack> = page.into_iter().filter(|t| !self.hidden(t)).collect();
        for t in page {
            let row = self.playlist_row(self.playlist_songs.len(), &t);
            self.playlist_model.push(row);
            self.playlist_songs.push(t);
        }
        self.ui.set_playlist_status("".into());
        self.fetch_covers();
    }

    fn like(&mut self, t: &UiTrack) {
        let on = !self.liked.contains(&t.id);
        if on {
            self.liked.insert(t.id.clone());
        } else {
            self.liked.remove(&t.id);
        }
        self.refresh_all();
        let ctx = self.ctx.clone();
        let (id, uri) = (t.id.clone(), t.uri.clone());
        self.ctx.spawn(async move {
            let method = if on { reqwest::Method::PUT } else { reqwest::Method::DELETE };
            let res = async {
                let api = Api::new(&ctx).await?;
                api.send(method, &format!("/me/library?uris={}", urlencode(&uri)), None).await
            }
            .await;
            later(move |app| match res {
                Ok(_) => app.toast(if on { "Added to Liked Songs" } else { "Removed from Liked Songs" }),
                Err(e) => {
                    // undo on screen
                    if on { app.liked.remove(&id); } else { app.liked.insert(id.clone()); }
                    app.refresh_all();
                    app.toast(&friendly(&e));
                }
            });
        });
    }

    // ---------- Flow (mood + style, endless) ----------

    fn flow_toggle(&mut self) {
        if self.flow.active {
            let a = self.queue.toggle();
            self.act(a);
        } else {
            self.flow_fetch(true);
        }
        self.refresh_flow_texts();
    }

    fn pick_mood(&mut self, id: String) {
        if self.flow.mood == id {
            return;
        }
        self.flow.mood = id;
        self.save_flow_prefs();
        self.refresh_flow_texts();
        if self.flow.active {
            self.flow_refill();
        }
    }

    /// The Style dropdown on Home: "taste", "random" or a genre.
    fn pick_style(&mut self, id: String) {
        match id.as_str() {
            "taste" | "random" => self.set_flow_style(&id, ""),
            g => self.set_flow_style("pick", g),
        }
    }

    /// Mood or style changed while Flow plays: what comes next follows the new choice.
    /// (Up next is only replaced once the new songs are here, so a failed
    /// fetch doesn't leave an empty queue.)
    fn flow_refill(&mut self) {
        self.flow.replace = true;
        self.flow_fetch(false);
        self.refresh_flow_texts();
    }

    fn flow_fetch(&mut self, fresh: bool) {
        if !self.connected {
            self.flow.replace = false;
            self.toast("Connect Spotify first");
            return;
        }
        if self.flow.loading {
            return; // the running fetch reads the newest mood/style when it is done (see below)
        }
        self.flow.loading = true;
        let (mood, style) = (self.flow.mood.clone(), self.flow.style());
        let mut exclude: Vec<String> = self.queue.history.iter().chain(self.queue.current.iter()).chain(self.queue.upcoming.iter()).map(|t| t.id.clone()).collect();
        exclude.truncate(400);
        // your Liked Songs (the full list if it was opened, else the newest from Home)
        let liked: &Vec<UiTrack> = self.playlist_cache.get("liked").filter(|l| l.len() > self.home.liked.len()).unwrap_or(&self.home.liked);
        let liked: Vec<&UiTrack> = liked.iter().take(500).collect();
        let req = json!({
            "mood": mood,
            "style": if style == "taste" || style == "random" { serde_json::Value::Null } else { json!(style) },
            "random": style == "random",
            "recentStyles": self.flow.recent_styles,
            "liked": liked,
            "exclude": exclude,
            "allowlist": self.allowlist(),
            "limit": 25,
        });
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            let res = match serde_json::from_value(req) {
                Ok(req) => kickgate_backend::flow_build::flow_next(ctx.clone(), ctx.storage(), ctx.features(), req).await,
                Err(e) => Err(e.to_string()),
            };
            later(move |app| {
                app.flow.loading = false;
                // the choice changed while we were fetching: fetch again for the new one
                if app.flow.mood != mood || app.flow.style() != style {
                    app.flow_fetch(fresh);
                    return;
                }
                app.refresh_flow_texts();
                match res {
                    Ok(r) => {
                        if let Some(s) = &r.style {
                            if !app.flow.recent_styles.contains(s) {
                                app.flow.recent_styles.insert(0, s.clone());
                                app.flow.recent_styles.truncate(8);
                            }
                        }
                        let songs: Vec<UiTrack> = r
                            .songs
                            .into_iter()
                            .map(|s| {
                                app.why.insert(s.id.clone(), s.why.join(" · "));
                                UiTrack { id: s.id, uri: s.uri, name: s.name, artists: s.artists, album: s.album, duration_ms: s.duration_ms, cover_url: s.cover_url, isrc: None }
                            })
                            .collect::<Vec<_>>();
                        let songs: Vec<UiTrack> = songs.into_iter().filter(|t| !app.hidden(t)).collect();
                        if songs.is_empty() {
                            app.flow.replace = false;
                            if !fresh && app.queue.current.is_some() {
                                // this style has given all it had: keep going with songs like the
                                // ones playing (a radio), instead of stopping
                                eprintln!("[flow] nothing new left for this style, going on like a radio");
                                if app.queue.upcoming.is_empty() && !app.queue.playing {
                                    app.radio_continue();
                                }
                                return;
                            }
                            app.toast("Flow found no songs for this. Try another mood or style");
                            return;
                        }
                        let label = app.flow_label();
                        if std::mem::take(&mut app.flow.replace) {
                            app.queue.clear_upcoming();
                        }
                        if fresh || app.queue.current.is_none() || !app.queue.playing && app.queue.upcoming.is_empty() && !app.flow.active {
                            app.flow.active = true;
                            app.song_radio = None;
                            app.play_list(songs, 0, &label, true);
                        } else {
                            let ended = app.queue.upcoming.is_empty() && !app.queue.playing;
                            app.queue.extend(songs);
                            app.queue.source = label;
                            if ended {
                                let a = app.queue.next(false);
                                app.act(a);
                            }
                        }
                        if r.need_token {
                            app.toast("For Flow in any style, add your free ListenBrainz token in the old window's Settings");
                        }
                        app.refresh_flow_texts();
                        app.refresh_player();
                    }
                    Err(e) => {
                        app.flow.replace = false;
                        app.toast(&friendly(&e))
                    }
                }
            });
        });
    }

    fn flow_label(&self) -> String {
        let mood = MOODS.iter().find(|m| m.0 == self.flow.mood).map(|m| m.1).unwrap_or("Any mood");
        let style = match self.flow.style().as_str() {
            "taste" => "your taste".to_string(),
            "random" => self.flow.recent_styles.first().cloned().unwrap_or_else(|| "surprise".into()),
            s => s.to_string(),
        };
        if self.flow.mood == "any" { format!("Flow · {style}") } else { format!("Flow · {mood} · {style}") }
    }

    fn refresh_flow_texts(&mut self) {
        let mood_label = MOODS.iter().find(|m| m.0 == self.flow.mood).map(|m| m.1).unwrap_or("Any mood");
        let style_label = match self.flow.style().as_str() {
            "taste" => "My taste".to_string(),
            "random" => "Surprise me".to_string(),
            s => title_case(s),
        };
        self.ui.set_mood(self.flow.mood.clone().into());
        self.ui.set_mood_label(mood_label.into());
        self.ui.set_style(self.flow.style().into());
        self.ui.set_style_label(style_label.into());
        self.ui.set_flow_playing(self.flow.active && self.queue.playing);
        self.ui.set_flow_note(if self.flow.loading { "Finding songs…".into() } else if self.flow.active { self.flow_label().into() } else { "".into() });
        self.refresh_flow_page();
    }

    // ---------- every second ----------

    fn tick(&mut self) {
        if std::mem::take(&mut self.volume_dirty) {
            self.save_volume();
        }
        let a = self.queue.tick(1000);
        if a != Action::Nothing {
            self.listen.ended = "end";
            self.act(a);
        }
        self.track_listen();
        if self.toast_until.is_some_and(|t| t <= std::time::Instant::now()) {
            self.toast_until = None;
            self.ui.set_toast("".into());
        }
        self.refresh_now();
    }

    /// Learns from how you listen (finished / skipped), like the web window.
    fn track_listen(&mut self) {
        let cur = self.queue.current.clone();
        let changed = match (&self.listen.track, &cur) {
            (Some(a), Some(b)) => a.id != b.id,
            (Some(_), None) => true,
            _ => false,
        };
        if changed {
            self.finish_listen();
        }
        if self.listen.track.is_none() {
            if let Some(c) = cur {
                self.listen = Listen { track: Some(c), played_ms: 0, ended: "other", source: if self.flow.active { "radio".into() } else { "playlist".into() } };
            }
        } else if self.queue.playing {
            self.listen.played_ms += 1000;
        }
    }

    fn finish_listen(&mut self) {
        let Some(t) = self.listen.track.take() else { return };
        if t.uri.is_empty() || self.listen.played_ms < 1000 {
            return;
        }
        let event = json!({
            "track_id": t.id,
            "artists": t.artists.iter().map(|a| a.id.clone()).filter(|a| !a.is_empty()).collect::<Vec<_>>(),
            "played_ms": self.listen.played_ms.min(t.duration_ms.max(self.listen.played_ms)),
            "duration_ms": t.duration_ms,
            "ended": self.listen.ended,
            "liked": self.liked.contains(&t.id),
            "at": 0,
            "source": self.listen.source,
        });
        if let Ok(ev) = serde_json::from_value(event) {
            let _ = kickgate_backend::storage::rec_event(self.ctx.storage(), ev);
        }
        let song = json!({ "id": t.id, "name": t.name, "artists": t.artists, "coverUrl": t.cover_url });
        if let Ok(s) = serde_json::from_value(song) {
            let _ = kickgate_backend::filters::stats_note(s);
        }
    }

    // ---------- drawing ----------

    pub fn toast(&mut self, text: &str) {
        eprintln!("[toast] {text}");
        self.ui.set_toast(text.into());
        self.toast_until = Some(std::time::Instant::now() + Duration::from_secs(4));
    }

    fn hidden(&self, t: &UiTrack) -> bool {
        let ids: Vec<&str> = t.artists.iter().map(|a| a.id.as_str()).collect();
        self.filter.hides(&t.id, &ids)
    }

    pub(super) fn refresh_filter_note(&mut self) {
        let n = self.filter.confirmed.len();
        self.ui.set_filter_note(if self.filter.enabled { format!("AI filter on · {n}") } else { "AI filter off".into() }.into());
    }

    fn songs(&mut self, list: &[UiTrack]) -> ModelRc<Song> {
        let rows: Vec<Song> = list
            .iter()
            .map(|t| {
                let liked = self.liked.contains(&t.id);
                let why = self.why.get(&t.id).cloned().unwrap_or_default();
                model::song(t, &mut self.covers, liked, &why)
            })
            .collect();
        ModelRc::new(VecModel::from(rows))
    }

    pub fn refresh_all(&mut self) {
        match self.ui.get_page() {
            Page::Radio => self.refresh_world(),
            Page::Stats => self.refresh_stats(),
            _ => {}
        }
        self.refresh_home();
        self.refresh_playlist_songs();
        if self.ui.get_page() == Page::Search {
            self.refresh_search();
        }
        self.refresh_player();
    }

    pub fn refresh_home(&mut self) {
        let on_repeat: Vec<UiTrack> = self.home.on_repeat.iter().filter(|t| !self.hidden(t)).take(9).cloned().collect();
        let recent: Vec<UiTrack> = self.home.recent.iter().filter(|t| !self.hidden(t)).take(9).cloned().collect();
        let m = self.songs(&on_repeat);
        self.ui.set_on_repeat(m);
        let m = self.songs(&recent);
        self.ui.set_recent(m);
        self.home.cards = self.build_cards();
        let cards = self.home.cards.clone();
        let mixes: Vec<MixCard> = cards
            .iter()
            .map(|c| {
                let four: Vec<&UiTrack> = c.tracks.iter().take(4).collect();
                let mut covers = Vec::new();
                for t in &four {
                    if let Some(img) = t.cover_url.as_deref().and_then(|u| self.covers.get_medium(u)) {
                        covers.push(img);
                    }
                }
                // only real covers once all four are here, so the grid doesn't jump around
                if covers.len() < four.len() {
                    covers.clear();
                }
                MixCard {
                    id: c.title.clone().into(),
                    title: c.title.clone().into(),
                    subtitle: c.subtitle.clone().into(),
                    label: c.label.into(),
                    covers: ModelRc::new(VecModel::from(covers)),
                    tints: ModelRc::new(VecModel::from(four.iter().map(|t| model::tint(&t.album)).collect::<Vec<_>>())),
                    initials: ModelRc::new(VecModel::from(four.iter().map(|t| model::initial(&t.name)).collect::<Vec<SharedString>>())),
                }
            })
            .collect();
        let rows: Vec<MixRow> = mixes.chunks(4).map(|c| MixRow { items: ModelRc::new(VecModel::from(c.to_vec())) }).collect();
        self.ui.set_mixes(ModelRc::new(VecModel::from(rows)));
        // your own playlists (Liked Songs first), as tiles: the first 12
        let mine: Vec<Playlist> = self.playlists.iter().take(12).cloned().collect();
        let rows: Vec<PlaylistItem> = mine.iter().map(|p| self.playlist_item(p)).collect();
        self.ui.set_home_playlists(tile_rows(rows, 6));
        self.fetch_covers();
    }

    /// The sidebar list (names and counts only: it shows no covers, so none are downloaded).
    pub fn refresh_playlists(&mut self) {
        let rows: Vec<PlaylistItem> = self
            .playlists
            .iter()
            .map(|p| PlaylistItem {
                id: p.id.clone().into(),
                name: p.name.clone().into(),
                count: p.total as i32,
                cover: Default::default(),
                has_cover: false,
                tint: model::tint(&p.id),
                initial: model::initial(&p.name),
            })
            .collect();
        self.ui.set_playlists(ModelRc::new(VecModel::from(rows)));
    }

    /// One row of the playlist table. The first rows ask for their covers right
    /// away; the others only when they scroll into view (see `playlist_row_shown`),
    /// so a 2000-song playlist doesn't download 2000 pictures.
    fn playlist_row(&mut self, i: usize, t: &UiTrack) -> Song {
        let liked = self.liked.contains(&t.id);
        if i < 40 {
            model::song(t, &mut self.covers, liked, "")
        } else {
            model::song_peek(t, &self.covers, liked)
        }
    }

    /// A row became visible: fetch its cover if it has none yet.
    fn playlist_row_shown(&mut self, i: usize) {
        let Some(url) = self.playlist_songs.get(i).and_then(|t| t.cover_url.clone()) else { return };
        if self.playlist_model.row_data(i).is_some_and(|r| !r.has_cover) {
            if let Some(img) = self.covers.get(&url) {
                if let Some(mut row) = self.playlist_model.row_data(i) {
                    row.cover = img;
                    row.has_cover = true;
                    self.playlist_model.set_row_data(i, row);
                }
            } else {
                self.fetch_covers();
            }
        }
    }

    fn rebuild_playlist_rows(&mut self) {
        let list = self.playlist_songs.clone();
        let rows: Vec<Song> = list.iter().enumerate().map(|(i, t)| self.playlist_row(i, t)).collect();
        self.playlist_model = Rc::new(VecModel::from(rows));
        self.ui.set_playlist_songs(ModelRc::from(self.playlist_model.clone()));
        self.fetch_covers();
    }

    /// Updates only the rows that changed (new cover, heart), so scrolling stays smooth.
    fn refresh_playlist_songs(&mut self) {
        let list = self.playlist_songs.clone();
        let new_covers = self.new_covers.clone();
        for (i, t) in list.iter().enumerate().take(self.playlist_model.row_count()) {
            let Some(old) = self.playlist_model.row_data(i) else { continue };
            let cover_came = !old.has_cover && t.cover_url.as_ref().is_some_and(|u| new_covers.contains(u));
            if cover_came || old.liked != self.liked.contains(&t.id) {
                let row = model::song_peek(t, &self.covers, self.liked.contains(&t.id));
                self.playlist_model.set_row_data(i, row);
            }
        }
        self.fetch_covers();
    }

    pub fn refresh_player(&mut self) {
        let up: Vec<UiTrack> = self.queue.upcoming.iter().take(100).cloned().collect();
        let m = self.songs(&up);
        self.ui.set_up_next(m);
        self.ui.set_up_next_note(
            if self.flow.active {
                "Flow keeps adding songs".into()
            } else if self.song_radio.is_some() {
                "The radio keeps adding songs like these".into()
            } else {
                "".into()
            },
        );
        self.ui.set_shuffle(self.queue.shuffle);
        self.ui.set_repeat(self.queue.repeat);
        self.ui.set_current_id(self.queue.current.as_ref().map(|t| t.id.clone()).unwrap_or_default().into());
        self.refresh_now();
        self.refresh_flow_texts();
        self.fetch_covers();
    }

    fn refresh_now(&mut self) {
        if let Some(st) = self.world.station.clone() {
            let now = model::station_now(&st, &mut self.covers, self.world.playing, self.world.buffering, self.world.is_fav(&st.id));
            self.ui.set_now(now);
            return;
        }
        let cur = self.queue.current.clone();
        let liked = cur.as_ref().is_some_and(|t| self.liked.contains(&t.id));
        let why = cur.as_ref().and_then(|t| self.why.get(&t.id).cloned()).unwrap_or_default();
        let now = model::now_playing(cur.as_ref(), &mut self.covers, &self.queue.source, liked, &why, self.queue.playing, self.queue.position_ms);
        self.ui.set_now(now);
    }

    /// Downloads covers that the screens asked for and don't have yet.
    fn fetch_covers(&mut self) {
        for (url, size) in self.covers.take_missing() {
            let client = self.http.clone();
            self.ctx.spawn(async move {
                let res = covers::download(client, covers::source_for(&url, size), size).await;
                later(move |app| match res {
                    Ok(px) => {
                        app.covers.insert(&url, size, px);
                        app.new_covers.insert(url);
                        app.covers_dirty = true;
                    }
                    Err(_) => app.covers.failed(&url, size),
                });
            });
        }
    }

    /// Used by the demo data.
    pub fn set_demo(&mut self, home: (Vec<(String, Vec<UiTrack>)>, Vec<UiTrack>, Vec<UiTrack>), playlists: Vec<Playlist>, queue: Vec<UiTrack>) {
        self.home = Home { mixes: home.0, on_repeat: home.1, recent: home.2, ..Default::default() };
        self.playlists = playlists;
        self.queue.play_list(queue, 0, "Flow · your taste", 1);
        self.queue.position_ms = 2000;
        self.flow.active = true;
        self.why.insert("demo-0".into(), "You liked The Paper Tides · Same style: indie pop".into());
        for t in self.queue.upcoming.clone() {
            self.why.insert(t.id.clone(), "You liked The Paper Tides".into());
        }
        self.refresh_playlists();
        self.refresh_all();
    }
}

/// Starts a song on Kickgate's player through the Web API. Right after the
/// player starts, Spotify may not know it yet ("404 device not found"): make it
/// the active device first and retry a few times.
/// Playlist tiles cut into rows of `per`.
fn tile_rows(items: Vec<PlaylistItem>, per: usize) -> ModelRc<PlaylistRow> {
    let rows: Vec<PlaylistRow> = items.chunks(per).map(|c| PlaylistRow { items: ModelRc::new(VecModel::from(c.to_vec())) }).collect();
    ModelRc::new(VecModel::from(rows))
}

async fn play_on_device(ctx: &Ctx, device: &str, uri: &str, position_ms: u32, mut transferred: bool) -> Result<(), String> {
    let api = Api::new(ctx).await?;
    for attempt in 0..6u64 {
        let res = async {
            if !transferred {
                api.send(reqwest::Method::PUT, "/me/player", Some(json!({ "device_ids": [device], "play": false }))).await?;
                transferred = true;
            }
            api.send(reqwest::Method::PUT, &format!("/me/player/play?device_id={}", urlencode(device)), Some(json!({ "uris": [uri], "position_ms": position_ms }))).await
        }
        .await;
        match res {
            Ok(_) => return Ok(()),
            Err(e) if e.starts_with("404") && attempt < 5 => {
                transferred = false;
                tokio::time::sleep(Duration::from_millis(1000 * (attempt + 1))).await;
            }
            Err(e) => return Err(e),
        }
    }
    Err("Spotify's player did not answer".into())
}

/// Starts a whole playlist on Kickgate's player, then reads Spotify's queue to
/// learn its songs (what plays now first).
async fn play_playlist_on_device(ctx: &Ctx, device: &str, playlist_id: &str, mut transferred: bool) -> Result<Vec<UiTrack>, String> {
    let api = Api::new(ctx).await?;
    let body = json!({ "context_uri": format!("spotify:playlist:{playlist_id}") });
    let mut started = false;
    for attempt in 0..6u64 {
        let res = async {
            if !transferred {
                api.send(reqwest::Method::PUT, "/me/player", Some(json!({ "device_ids": [device], "play": false }))).await?;
                transferred = true;
            }
            api.send(reqwest::Method::PUT, &format!("/me/player/play?device_id={}", urlencode(device)), Some(body.clone())).await
        }
        .await;
        match res {
            Ok(_) => {
                started = true;
                break;
            }
            Err(e) if e.starts_with("404") && attempt < 5 => {
                transferred = false;
                tokio::time::sleep(Duration::from_millis(1000 * (attempt + 1))).await;
            }
            Err(e) => return Err(e),
        }
    }
    if !started {
        return Err("Spotify's player did not answer".into());
    }
    // Spotify needs a moment before its queue shows the playlist
    for _ in 0..4 {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let Ok(v) = api.get::<serde_json::Value>("/me/player/queue").await else { continue };
        let parse = |t: &serde_json::Value| serde_json::from_value::<kickgate_backend::spotify::SpTrack>(t.clone()).ok().map(|t| t.ui());
        let Some(now) = v.get("currently_playing").and_then(parse) else { continue };
        let mut list = vec![now];
        let mut seen: HashSet<String> = list.iter().map(|t| t.id.clone()).collect();
        for t in v.get("queue").and_then(|q| q.as_array()).into_iter().flatten().filter_map(parse) {
            if seen.insert(t.id.clone()) {
                list.push(t);
            }
        }
        return Ok(list);
    }
    Err("Spotify started the playlist but didn't say what is in it".into())
}

/// "FLAC 24-bit/96 kHz", "AAC 320 kbps" ... from what Tidal's web player reports.
fn quality_text(quality: &str, bit_depth: u32, sample_rate: u32) -> Option<String> {
    let khz = |hz: u32| {
        let k = hz as f32 / 1000.0;
        if (k - k.round()).abs() < 0.05 { format!("{}", k.round() as u32) } else { format!("{k:.1}") }
    };
    match quality {
        "" => None,
        "LOW" => Some("AAC 96 kbps".into()),
        "HIGH" => Some("AAC 320 kbps".into()),
        _ if bit_depth > 0 && sample_rate > 0 => Some(format!("FLAC {bit_depth}-bit/{} kHz", khz(sample_rate))),
        "LOSSLESS" => Some("FLAC 16-bit/44.1 kHz".into()),
        "HI_RES" | "HI_RES_LOSSLESS" => Some("FLAC Hi-Res".into()),
        other => Some(other.to_string()),
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn title_case(s: &str) -> String {
    let mut out = String::new();
    let mut up = true;
    for c in s.chars() {
        if up {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        up = c == ' ' || c == '-';
    }
    out.replace("R&b", "R&B").replace("K-Pop", "K-pop").replace("Lo-Fi", "Lo-fi")
}

/// Errors in words a person understands.
fn friendly(e: &str) -> String {
    if let Some(secs) = e.strip_prefix("LIMIT:") {
        return format!("Spotify asked Kickgate to slow down. Try again in {secs} s.");
    }
    if e.starts_with("401") {
        return "Spotify login expired. Log in again in the old window.".into();
    }
    if e.starts_with("403") {
        return "Spotify refused this for personal apps like Kickgate.".into();
    }
    if e.starts_with("404") && e.contains("/me/player") {
        return "Spotify's player isn't ready yet, try again in a moment.".into();
    }
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_names_look_right() {
        assert_eq!(title_case("drum and bass"), "Drum And Bass");
        assert_eq!(title_case("r&b"), "R&B");
        assert_eq!(title_case("lo-fi hip hop"), "Lo-fi Hip Hop");
    }

    #[test]
    fn tidal_quality_reads_as_words() {
        assert_eq!(quality_text("HI_RES_LOSSLESS", 24, 96000).as_deref(), Some("FLAC 24-bit/96 kHz"));
        assert_eq!(quality_text("LOSSLESS", 16, 44100).as_deref(), Some("FLAC 16-bit/44.1 kHz"));
        assert_eq!(quality_text("HIGH", 0, 0).as_deref(), Some("AAC 320 kbps"));
        assert_eq!(quality_text("", 0, 0), None);
    }

    #[test]
    fn spotify_limit_reads_as_words() {
        assert_eq!(friendly("LIMIT:12"), "Spotify asked Kickgate to slow down. Try again in 12 s.");
        assert_eq!(urlencode("spotify:track:1"), "spotify%3Atrack%3A1");
    }

    #[test]
    fn every_mood_is_known() {
        for (id, _) in MOODS {
            assert!(serde_json::from_value::<kickgate_core::flow::Mood>(json!(id)).is_ok(), "{id}");
        }
    }
}
