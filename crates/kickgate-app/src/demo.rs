//! Made-up songs for screenshots and for trying the window without Spotify
//! (`KICKGATE_DEMO=1`). All names are invented.

use kickgate_backend::library::Playlist;
use kickgate_backend::spotify::UiTrack;
use kickgate_core::model::Artist;

use crate::app::App;

const ARTISTS: &[&str] = &["Velvet Harbor", "Nova Lune", "The Paper Tides", "Kairo Blue", "Juno Vale", "Ashgrove", "Lumen Drift", "Mira Solenne", "Static Orchard", "Coastal Ghosts", "Odessa Ray", "Northbound Echo", "Felix Marrow"];
const TITLES: &[&str] = &[
    "Midnight Hearts", "Silver Static", "Lost Satellites", "Paper Roads", "Glass Lights", "Hidden Dreams", "Velvet Mirrors", "Ocean Rain", "Glass Rivers",
    "Hidden Fire", "Velvet Signals", "Ocean Echoes", "Electric Weather", "Slow Comets", "Amber Hours", "Neon Harbour", "Quiet Engines", "Golden Static",
];

fn song(i: usize) -> UiTrack {
    let a = ARTISTS[i % ARTISTS.len()];
    UiTrack {
        id: format!("demo-{i}"),
        uri: format!("spotify:track:demo{i}"),
        name: TITLES[i % TITLES.len()].to_string(),
        artists: vec![Artist { id: format!("a{}", i % ARTISTS.len()), name: a.to_string() }],
        album: format!("{} EP", TITLES[(i * 7 + 3) % TITLES.len()]),
        duration_ms: 150_000 + (i as u32 * 17_000) % 90_000,
        cover_url: cover((i * 7 + 3) % TITLES.len()),
        isrc: None,
    }
}

/// Covers for screenshots: `KICKGATE_DEMO_COVERS=http://127.0.0.1:8000` serves
/// made-up pictures named `0.jpg`, `1.jpg`... Without it the tiles show letters.
fn cover(n: usize) -> Option<String> {
    std::env::var("KICKGATE_DEMO_COVERS").ok().map(|base| format!("{}/{n}.jpg", base.trim_end_matches('/')))
}

pub fn songs(n: usize) -> Vec<UiTrack> {
    (0..n).map(|i| song(i * 5 + 3)).collect()
}

pub fn fill(app: &mut App) {
    let mixes = (0..4).map(|m| (ARTISTS[m].to_string(), (0..8).map(|i| song(m * 5 + i)).collect())).collect();
    let on_repeat = (0..9).map(|i| song(i * 2 + 1)).collect();
    let recent = (0..9).map(|i| song(i * 3 + 2)).collect();
    let names = ["Late Night Drive", "Morning Coffee", "Gym Rotation", "Indie Finds", "Rainy Day", "Chill Sundays", "Focus Deep", "Road Trip 2026", "Throwbacks", "Party Starters", "Acoustic Evenings"];
    let mut playlists = vec![Playlist { id: "liked".into(), name: "Liked Songs".into(), owner: "You".into(), total: 64, cover_url: None }];
    playlists.extend(names.iter().enumerate().map(|(i, n)| Playlist { id: format!("p{i}"), name: n.to_string(), owner: "You".into(), total: 20 + i as u32, cover_url: cover(TITLES.len() + i) }));
    let queue = (0..12).map(|i| song(i + 8)).collect();
    app.ui.set_avatar("A".into());
    let (_, greeting) = crate::clock::date_and_greeting();
    app.ui.set_greeting(format!("{greeting}, Alex.").into());
    app.set_demo((mixes, on_repeat, recent), playlists, queue);
}

/// Made-up radio stations (no stream: only for screenshots).
pub fn stations() -> Vec<kickgate_backend::world_radio::Station> {
    let names = ["Harbor FM", "Radio Lumen", "Night Owl Jazz", "Static Pop 24", "Coastal Classics", "Drift Lounge", "Northbound Rock", "Amber Talk", "Velvet Soul", "City Pulse", "Orchard Folk", "Neon Waves"];
    let places = [("Bulgaria", "BG"), ("Portugal", "PT"), ("Canada", "CA"), ("Japan", "JP"), ("Germany", "DE"), ("Brazil", "BR")];
    let tags = ["pop", "jazz", "rock", "lounge", "classical", "news", "soul", "electronic"];
    names
        .iter()
        .enumerate()
        .map(|(i, n)| kickgate_backend::world_radio::Station {
            id: format!("demo-station-{i}"),
            name: n.to_string(),
            country: places[i % places.len()].0.into(),
            country_code: places[i % places.len()].1.into(),
            tags: vec![tags[i % tags.len()].into(), tags[(i + 3) % tags.len()].into()],
            ..Default::default()
        })
        .collect()
}

/// Made-up listening stats for screenshots.
pub fn stats() -> kickgate_backend::filters::StatsView {
    use kickgate_backend::filters::{StatsView, TopRow};
    let stats = kickgate_core::stats::Stats {
        minutes: 1834,
        plays: 612,
        skips: 87,
        finished: 431,
        songs: 288,
        artists: 97,
        by_hour: vec![4, 1, 0, 0, 0, 0, 2, 18, 41, 36, 22, 25, 30, 28, 33, 40, 52, 61, 74, 88, 95, 70, 38, 12],
        by_weekday: vec![210, 245, 190, 260, 310, 380, 239],
        streak_days: 9,
        best_streak_days: 23,
        ..Default::default()
    };
    let tracks = (0..10)
        .map(|i| {
            let t = song(i * 3 + 1);
            TopRow { id: t.id, name: t.name, artist: t.artists[0].name.clone(), cover: None, plays: 40 - i as u32 * 3, minutes: 130 - i as u32 * 9 }
        })
        .collect();
    let artist_rows = (0..10)
        .map(|i| TopRow { id: format!("a{i}"), name: ARTISTS[i % ARTISTS.len()].into(), artist: String::new(), cover: None, plays: 90 - i as u32 * 7, minutes: 300 - i as u32 * 22 })
        .collect();
    StatsView { stats, tracks, artist_rows }
}

/// Made-up "your styles" for the demo window.
pub fn my_styles() -> kickgate_backend::genres::MyStyles {
    let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
    kickgate_backend::genres::MyStyles {
        mine: v(&["indie pop", "dream pop", "indie rock", "shoegaze", "synthpop", "bedroom pop", "alt-folk"]),
        close: v(&["chillwave", "post-punk revival", "art pop", "slowcore", "neo-psychedelia"]),
    }
}
