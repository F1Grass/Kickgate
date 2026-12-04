//! Flow: one button, endless music made for you (like Deezer's Flow).
//!
//! You pick a mood (Chill, Energy, Focus, Party or Discover) and, if you like,
//! a style: one of hundreds of genres, down to niche subgenres, or "random",
//! where Kickgate chooses a style that suits the mood. Without a style Flow
//! follows your own taste.
//!
//! The app (src-tauri/src/flow_build.rs) gathers candidate songs and tells us
//! where each one came from ([`FlowSignals`]); this module scores them for the
//! mood, removes AI songs, keeps the artists varied and says *why* each song
//! was picked. Mood is judged from the song's energy and tempo when they are
//! known (src-tauri/src/features.rs), so there are no sliders to fiddle with.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::ai_filter::AiFilter;
use crate::model::{AudioFeatures, Track};
use crate::taste::Taste;
use crate::why;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mood {
    /// no particular mood: just you
    Any,
    Chill,
    Energy,
    Focus,
    Party,
    Discover,
}

impl Mood {
    pub fn label(self) -> &'static str {
        match self {
            Mood::Any => "Any mood",
            Mood::Chill => "Chill",
            Mood::Energy => "Energy",
            Mood::Focus => "Focus",
            Mood::Party => "Party",
            Mood::Discover => "Discover",
        }
    }

    /// Styles Kickgate may choose when you let it pick ("random style").
    pub fn random_styles(self) -> &'static [&'static str] {
        match self {
            Mood::Chill => &[
                "lo-fi hip hop", "chillout", "downtempo", "trip hop", "ambient", "bossa nova", "neo soul", "dream pop",
                "chillwave", "lounge", "indie folk", "acid jazz", "nu jazz", "bedroom pop", "smooth jazz",
            ],
            Mood::Energy => &[
                "drum and bass", "hard rock", "punk rock", "electro house", "trap", "hardstyle", "metalcore", "big beat",
                "dubstep", "pop punk", "techno", "grime", "hard techno", "thrash metal", "eurodance",
            ],
            Mood::Focus => &[
                "ambient", "post-rock", "modern classical", "idm", "minimalism", "lo-fi hip hop", "jazz", "piano",
                "dub techno", "instrumental hip hop", "neoclassical", "downtempo", "space ambient", "math rock", "film score",
            ],
            Mood::Party => &[
                "dance-pop", "house", "reggaeton", "disco", "nu-disco", "afrobeats", "funk", "eurodance", "tech house",
                "dancehall", "uk garage", "amapiano", "moombahton", "latin pop", "hip hop",
            ],
            Mood::Any | Mood::Discover => &[],
        }
    }

    /// ListenBrainz radio mode: "easy" stays close to the style, "medium" wanders further.
    pub fn lb_mode(self) -> &'static str {
        match self {
            Mood::Discover => "medium",
            _ => "easy",
        }
    }

    /// How well a song's sound fits this mood: 1 = perfect, -1 = not at all.
    pub fn fit(self, f: &AudioFeatures) -> f32 {
        // (energy from, to) and (tempo from, to); outside the range the fit drops off softly
        let (e, b) = match self {
            Mood::Chill => ((0.0, 0.5, 0.3), (60.0, 115.0, 30.0)),
            Mood::Energy => ((0.7, 1.0, 0.3), (110.0, 190.0, 30.0)),
            Mood::Focus => ((0.25, 0.6, 0.25), (70.0, 125.0, 30.0)),
            Mood::Party => ((0.65, 1.0, 0.3), (100.0, 135.0, 20.0)),
            Mood::Any | Mood::Discover => return 0.0,
        };
        // a slow song detected at double speed is still a slow song
        let bpm = if f.bpm > b.1 + b.2 && f.bpm / 2.0 >= b.0 - b.2 { f.bpm / 2.0 } else { f.bpm };
        let tempo = band(bpm, b.0, b.1, b.2);
        if energy_unknown(f) {
            return 0.5 * tempo;
        }
        0.7 * band(f.energy, e.0, e.1, e.2) + 0.3 * tempo
    }

    fn sound_reason(self) -> &'static str {
        match self {
            Mood::Chill => "Calm and easy, right for Chill",
            Mood::Energy => "High energy",
            Mood::Focus => "Steady sound that won't distract you",
            Mood::Party => "Danceable tempo for a party",
            Mood::Any | Mood::Discover => "",
        }
    }
}

