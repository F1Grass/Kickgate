//! Settings: account, playback, the AI filter lists and appearance.
//! Window settings are saved under the web window's key, so both windows agree.

use super::*;
use kickgate_backend::filters::{self, Snapshot};
use kickgate_core::source::MusicSource;

use crate::{SettingGroup, SettingRow, StatTile};

const SETTINGS_KEY: &str = "kickgate-settings";

fn row(title: &str, desc: &str, tag: &str, button: &str, action: String) -> SettingRow {
    SettingRow {
        title: title.into(),
        desc: desc.into(),
        tag: tag.into(),
        button: button.into(),
        action: action.into(),
        link: SharedString::default(),
        link_action: SharedString::default(),
    }
}

fn group(title: String, empty: &str, rows: Vec<SettingRow>) -> SettingGroup {
    SettingGroup { title: title.into(), empty: empty.into(), rows: ModelRc::new(VecModel::from(rows)) }
}

/// The name of an artist from any of the filter's lists.
fn artist_name(s: &Snapshot, id: &str) -> String {
    s.confirmed
        .iter()
        .chain(s.suspects.iter())
        .find(|b| b.id == id)
        .map(|b| b.name.clone())
        .or_else(|| s.auto.iter().find(|a| a.id == id).map(|a| a.name.clone()))
        .or_else(|| s.reported.iter().chain(s.hidden_artists.iter()).chain(s.allowlist.iter()).find(|l| l.id == id).map(|l| l.name.clone()))
        .unwrap_or_default()
}

impl App {
    fn saved_settings(&self) -> serde_json::Map<String, serde_json::Value> {
        self.ctx
            .storage()
            .get(SETTINGS_KEY)
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    }

    /// Changes one saved window setting and keeps the web window's other ones.
    fn save_setting(&self, key: &str, value: serde_json::Value) {
        let mut all = self.saved_settings();
        all.insert(key.into(), value);
        let raw = serde_json::Value::Object(all).to_string();
        if let Err(e) = kickgate_backend::storage::store_set(self.ctx.storage(), SETTINGS_KEY.into(), raw) {
            eprintln!("[settings] could not save: {e}");
        }
    }

    pub(super) fn load_settings(&mut self) {
        let s = self.saved_settings();
        let flag = |k: &str| s.get(k).and_then(|v| v.as_bool());
        self.ui.set_panel_open(s.get("playerPos").and_then(|v| v.as_str()) != Some("bottom"));
        self.ui.set_cover_tint(flag("coverTint").unwrap_or(false));
        let viz = flag("viz").unwrap_or(false);
        self.ui.set_viz(viz);
        self.viz_set(viz);
        if let Some(v) = s.get("volume").and_then(|v| v.as_f64()) {
            // the web window saves 0..100
            self.ui.set_volume((v as f32 / 100.0).clamp(0.0, 1.0));
        }
    }

    pub(super) fn save_volume(&self) {
        self.save_setting("volume", json!((self.ui.get_volume() * 100.0).round() as i32));
    }

    pub(super) fn settings_open(&mut self, tab: &str) {
        self.ui.set_settings_tab(tab.into());
        self.ui.set_page(Page::Settings);
        self.ui.set_forget_armed(false);
        self.refresh_settings();
    }

    pub(super) fn set_setting(&mut self, key: &str, on: bool) {
        match key {
            "panel" => {
                self.ui.set_panel_open(on);
                self.save_setting("playerPos", json!(if on { "side" } else { "bottom" }));
            }
            "coverTint" => {
                self.ui.set_cover_tint(on);
                self.save_setting("coverTint", json!(on));
                self.refresh_now();
            }
            "viz" => {
                self.ui.set_viz(on);
                self.viz_set(on);
                self.save_setting("viz", json!(on));
            }
            "normalize" => {
                if let Err(e) = kickgate_backend::player::set_normalize(self.ctx.clone(), on) {
                    self.toast(&e);
                }
                if let Some(w) = &self.tidal_web {
                    w.cmd(json!({ "type": "normalize", "on": on }));
                }
            }
            "hideAi" | "strict" => {
                let (enabled, strict) = if key == "hideAi" { (on, self.filter.strict) } else { (self.filter.enabled, on) };
                self.save_setting(key, json!(on));
                match filters::filter_settings(enabled, strict) {
                    Ok(snap) => self.apply_filter(snap),
                    Err(e) => self.toast(&e),
                }
            }
            _ => {}
        }
        self.refresh_settings();
    }

