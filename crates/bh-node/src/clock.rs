//! Moments as seconds since 1970, which is how they are sent: the page writes them out in the
//! language and time zone of its reader.

use std::time::{SystemTime, UNIX_EPOCH};

/// A clock before 1970 counts as 1970.
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The moment in a text like `2026-12-22T14:03:07Z`, the form `bh-tls` gives; `None` for any other.
pub(crate) fn from_text(text: &str) -> Option<u64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let (year, month, day) = three(date, '-')?;
    let (hour, minute, second) = three(time, ':')?;
    let in_range = (1970..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second <= 60;
    if !in_range {
        return None;
    }
    // Counted in years that begin on 1 March, so the leap day is the last day of a year.
    let year = if month <= 2 { year - 1 } else { year };
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = 365 * year + year / 4 - year / 100 + year / 400 + day_of_year;
    // 719468 days lie between 1 March of the year 0 and 1970.
    let days = days.checked_sub(719_468)?;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn three(text: &str, between: char) -> Option<(u64, u64, u64)> {
    let mut numbers = text.split(between).map(|part| part.parse::<u64>().ok());
    let found = (numbers.next()??, numbers.next()??, numbers.next()??);
    numbers.next().is_none().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_known_moments() {
        for (text, seconds) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2000-02-29T00:00:00Z", 951_782_400),
            ("2000-03-01T00:00:00Z", 951_868_800),
            ("2026-12-22T14:03:07Z", 1_797_948_187),
            ("2100-03-01T00:00:00Z", 4_107_542_400),
        ] {
            assert_eq!(from_text(text), Some(seconds), "{text}");
        }
    }

    #[test]
    fn refuses_other_texts() {
        for text in [
            "",
            "unknown",
            "2026-12-22",
            "2026-13-22T14:03:07Z",
            "2026-12-22T14:03Z",
            "2026-12-22T14:03:07:01Z",
            "1969-12-31T23:59:59Z",
            "18446744073709551615-01-01T00:00:00Z",
        ] {
            assert_eq!(from_text(text), None, "{text}");
        }
    }
}
