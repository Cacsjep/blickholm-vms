//! The two times of a frame: when it arrived by the recording server's clock, and where it lies
//! in its stream. The clock of a camera is in neither.

use std::fmt;
use std::num::NonZeroU32;

use crate::error::MediaError;

const MICROS_A_SECOND: i64 = 1_000_000;

/// Microseconds since 1970 in UTC, up to the end of the year 9999.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcMicros(i64);

impl UtcMicros {
    const END: i64 = 253_402_300_800 * MICROS_A_SECOND;

    pub fn new(micros: i64) -> Result<Self, MediaError> {
        if (0..Self::END).contains(&micros) {
            Ok(Self(micros))
        } else {
            Err(MediaError::BadTime)
        }
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

/// ISO 8601 to the second, such as `2027-03-01T13:03:27Z`.
impl fmt::Display for UtcMicros {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = self.0 / MICROS_A_SECOND;
        let (days, second) = (seconds / 86_400, seconds % 86_400);
        // Days are counted from 1 March of the year 0, so a leap day is the last of its year.
        // An era is 400 years, after which the calendar repeats.
        let days = days + 719_468;
        let (era, day) = (days / 146_097, days % 146_097);
        let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
        let day = day - (365 * year + year / 4 - year / 100);
        let month = (5 * day + 2) / 153;
        let day = day - (153 * month + 2) / 5 + 1;
        let (month, next) = if month < 10 {
            (month + 3, 0)
        } else {
            (month - 9, 1)
        };
        let year = era * 400 + year + next;
        write!(
            f,
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            second / 3_600,
            second / 60 % 60,
            second % 60
        )
    }
}

/// The stream's own time, as its packets carry it: ticks of a clock that starts anywhere. The
/// distance between two frames is true, the value itself says nothing. Whoever reads the
/// packets has already joined the 32-bit counter where it started over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaTime {
    pub ticks: u64,
    /// Ticks a second, 90,000 for video over RTP.
    pub rate: NonZeroU32,
}

impl MediaTime {
    /// The same in microseconds; the largest number when it does not fit.
    pub fn micros(self) -> u64 {
        let micros = u128::from(self.ticks) * 1_000_000 / u128::from(self.rate.get());
        u64::try_from(micros).unwrap_or(u64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_as_iso_8601() {
        for (seconds, text) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_835_442_207, "2028-02-29T13:03:27Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
            (253_402_300_799, "9999-12-31T23:59:59Z"),
        ] {
            let time = UtcMicros::new(seconds * MICROS_A_SECOND + 999_999).unwrap();
            assert_eq!(time.to_string(), text);
        }
    }

    #[test]
    fn a_time_out_of_range_is_refused() {
        for micros in [-1, i64::MIN, UtcMicros::END, i64::MAX] {
            assert_eq!(UtcMicros::new(micros), Err(MediaError::BadTime));
        }
    }

    #[test]
    fn media_time_becomes_microseconds() {
        let at = |ticks, rate| MediaTime {
            ticks,
            rate: NonZeroU32::new(rate).unwrap(),
        };
        assert_eq!(at(3_600, 90_000).micros(), 40_000);
        assert_eq!(at(u64::MAX, 1).micros(), u64::MAX);
    }
}
