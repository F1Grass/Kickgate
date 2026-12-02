//! "Wednesday 2 December" and "Good afternoon" in the computer's own time zone.

use chrono::{Datelike, Local, Timelike};

pub fn date_and_greeting() -> (String, &'static str) {
    let now = Local::now();
    (format!("{} {} {}", now.format("%A"), now.day(), now.format("%B")), greeting(now.hour()))
}

pub fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn greets_by_the_hour() {
        assert_eq!(super::greeting(9), "Good morning");
        assert_eq!(super::greeting(14), "Good afternoon");
        assert_eq!(super::greeting(23), "Good evening");
        assert_eq!(super::greeting(2), "Good evening");
    }
}