/// Deezer only knows the tempo; Kickgate then stores energy 0.5 and no key.
fn energy_unknown(f: &AudioFeatures) -> bool {
    f.key.is_none() && (f.energy - 0.5).abs() < f32::EPSILON
}

/// 1 inside `lo..=hi`, falling linearly to -1 at `soft` outside it.
fn band(x: f32, lo: f32, hi: f32, soft: f32) -> f32 {
    let d = if x < lo { lo - x } else if x > hi { x - hi } else { 0.0 };
    (1.0 - 2.0 * d / soft).max(-1.0)
}

const GENRES_TXT: &str = include_str!("../data/genres.txt");

/// Kickgate's built-in genres (hundreds, from pop to dungeon synth). The app adds
/// MusicBrainz's full list to these when it can download it.
pub fn builtin_genres() -> Vec<&'static str> {
    GENRES_TXT.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
}

/// A style for "random style": one that suits the mood, not one of `avoid`
/// (styles played lately). Discover picks from every genre, Any from every mood's styles.
pub fn random_style(mood: Mood, salt: u64, avoid: &[String]) -> String {
    let all = builtin_genres();
    let list: Vec<&str> = match mood {
        Mood::Discover => all,
        Mood::Any => [Mood::Chill, Mood::Energy, Mood::Focus, Mood::Party].iter().flat_map(|m| m.random_styles().iter().copied()).collect(),
        m => m.random_styles().to_vec(),
    };
    let fresh: Vec<&str> = list.iter().copied().filter(|g| !avoid.iter().any(|a| a == g)).collect();
    let pool = if fresh.is_empty() { &list } else { &fresh };
    let i = (salt.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 33) as usize % pool.len().max(1);
    pool.get(i).map(|s| s.to_string()).unwrap_or_else(|| "pop".into())
}

