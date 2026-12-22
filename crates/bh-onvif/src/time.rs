//! The times and durations ONVIF writes.

use std::time::Duration;

use bh_media::UtcMicros;

const SECOND: i64 = 1_000_000;

/// Date and time of day as numbers. `None` when they are none.
pub(crate) fn from_parts(date: [i64; 3], time: [i64; 3]) -> Option<UtcMicros> {
    let ([year, month, day], [hour, minute, second]) = (date, time);
    let possible = (1970..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..=23).contains(&hour)
        && (0..=59).contains(&minute)
        && (0..=60).contains(&second);
    if !possible {
        return None;
    }
    // The year begins with March here, so a leap day is its last.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days =
        year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 1 - 719_468;
    UtcMicros::new((days * 86_400 + hour * 3_600 + minute * 60 + second) * SECOND).ok()
}

/// `2026-12-22T10:11:12.5Z` or with `+01:00` behind it. Without a zone it is read as UTC.
/// Parts of a second are left out: nothing here needs them.
pub(crate) fn parse_time(text: &str) -> Option<UtcMicros> {
    let (date, time) = text.trim().split_once('T')?;
    let end = time.find(['Z', '+', '-']).unwrap_or(time.len());
    let (time, zone) = time.split_at(end);
    let time = time.split_once('.').map_or(time, |(whole, _)| whole);
    let local = from_parts(three(date, '-')?, three(time, ':')?)?;
    let behind = |zone: &str| -> Option<i64> {
        let (hours, minutes) = zone.split_once(':')?;
        let (hours, minutes) = (hours.parse::<u8>().ok()?, minutes.parse::<u8>().ok()?);
        Some((i64::from(hours) * 60 + i64::from(minutes)) * 60 * SECOND)
    };
    let offset = match zone.split_at_checked(1) {
        Some(("+", zone)) => behind(zone)?,
        Some(("-", zone)) => -behind(zone)?,
        _ => 0,
    };
    UtcMicros::new(local.get() - offset).ok()
}

fn three(text: &str, between: char) -> Option<[i64; 3]> {
    let mut parts = text.split(between).map(|part| part.parse::<u16>());
    let three = [parts.next()?, parts.next()?, parts.next()?];
    if parts.next().is_some() {
        return None;
    }
    let [one, two, three] = three;
    Some([one.ok()?.into(), two.ok()?.into(), three.ok()?.into()])
}

/// `PT1M30S`. Years and months have no fixed length and are refused.
pub(crate) fn parse_duration(text: &str) -> Option<Duration> {
    let rest = text.trim().strip_prefix('P')?;
    let (date, time) = rest.split_once('T').unwrap_or((rest, ""));
    let days = sum(date, &[('D', 86_400.0)])?;
    let time = sum(time, &[('H', 3_600.0), ('M', 60.0), ('S', 1.0)])?;
    Duration::try_from_secs_f64(days + time).ok()
}

fn sum(mut text: &str, units: &[(char, f64)]) -> Option<f64> {
    let mut seconds = 0.0;
    while !text.is_empty() {
        let end = text.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
        let (number, rest) = text.split_at(end);
        let mut behind = rest.chars();
        let unit = behind.next()?;
        let (_, factor) = units.iter().find(|(name, _)| *name == unit)?;
        seconds += number.parse::<f64>().ok()? * factor;
        text = behind.as_str();
    }
    Some(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> Option<String> {
        parse_time(text).map(|time| time.to_string())
    }

    #[test]
    fn times_are_read() {
        for (text, utc) in [
            ("1970-01-01T00:00:00Z", "1970-01-01T00:00:00Z"),
            ("2028-02-29T23:59:59Z", "2028-02-29T23:59:59Z"),
            (" 2026-12-22T10:11:12.345Z ", "2026-12-22T10:11:12Z"),
            ("2026-12-22T00:30:00+01:00", "2026-12-21T23:30:00Z"),
            ("2026-12-31T23:30:00-05:30", "2027-01-01T05:00:00Z"),
            ("2026-12-22T10:11:12", "2026-12-22T10:11:12Z"),
        ] {
            assert_eq!(shown(text).as_deref(), Some(utc));
        }
    }

    #[test]
    fn what_is_no_time_is_none() {
        for text in [
            "",
            "T",
            "2026-12-22",
            "2026-13-01T00:00:00Z",
            "0000-01-01T00:00:00Z",
            "2026-12-22T10:11Z",
            "2026-12-22T10:11:12+1",
            "2026-12-22T10:11:12+\u{e4}",
            "1970-01-01T00:00:00+01:00",
            "99999999999-1-1T0:0:0Z",
        ] {
            assert_eq!(parse_time(text), None, "{text}");
        }
    }

    #[test]
    fn durations_are_read() {
        assert_eq!(parse_duration("PT60S"), Some(Duration::from_secs(60)));
        assert_eq!(
            parse_duration("PT1M0.5S"),
            Some(Duration::from_millis(60_500))
        );
        assert_eq!(parse_duration("P1DT1H"), Some(Duration::from_secs(90_000)));
        for text in ["", "60", "PT60", "P1Y", "PTS", "PT-1S", "PT\u{e4}"] {
            assert_eq!(parse_duration(text), None, "{text}");
        }
        assert_eq!(parse_duration(&format!("PT{}S", "9".repeat(400))), None);
    }
}