    pub(super) fn settings_action(&mut self, action: &str) {
        let (what, id) = action.split_once(':').unwrap_or((action, ""));
        if what != "forget" {
            self.ui.set_forget_armed(false);
        }
        let name = artist_name(&self.filter, id);
        let res = match what {
            "setup-guide" => kickgate_backend::setup::open_link("guide".into()).map(|_| None),
            "tidal-guide" => kickgate_backend::tidal::open_guide().map(|_| None),
            "source" => {
                self.switch_source(MusicSource::parse(id));
                Ok(None)
            }
            "tidal-remove-key" => kickgate_backend::tidal::remove_key(&self.ctx).map(|_| {
                kickgate_backend::tidal_player::stop();
                self.ui.set_tidal_client_id("".into());
                self.ui.set_tidal_secret("".into());
                self.ui.set_tidal_code("".into());
                self.toast("Tidal key removed. Paste the new one and press Connect Tidal");
                if self.source() == MusicSource::Tidal {
                    self.switch_source(MusicSource::Spotify);
                }
                None
            }),
            "tidal-logout" => kickgate_backend::tidal::log_out(&self.ctx).map(|_| {
                kickgate_backend::tidal_player::stop();
                self.toast("Logged out of Tidal");
                if self.source() == MusicSource::Tidal {
                    self.switch_source(MusicSource::Spotify);
                }
                None
            }),
            "evidence" => filters::open_evidence(id.into()).map(|_| None),
            // forgetting is asked twice: the first click only arms the button
            "forget" => {
                if !self.ui.get_forget_armed() {
                    self.ui.set_forget_armed(true);
                    return;
                }
                self.ui.set_forget_armed(false);
                kickgate_backend::storage::rec_forget(self.ctx.storage()).map(|_| {
                    self.toast("Kickgate forgot what it learned. It starts learning again from the next song");
                    None
                })
            }
            "unreport" => filters::filter_set("report".into(), id.into(), String::new(), String::new(), false).map(Some),
            "unhide-artist" => filters::filter_set("hidden_artist".into(), id.into(), String::new(), String::new(), false).map(Some),
            "unhide-song" => filters::filter_set("hidden_track".into(), id.into(), String::new(), String::new(), false).map(Some),
            "allow" => filters::filter_set("allow".into(), id.into(), name, String::new(), true).map(Some),
            "unallow" => filters::filter_set("allow".into(), id.into(), String::new(), String::new(), false).map(Some),
            _ => Ok(None),
        };
        match res {
            Ok(Some(snap)) => self.apply_filter(snap),
            Ok(None) => {}
            // an earlier press, replaced by the newest one: nothing to say
            Err(e) if e == kickgate_backend::tidal::SUPERSEDED => {}
            Err(e) => self.toast(&e),
        }
        self.refresh_settings();
    }

