//! "Playlist from a mood": reads a short description ("rainy evening",
//! "gym", "дъждовна вечер") and turns it into a Flow mood and, if the words
//! name one, a style. Simple word lists, English and Bulgarian, no AI service.

use crate::flow::Mood;

/// What Kickgate understood from the words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub mood: Mood,
    /// a style from Flow's list, when the words name one
    pub style: Option<&'static str>,
}

const MOODS: &[(Mood, &[&str])] = &[
    (
        Mood::Chill,
        &[
            "rain", "rainy", "evening", "night", "late", "sleep", "sleepy", "calm", "relax", "relaxing", "chill", "sunday", "coffee", "morning", "sad",
            "cozy", "cosy", "autumn", "fall", "snow", "winter", "lazy", "soft", "slow", "quiet", "melancholy", "lonely", "tea", "beach", "sunset",
            "дъжд", "дъждовна", "дъждовен", "вечер", "нощ", "сън", "спокойно", "спокойна", "релакс", "кафе", "сутрин", "тъжно", "тъжна", "есен",
            "зима", "сняг", "бавно", "тихо", "залез", "море",
        ],
    ),
    (
        Mood::Energy,
        &[
            "gym", "workout", "run", "running", "sport", "training", "train", "pump", "hype", "energy", "power", "fast", "angry", "fight", "drive",
            "driving", "road", "lift", "cardio", "motivation", "фитнес", "спорт", "тренировка", "бягане", "енергия", "шофиране", "път", "мотивация",
            "бързо", "яд",
        ],
    ),
    (
        Mood::Focus,
        &[
            "focus", "study", "studying", "work", "working", "coding", "code", "programming", "reading", "read", "concentrate", "concentration",
            "homework", "exam", "office", "учене", "уча", "работа", "фокус", "четене", "изпит", "домашно",
        ],
    ),
    (
        Mood::Party,
        &[
            "party", "dance", "dancing", "club", "friday", "saturday", "celebration", "celebrate", "birthday", "summer", "festival", "drinks",
            "купон", "парти", "танци", "клуб", "петък", "събота", "рожден", "лято", "фестивал",
        ],
    ),
    (Mood::Discover, &["new", "discover", "surprise", "unknown", "different", "fresh", "ново", "нови", "изненада", "различно"]),
];

/// Words that name a style, and the style in Flow's list.
const STYLES: &[(&str, &str)] = &[
    ("lofi", "lo-fi hip hop"),
    ("lo-fi", "lo-fi hip hop"),
    ("rap", "hip hop"),
    ("hiphop", "hip hop"),
    ("hip-hop", "hip hop"),
    ("рап", "hip hop"),
    ("jazz", "jazz"),
    ("джаз", "jazz"),
    ("rock", "rock"),
    ("рок", "rock"),
    ("metal", "metal"),
    ("метъл", "metal"),
    ("techno", "techno"),
    ("техно", "techno"),
    ("house", "house"),
    ("хаус", "house"),
    ("edm", "electronic"),
    ("electronic", "electronic"),
    ("електронна", "electronic"),
    ("classical", "classical"),
    ("piano", "classical"),
    ("класика", "classical"),
    ("пиано", "classical"),
    ("ambient", "ambient"),
    ("synthwave", "synthwave"),
    ("80s", "synthwave"),
    ("retro", "synthwave"),
    ("ретро", "synthwave"),
    ("rnb", "r&b"),
    ("r&b", "r&b"),
    ("kpop", "k-pop"),
    ("k-pop", "k-pop"),
    ("latin", "reggaeton"),
    ("reggaeton", "reggaeton"),
    ("реггетон", "reggaeton"),
    ("afro", "afrobeats"),
    ("afrobeats", "afrobeats"),
    ("country", "country"),
    ("кънтри", "country"),
    ("folk", "folk"),
    ("фолк", "folk"),
    ("punk", "punk rock"),
    ("пънк", "punk rock"),
    ("trap", "trap"),
    ("трап", "trap"),
    ("soul", "soul"),
    ("соул", "soul"),
    ("funk", "funk"),
    ("фънк", "funk"),
    ("dnb", "drum and bass"),
    ("drum", "drum and bass"),
    ("indie", "indie rock"),
    ("инди", "indie rock"),
    ("pop", "pop"),
    ("поп", "pop"),
];

/// The words of `text`, lower case, without punctuation.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '&'))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

/// Reads a description. The mood with the most matching words wins (ties go
/// to the first in the list); no match means "any mood".
pub fn read(text: &str) -> Reading {
    let ws = words(text);
    let matches = |list: &[&str]| ws.iter().filter(|w| list.iter().any(|k| w.as_str() == *k || (k.chars().count() >= 4 && w.starts_with(k)))).count();
    let mut best = (0, Mood::Any);
    for (mood, list) in MOODS {
        let n = matches(list);
        if n > best.0 {
            best = (n, *mood);
        }
    }
    let style = ws.iter().find_map(|w| STYLES.iter().find(|(k, _)| w == k).map(|(_, s)| *s));
    Reading { mood: best.1, style }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_moods_in_english_and_bulgarian() {
        assert_eq!(read("rainy evening").mood, Mood::Chill);
        assert_eq!(read("Gym, leg day!").mood, Mood::Energy);
        assert_eq!(read("studying for an exam").mood, Mood::Focus);
        assert_eq!(read("friday party").mood, Mood::Party);
        assert_eq!(read("дъждовна вечер").mood, Mood::Chill);
        assert_eq!(read("тренировка във фитнеса").mood, Mood::Energy);
        assert_eq!(read("something").mood, Mood::Any);
    }

    #[test]
    fn finds_a_style_when_named() {
        assert_eq!(read("lofi for coding"), Reading { mood: Mood::Focus, style: Some("lo-fi hip hop") });
        assert_eq!(read("late night jazz").style, Some("jazz"));
        assert_eq!(read("рап за бягане").style, Some("hip hop"));
        assert_eq!(read("rainy evening").style, None);
    }
}