/// Where a Flow candidate came from.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlowSignals {
    /// Position in ListenBrainz's radio (0 = closest match).
    #[serde(default)]
    pub lb_rank: Option<u32>,
    /// The song was found for the chosen style (genre).
    #[serde(default)]
    pub in_style: bool,
    /// The artist is known to play the chosen style (or is one of its artists' close
    /// relatives): ranked above songs only tagged with it by listeners.
    #[serde(default)]
    pub style_fit: bool,
    /// In your Liked Songs.
    #[serde(default)]
    pub liked: bool,
    /// The artist is one of your most played.
    #[serde(default)]
    pub top_artist: bool,
    /// You already know this artist (liked songs or most played).
    #[serde(default)]
    pub known_artist: bool,
    /// The ListenBrainz radio started from this artist (when following your taste).
    #[serde(default)]
    pub seed_artist: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FlowCandidate {
    pub track: Track,
    #[serde(default)]
    pub signals: FlowSignals,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FlowPick {
    pub id: String,
    /// "Why this?": short reasons, strongest first.
    pub why: Vec<String>,
}

/// Most songs by one artist in a Flow batch.
pub const MAX_PER_ARTIST: usize = 2;

fn score(c: &FlowCandidate, mood: Mood) -> f32 {
    let s = &c.signals;
    let discover = mood == Mood::Discover;
    let mut v = 0.0;
    if let Some(rank) = s.lb_rank {
        v += 5.0 - (rank as f32 * 0.08).min(3.0);
    }
    if s.in_style {
        v += 2.5;
    }
    if s.style_fit {
        v += 4.0;
    }
    if s.liked {
        v += if discover { -3.0 } else { 1.2 };
    }
    if s.top_artist {
        v += if discover { -2.5 } else { 1.5 };
    } else if s.known_artist && discover {
        v -= 1.5;
    }
    if let Some(f) = &c.track.features {
        v += 3.0 * mood.fit(f);
    }
    v
}

fn reasons(c: &FlowCandidate, mood: Mood, style: Option<&str>) -> Vec<String> {
    let s = &c.signals;
    let artist = c.track.artists.first().map(|a| a.name.as_str()).unwrap_or("this artist");
    let mut out: Vec<(f32, String)> = Vec::new();
    match (s.lb_rank, style, s.seed_artist.as_deref()) {
        (Some(_), Some(st), _) => out.push((6.0, format!("Loved by {st} listeners"))),
        (Some(_), None, Some(seed)) => out.push((6.0, format!("Fans of {seed} play this"))),
        _ => {}
    }
    if (s.in_style && s.lb_rank.is_none()) || s.style_fit {
        if let Some(st) = style {
            out.push((5.0, format!("Fits your style: {st}")));
        }
    }
    if mood == Mood::Discover && !s.known_artist && !s.liked {
        out.push((4.0, "New artist for you".into()));
    }
    if let Some(f) = &c.track.features {
        let fit = mood.fit(f);
        if fit > 0.35 {
            out.push((3.0 + fit, mood.sound_reason().into()));
        }
    }
    if s.liked {
        out.push((2.0, "From your Liked Songs".into()));
    }
    if s.top_artist {
        out.push((1.5, format!("You play {artist} a lot")));
    }
    why::finish(out)
}

/// Picks the next Flow songs: AI songs, excluded and disliked songs removed,
/// best fits first, never the same artist twice in a row and at most
/// [`MAX_PER_ARTIST`] per artist. `jitter` adds a small random value per song.
#[allow(clippy::too_many_arguments)]
pub fn plan(
    candidates: Vec<FlowCandidate>,
    mood: Mood,
    style: Option<&str>,
    exclude_ids: &HashSet<String>,
    filter: &AiFilter,
    taste: &Taste,
    jitter: impl Fn(&str) -> f32,
    limit: usize,
) -> Vec<FlowPick> {
    let mut seen = HashSet::new();
    let mut pool: Vec<(f32, FlowCandidate)> = candidates
        .into_iter()
        .filter(|c| !exclude_ids.contains(&c.track.id))
        .filter(|c| !filter.hides(&c.track))
        .filter(|c| !taste.is_disliked(&c.track.id, None))
        .filter(|c| seen.insert(c.track.id.clone()))
        .map(|c| (score(&c, mood) + 0.6 * taste.boost(&c.track, None) + jitter(&c.track.id), c))
        // clearly the wrong mood: leave it out rather than ruin the flow
        .filter(|(_, c)| c.track.features.as_ref().is_none_or(|f| mood.fit(f) > -0.3))
        .collect();
    pool.sort_by(|a, b| b.0.total_cmp(&a.0));

    let main = |t: &Track| t.artists.first().map(|a| a.id.clone()).unwrap_or_default();
    let mut out = Vec::new();
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut last: Option<String> = None;
    while out.len() < limit {
        let Some(i) = pool.iter().position(|(_, c)| {
            let a = main(&c.track);
            Some(&a) != last.as_ref() && per_artist.get(&a).copied().unwrap_or(0) < MAX_PER_ARTIST
        }) else {
            break;
        };
        let (_, c) = pool.remove(i);
        let a = main(&c.track);
        *per_artist.entry(a.clone()).or_default() += 1;
        last = Some(a);
        out.push(FlowPick { why: reasons(&c, mood, style), id: c.track.id });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_filter::Blocklist;
    use crate::model::{Artist, CamelotKey};

    fn t(id: &str, artist: &str, f: Option<(f32, f32)>) -> Track {
        Track {
            id: id.into(),
            name: id.into(),
            artists: vec![Artist { id: artist.into(), name: artist.to_uppercase() }],
            duration_ms: 1,
            features: f.map(|(bpm, energy)| AudioFeatures { bpm, key: Some(CamelotKey { number: 1, major: true }), energy }),
        }
    }
    fn c(track: Track, signals: FlowSignals) -> FlowCandidate {
        FlowCandidate { track, signals }
    }
    fn filter() -> AiFilter {
        AiFilter::new(Blocklist::from_toml("[[artist]]\nid = \"ai\"\nname = \"AI\"\nevidence = \"x\"\n").unwrap())
    }
    fn ids(p: &[FlowPick]) -> Vec<&str> {
        p.iter().map(|x| x.id.as_str()).collect()
    }

    #[test]
    fn genre_list_is_big_and_has_niche_styles() {
        let g = builtin_genres();
        assert!(g.len() > 300);
        for niche in ["dungeon synth", "blackgaze", "chalga", "drift phonk", "midwest emo"] {
            assert!(g.contains(&niche), "{niche} missing");
        }
        let unique: HashSet<_> = g.iter().collect();
        assert_eq!(unique.len(), g.len(), "no genre twice");
    }

    #[test]
    fn mood_decides_between_calm_and_loud_songs() {
        let list = || vec![c(t("calm", "a", Some((85.0, 0.2))), FlowSignals::default()), c(t("loud", "b", Some((150.0, 0.95))), FlowSignals::default())];
        let none = HashSet::new();
        let chill = plan(list(), Mood::Chill, None, &none, &filter(), &Taste::default(), |_| 0.0, 10);
        assert_eq!(ids(&chill), vec!["calm"], "a very loud song is left out of Chill");
        let energy = plan(list(), Mood::Energy, None, &none, &filter(), &Taste::default(), |_| 0.0, 10);
        assert_eq!(ids(&energy), vec!["loud"]);
        assert_eq!(chill[0].why, vec!["Calm and easy, right for Chill"]);
    }

    #[test]
    fn discover_prefers_artists_you_dont_know() {
        let list = vec![
            c(t("known", "a", None), FlowSignals { liked: true, known_artist: true, in_style: true, ..Default::default() }),
            c(t("new", "b", None), FlowSignals { in_style: true, ..Default::default() }),
        ];
        let p = plan(list, Mood::Discover, Some("shoegaze"), &HashSet::new(), &filter(), &Taste::default(), |_| 0.0, 10);
        assert_eq!(ids(&p), vec!["new", "known"]);
        assert_eq!(p[0].why, vec!["Fits your style: shoegaze", "New artist for you"]);
    }

    #[test]
    fn varied_artists_no_ai_no_excluded() {
        let s = || FlowSignals { lb_rank: Some(0), ..Default::default() };
        let list = vec![
            c(t("a1", "a", None), s()),
            c(t("a2", "a", None), s()),
            c(t("a3", "a", None), s()),
            c(t("b1", "b", None), s()),
            c(t("ai1", "ai", None), s()),
            c(t("x", "x", None), s()),
        ];
        let exclude: HashSet<String> = ["x".to_string()].into();
        let p = plan(list, Mood::Chill, Some("ambient"), &exclude, &filter(), &Taste::default(), |_| 0.0, 10);
        assert_eq!(ids(&p), vec!["a1", "b1", "a2"]);
        assert_eq!(p[0].why[0], "Loved by ambient listeners");
    }

    #[test]
    fn random_style_suits_the_mood_and_avoids_recent_ones() {
        for salt in 0..50 {
            let s = random_style(Mood::Chill, salt, &[]);
            assert!(Mood::Chill.random_styles().contains(&s.as_str()));
        }
        let all_but_one: Vec<String> = Mood::Party.random_styles()[1..].iter().map(|s| s.to_string()).collect();
        assert_eq!(random_style(Mood::Party, 7, &all_but_one), Mood::Party.random_styles()[0]);
        assert!(builtin_genres().contains(&random_style(Mood::Discover, 3, &[]).as_str()));
    }

    #[test]
    fn double_time_tempo_counts_as_slow() {
        let f = AudioFeatures { bpm: 170.0, key: Some(CamelotKey { number: 1, major: false }), energy: 0.3 };
        assert!(Mood::Chill.fit(&f) > 0.8);
    }
}