    pub(super) fn connect_spotify(&mut self, client_id: String) {
        self.toast("Log in to Spotify in your browser");
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            let res = kickgate_backend::player::web_login(ctx, client_id).await;
            later(move |app| match res {
                Ok(()) => {
                    app.toast("Spotify is connected");
                    // the player asks for the new login on its next token request
                    app.cmd(json!({ "type": "token-failed" }));
                    if !app.connected {
                        app.boot();
                    }
                    app.refresh_settings();
                }
                Err(e) => app.toast(&e),
            });
        });
    }

    /// Settings > Account > Connect Tidal: shows a code to type on Tidal's page,
    /// then waits until Tidal says you logged in.
    pub(super) fn connect_tidal(&mut self, client_id: String, secret: String) {
        self.ui.set_tidal_code("".into());
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            let code = match kickgate_backend::tidal::login_start(ctx.clone(), client_id, secret).await {
                Ok(c) => c,
                // an official developer.tidal.com key: log in through the browser
                Err(e) if e == kickgate_backend::tidal::BROWSER => {
                    later(|app| {
                        app.ui.set_tidal_secret("".into());
                        app.toast("Log in to Tidal in your browser, then come back here");
                    });
                    let res = kickgate_backend::tidal::login_browser(ctx).await;
                    return later(move |app| app.tidal_connected(res.map(|_| ())));
                }
                Err(e) => return later(move |app| app.toast(&e)),
            };
            let shown = code.user_code.clone();
            later(move |app| {
                app.ui.set_tidal_secret("".into());
                app.ui.set_tidal_code(shown.into());
                app.toast("Log in on Tidal's page in your browser and type the code shown in Settings");
            });
            let res = kickgate_backend::tidal::login_wait(ctx, code).await;
            later(move |app| app.tidal_connected(res.map(|_| ())));
        });
    }

    fn tidal_connected(&mut self, res: Result<(), String>) {
        self.ui.set_tidal_code("".into());
        match res {
            Ok(()) => {
                self.toast("Tidal is connected");
                if self.source() == MusicSource::Tidal {
                    self.boot();
                } else {
                    self.switch_source(MusicSource::Tidal);
                }
            }
            // an earlier press, replaced by the newest one: nothing to say
            Err(e) if e == kickgate_backend::tidal::SUPERSEDED => {}
            Err(e) => self.toast(&e),
        }
        self.refresh_settings();
    }

    /// The setup page: check the Client ID with Spotify, then log in in the browser.
    pub(super) fn setup_connect(&mut self, client_id: String) {
        self.ui.set_setup_busy(true);
        self.ui.set_setup_status("Checking with Spotify…".into());
        let ctx = self.ctx.clone();
        self.ctx.spawn(async move {
            let check = kickgate_backend::setup::check_client_id(client_id).await;
            // "unreachable" = couldn't check: try to log in anyway
            let go = check.result == "ok" || check.result == "unreachable";
            let res = if go {
                later(|app| app.ui.set_setup_status("Log in to Spotify in your browser, then come back here.".into()));
                Some(kickgate_backend::player::web_login(ctx, check.client_id.clone()).await)
            } else {
                None
            };
            later(move |app| {
                app.ui.set_setup_busy(false);
                match res {
                    None => app.ui.set_setup_status(check.message.into()),
                    Some(Err(e)) => app.ui.set_setup_status(e.into()),
                    Some(Ok(())) => {
                        app.ui.set_setup_status("".into());
                        app.toast("Spotify is connected");
                        app.boot();
                    }
                }
            });
        });
    }

    pub(super) fn save_lb(&mut self, token: String) {
        match kickgate_backend::listenbrainz::lb_set_token(self.ctx.clone(), token.clone()) {
            Ok(()) => {
                self.ui.set_lb_token("".into());
                self.toast(if token.trim().is_empty() { "ListenBrainz token removed" } else { "ListenBrainz token saved" });
            }
            // an earlier press, replaced by the newest one: nothing to say
            Err(e) if e == kickgate_backend::tidal::SUPERSEDED => {}
            Err(e) => self.toast(&e),
        }
        self.refresh_settings();
    }

    pub(super) fn refresh_settings(&mut self) {
        if self.ui.get_page() != Page::Settings {
            return;
        }
        // account
        let setup = kickgate_backend::setup::setup_status(self.ctx.clone());
        let name = self.ui.get_greeting().to_string();
        let first = name.split(", ").nth(1).map(|n| n.trim_end_matches('.').to_string()).unwrap_or_default();
        if setup.connected {
            self.ui.set_account_title(if first.is_empty() { "Connected".into() } else { first.into() });
            self.ui.set_account_desc("Connected through your own Spotify app. Spotify Premium is required to play.".into());
        } else {
            self.ui.set_account_title("Not connected".into());
            self.ui.set_account_desc("Paste your Spotify app's Client ID below and connect. Spotify Premium is required.".into());
        }
        if self.ui.get_client_id().is_empty() {
            self.ui.set_client_id(setup.client_id.into());
        }
        self.ui.set_version(format!("v{} BETA", kickgate_backend::app_info().version).into());
        // music source + Tidal
        self.ui.set_music_source(self.source().as_str().into());
        let td = kickgate_backend::tidal::status(&self.ctx);
        self.ui.set_tidal_connected(td.connected);
        self.ui.set_tidal_has_key(!td.client_id.is_empty());
        let key = match td.kind.as_str() {
            "official" => "Key: official developer key (browser login). Search and playlists work; songs can't play with it.",
            "code" => "Key: code-login key. Songs play inside Kickgate (FLAC when Tidal allows it, otherwise AAC).",
            _ if !td.client_id.is_empty() => "Key saved, not logged in yet. Its type shows after you connect.",
            _ => "No key saved yet.",
        };
        let tail = |v: &str| v.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<String>();
        let saved = if td.client_id.is_empty() {
            String::new()
        } else {
            format!(" Saved Client ID ends in …{}{}.", tail(&td.client_id), if td.has_secret { ", secret saved" } else { ", no secret" })
        };
        let key = format!("{key}{saved}");
        if td.connected {
            let who = if td.username.is_empty() { String::new() } else { format!(" as {}", td.username) };
            self.ui.set_tidal_title(format!("Connected{who}").into());
            self.ui.set_tidal_desc(format!("{key}{}", if td.country.is_empty() { String::new() } else { format!(" Country: {}.", td.country) }).into());
        } else {
            self.ui.set_tidal_title("Not connected".into());
            self.ui.set_tidal_desc(format!("{key} Paste a Tidal Client ID below and press Connect Tidal.").into());
        }
        if self.ui.get_tidal_client_id().is_empty() {
            self.ui.set_tidal_client_id(td.client_id.into());
        }
        // playback
        let learned = kickgate_backend::storage::rec_summary(self.ctx.storage());
        self.ui.set_learned(
            format!(
                "{} songs listened · {} removed from mixes. Kickgate notices which songs you finish, skip and like, and uses it for your radio and mixes. Kept on this computer only.",
                learned.listens, learned.disliked
            )
            .into(),
        );
        self.ui.set_lb_saved(kickgate_backend::listenbrainz::lb_has_token(self.ctx.clone()));
        self.ui.set_normalize(kickgate_backend::player::get_normalize(self.ctx.clone()));
        // AI filter
        let s = &self.filter;
        let tile = |label: &str, n: usize| StatTile { label: label.into(), value: n.to_string().into(), unit: SharedString::default() };
        let tiles = vec![
            tile("Confirmed AI artists", s.confirmed.len()),
            tile("Likely AI (strict)", s.suspects.len() + s.auto.len()),
            tile("Reported by you", s.reported.len()),
            tile("Hidden by you", s.hidden_artists.len() + s.hidden_tracks.len()),
        ];
        let note = format!(
            "To report a song, press … next to it and choose \"Report as AI\". {} Kickgate has checked {} artist{} automatically so far.",
            if s.from_github { "The community list is up to date with GitHub." } else { "The community list is the one that came with this version (GitHub couldn't be reached)." },
            s.checked,
            if s.checked == 1 { "" } else { "s" }
        );
        let allowed: HashSet<&str> = s.allowlist.iter().map(|a| a.id.as_str()).collect();
        let allow_btn = |id: &str| if allowed.contains(id) { ("Undo \"real artist\"", format!("unallow:{id}")) } else { ("Real artist", format!("allow:{id}")) };
        let evidence_row = |id: &str, name: &str, note: &str, tag: &str| {
            let (b, a) = allow_btn(id);
            let mut r = row(name, note, tag, b, a);
            r.link = "evidence".into();
            r.link_action = format!("evidence:{id}").into();
            r
        };
        let mut groups = vec![
            group(
                "Reported by you".into(),
                "Nothing yet. Songs you report as AI are hidden for you right away.",
                s.reported.iter().map(|r| row(&r.name, &if r.extra.is_empty() { String::new() } else { format!("Reported from \"{}\"", r.extra) }, "AI", "Undo", format!("unreport:{}", r.id))).collect(),
            ),
            group("Hidden artists".into(), "No hidden artists.", s.hidden_artists.iter().map(|r| row(&r.name, "", "", "Show again", format!("unhide-artist:{}", r.id))).collect()),
            group("Hidden songs".into(), "No hidden songs.", s.hidden_tracks.iter().map(|r| row(&r.name, &r.extra, "", "Show again", format!("unhide-song:{}", r.id))).collect()),
            group(
                "Found by the automatic check".into(),
                "Nothing suspicious yet. While you listen, Kickgate checks each new artist once: how many songs they put out, how fast, and whether they exist outside streaming.",
                s.auto
                    .iter()
                    .map(|r| {
                        let (b, a) = allow_btn(&r.id);
                        row(&r.name, &r.reasons.join(", "), "Maybe AI", b, a)
                    })
                    .collect(),
            ),
        ];
        if !s.allowlist.is_empty() {
            groups.push(group("Marked as real by you".into(), "", s.allowlist.iter().map(|r| row(&r.name, "", "", "Undo", format!("unallow:{}", r.id))).collect()));
        }
        groups.push(group(
            format!("Community list: confirmed AI ({})", s.confirmed.len()),
            "The blocklist is empty for now. Anyone can add AI artists with evidence: see CONTRIBUTING.md.",
            s.confirmed.iter().map(|b| evidence_row(&b.id, &b.name, &b.note, "AI")).collect(),
        ));
        groups.push(group(
            format!("Community list: likely AI ({})", s.suspects.len()),
            "None.",
            s.suspects.iter().map(|b| evidence_row(&b.id, &b.name, &b.note, "Maybe AI")).collect(),
        ));
        let (enabled, strict) = (s.enabled, s.strict);
        self.ui.set_ai_tiles(ModelRc::new(VecModel::from(tiles)));
        self.ui.set_hide_ai(enabled);
        self.ui.set_strict(strict);
        self.ui.set_ai_note(note.into());
        self.ui.set_ai_groups(ModelRc::new(VecModel::from(groups)));
    }
}
