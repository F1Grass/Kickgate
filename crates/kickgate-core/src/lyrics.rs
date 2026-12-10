//! Synced lyrics: reads the common LRC format (`[01:02.34] a line`) and finds
//! the line that is being sung at a given moment.

/// One line of lyrics and when it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub ms: u32,
    pub text: String,
}

/// `mm:ss`, `mm:ss.xx` or `mm:ss.xxx` -> milliseconds.
fn stamp(t: &str) -> Option<u32> {
    let (m, rest) = t.split_once(':')?;
    let m: u32 = m.trim().parse().ok()?;
    let (s, frac) = rest.split_once(['.', ':']).unwrap_or((rest, ""));
    let s: u32 = s.trim().parse().ok()?;
    if s >= 60 {
        return None;
    }
    let frac_ms = match frac.len() {
        0 => 0,
        1 => frac.parse::<u32>().ok()? * 100,
        2 => frac.parse::<u32>().ok()? * 10,
        _ => frac[..3].parse::<u32>().ok()?,
    };
    Some((m * 60 + s) * 1000 + frac_ms)
}

/// Reads LRC text. Lines with several time stamps (a repeated chorus) appear
/// once per stamp; tags like `[ar:Artist]` and lines without a stamp are skipped.
/// The result is sorted by time.
pub fn parse_lrc(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(body) = rest.strip_prefix('[') {
            let Some(end) = body.find(']') else { break };
            match stamp(&body[..end]) {
                Some(ms) => stamps.push(ms),
                None => break, // a tag like [ar:...], not a time
            }
            rest = body[end + 1..].trim_start();
        }
        for ms in stamps {
            out.push(Line { ms, text: rest.trim().to_string() });
        }
    }
    out.sort_by_key(|l| l.ms);
    out
}

/// The index of the line sung at `position_ms` (None before the first line).
pub fn current(lines: &[Line], position_ms: u32) -> Option<usize> {
    match lines.partition_point(|l| l.ms <= position_ms) {
        0 => None,
        n => Some(n - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lines_tags_and_repeats() {
        let lrc = "[ar:Someone]\n[ti:Song]\n[00:12.50] First line\n[00:15.00][01:20.00]Chorus\n[00:17.123]Third\nno stamp here\n[00:19]\n";
        let l = parse_lrc(lrc);
        assert_eq!(
            l,
            vec![
                Line { ms: 12_500, text: "First line".into() },
                Line { ms: 15_000, text: "Chorus".into() },
                Line { ms: 17_123, text: "Third".into() },
                Line { ms: 19_000, text: "".into() },
                Line { ms: 80_000, text: "Chorus".into() },
            ]
        );
    }

    #[test]
    fn finds_the_current_line() {
        let l = parse_lrc("[00:10.00]a\n[00:20.00]b\n[00:30.00]c");
        assert_eq!(current(&l, 0), None);
        assert_eq!(current(&l, 10_000), Some(0));
        assert_eq!(current(&l, 25_000), Some(1));
        assert_eq!(current(&l, 99_000), Some(2));
        assert_eq!(current(&[], 5), None);
    }
}
