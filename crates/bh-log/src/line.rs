//! One event as one line of text.

use std::time::SystemTime;

use crate::Level;
use crate::time::timestamp;

const MAX_BYTES: usize = 8_192;
const CUT: &str = " ...(cut)";

/// The line without its line end. Whatever the text holds, the result is a single line.
pub(crate) fn build_line(moment: SystemTime, level: Level, target: &str, text: &str) -> String {
    let mut line = format!("{} {:<5} ", timestamp(moment), level.label());
    let whole = push_escaped(&mut line, target)
        && push_escaped(&mut line, "  ")
        && push_escaped(&mut line, text);
    if !whole {
        line.push_str(CUT);
    }
    line
}

/// Appends `text` with line breaks and control characters written out. Returns false when the
/// line is full, which leaves no character or escape half written.
fn push_escaped(line: &mut String, text: &str) -> bool {
    for character in text.chars() {
        let before = line.len();
        match character {
            '\n' => line.push_str("\\n"),
            // The two Unicode separators are not control characters, but viewers break on them.
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => {
                line.extend(c.escape_unicode());
            }
            c => line.push(c),
        }
        if line.len() > MAX_BYTES {
            line.truncate(before);
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    fn line(text: &str) -> String {
        let moment = UNIX_EPOCH + Duration::from_millis(1_797_948_187_123);
        build_line(moment, Level::Warn, "bh_tls::files", text)
    }

    #[test]
    fn has_time_level_target_and_text() {
        assert_eq!(
            line("the sentence"),
            "2026-12-22T14:03:07.123Z WARN  bh_tls::files  the sentence"
        );
    }

    #[test]
    fn a_line_break_cannot_forge_a_second_line() {
        let built = line("a\nb\r\nc\u{2028}d");
        assert!(built.ends_with("a\\nb\\u{d}\\nc\\u{2028}d"), "{built}");
        assert!(!built.contains(['\n', '\r', '\u{2028}']));
    }

    #[test]
    fn control_characters_are_written_out() {
        assert!(line("a\u{1b}[31m\tb\0").ends_with("a\\u{1b}[31m\\u{9}b\\u{0}"));
    }

    #[test]
    fn a_line_of_exactly_the_limit_stays_whole() {
        let room = MAX_BYTES - line("").len();
        let built = line(&"a".repeat(room));
        assert_eq!(built.len(), MAX_BYTES);
        assert!(!built.ends_with(CUT));
    }

    #[test]
    fn a_long_line_is_cut_on_a_character_border() {
        let room = MAX_BYTES - line("").len();
        let built = line(&"a".repeat(room + 1));
        assert_eq!(built.len(), MAX_BYTES + CUT.len());
        assert!(built.ends_with(CUT));

        // Two bytes each: an odd amount of room leaves one byte unused.
        for padding in ["", "x"] {
            let built = line(&format!("{padding}{}", "é".repeat(MAX_BYTES)));
            let kept = built.len() - CUT.len();
            assert!(kept == MAX_BYTES || kept == MAX_BYTES - 1, "{kept}");
            assert!(built.ends_with(&format!("é{CUT}")));
        }
    }
}
