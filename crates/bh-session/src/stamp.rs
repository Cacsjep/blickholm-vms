//! Times as the media connection writes them: ISO 8601 to the millisecond in UTC. A beginning is
//! rounded up and an end down, so that whoever asks for one of them again is inside.

use bh_media::UtcMicros;
use bh_model::error::ApiError;

const MILLI: i64 = 1_000;
const SECOND: i64 = 1_000_000;

/// The first whole millisecond that is not before.
pub(super) fn up(micros: i64) -> i64 {
    micros.saturating_add(MILLI - 1).div_euclid(MILLI)
}

/// The last whole millisecond that is not after.
pub(super) fn down(micros: i64) -> i64 {
    micros.div_euclid(MILLI)
}

/// Milliseconds since 1970 as text. `None` outside the years 1970 to 9999.
pub(super) fn iso(millis: i64) -> Option<String> {
    let time = UtcMicros::new(millis.checked_mul(MILLI)?).ok()?;
    let text = time.to_string();
    let whole = text.strip_suffix('Z')?;
    Some(format!("{whole}.{:03}Z", millis.rem_euclid(1_000)))
}

/// Reads `2027-03-01T13:03:27.400Z`, or whole milliseconds since 1970.
pub(super) fn read(text: &str) -> Result<UtcMicros, ApiError> {
    let micros = if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse::<i64>()
            .ok()
            .and_then(|ms| ms.checked_mul(MILLI))
    } else {
        of_iso(text)
    };
    micros
        .and_then(|micros| UtcMicros::new(micros).ok())
        .ok_or_else(|| {
            let given: String = text.chars().take(100).collect();
            let sentence = format!(
                "{given:?} is not a time: send one such as 2027-03-01T13:03:27.400Z, or \
                 milliseconds since 1970."
            );
            ApiError::new("media.bad_time", sentence).with("given", given)
        })
}

fn of_iso(text: &str) -> Option<i64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let mut date = date.split('-').map(number);
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let (time, part) = time.split_once('.').unwrap_or((time, "0"));
    let mut time = time.split(':').map(number);
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    let is_valid = date.next().is_none()
        && time.next().is_none()
        && (1970..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60;
    if !is_valid {
        return None;
    }
    number(part)?;
    let part: String = part.chars().chain("000000".chars()).take(6).collect();
    let seconds = days(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    Some(seconds * SECOND + number(&part)?)
}

/// Up to 18 digits, which always fit.
fn number(text: &str) -> Option<i64> {
    let is_number = (1..=18).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    is_number.then(|| text.parse().ok()).flatten()
}

/// Days since 1970. The year begins in March, so a leap day is its last.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let month = (month + 9) % 12;
    let of_year = (153 * month + 2) / 5 + day - 1;
    365 * year + year / 4 - year / 100 + year / 400 + of_year - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_comes_back() {
        for (text, millis) in [
            ("1970-01-01T00:00:00.000Z", 0),
            ("2000-02-29T00:00:00.001Z", 951_782_400_001),
            ("2028-02-29T13:03:27.400Z", 1_835_442_207_400),
            ("9999-12-31T23:59:59.999Z", 253_402_300_799_999),
        ] {
            assert_eq!(read(text).unwrap().get(), millis * 1_000, "{text}");
            assert_eq!(read(&millis.to_string()).unwrap().get(), millis * 1_000);
            assert_eq!(iso(millis).unwrap(), text);
        }
        let micros = |text| read(text).unwrap().get();
        assert_eq!(micros("1970-01-01T00:00:01Z"), SECOND);
        assert_eq!(micros("1970-01-01T00:00:01.0000019Z"), SECOND + 1);
    }

    #[test]
    fn what_is_no_time_is_refused() {
        for bad in [
            "",
            "-1",
            "1.5",
            "now",
            "2027-03-01",
            "2027-03-01T13:03Z",
            "2027-03-01T13:03:27",
            "2027-13-01T13:03:27Z",
            "2027-03-01T24:03:27Z",
            "2027-03-01T13:03:27.Z",
            "2027-03-01-01T13:03:27Z",
            "1969-12-31T23:59:59Z",
            "99999999999999999999",
        ] {
            assert_eq!(read(bad).unwrap_err().code, "media.bad_time", "{bad}");
        }
    }

    #[test]
    fn a_beginning_is_rounded_up_and_an_end_down() {
        assert_eq!((up(1_000), up(1_001)), (1, 2));
        assert_eq!((down(1_999), down(2_000)), (1, 2));
    }
}
