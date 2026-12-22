//! Numbers with limits.

use serde::{Deserialize, Serialize};

use crate::error::ModelError;

macro_rules! numbers {
    ($($(#[$doc:meta])* $name:ident($inner:ty), $code:literal, $what:literal, $least:literal
        to $most:literal;)+) => {
        /// Which of the numbers here a refused value should have been.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum NumberKind {
            $($name),+
        }

        impl NumberKind {
            #[cfg(test)]
            pub(crate) const ALL: &[Self] = &[$(Self::$name),+];

            pub(crate) fn code(self) -> &'static str {
                match self {
                    $(Self::$name => $code),+
                }
            }

            pub(crate) fn what(self) -> &'static str {
                match self {
                    $(Self::$name => $what),+
                }
            }

            /// The least and the most.
            pub fn limits(self) -> (i64, i64) {
                match self {
                    $(Self::$name => ($least, $most)),+
                }
            }
        }

        $(
            $(#[$doc])*
            #[derive(
                Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
            )]
            #[serde(try_from = "i64", into = "i64")]
            pub struct $name($inner);

            impl $name {
                pub fn new(number: i64) -> Result<Self, ModelError> {
                    let bad = ModelError::BadNumber {
                        kind: NumberKind::$name,
                        given: number,
                    };
                    if !($least..=$most).contains(&number) {
                        return Err(bad);
                    }
                    <$inner>::try_from(number).map(Self).map_err(|_| bad)
                }

                pub fn get(self) -> $inner {
                    self.0
                }
            }

            impl TryFrom<i64> for $name {
                type Error = ModelError;

                fn try_from(number: i64) -> Result<Self, Self::Error> {
                    Self::new(number)
                }
            }

            impl From<$name> for i64 {
                fn from(number: $name) -> Self {
                    Self::from(number.0)
                }
            }
        )+
    };
}

numbers! {
    /// How long a recording is kept.
    Days(u16), "days.invalid", "number of days", 1 to 3650;
    /// Seconds recorded from before the reason. They wait in memory, so there are few.
    SecondsBefore(u8), "seconds_before.invalid", "number of seconds before", 0 to 30;
    /// Seconds recorded after the reason ended.
    SecondsAfter(u16), "seconds_after.invalid", "number of seconds after", 0 to 3600;
    Gigabytes(u32), "gigabytes.invalid", "number of gigabytes", 1 to 1_000_000;
    /// One side of a picture.
    Pixels(u16), "pixels.invalid", "number of pixels", 1 to 16_384;
}

impl SecondsBefore {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const TEN: Self = Self(10);
}

impl SecondsAfter {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const TEN: Self = Self(10);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_keeps_its_limits() {
        assert_eq!(Days::new(3650).unwrap().get(), 3650);
        assert_eq!(SecondsBefore::new(0).unwrap().get(), 0);
        for bad in [0, 3651, i64::MIN, i64::MAX] {
            assert!(Days::new(bad).is_err(), "{bad}");
        }
        assert!(SecondsBefore::new(31).is_err());
        assert_eq!(Gigabytes::new(1_000_000).unwrap().get(), 1_000_000);
        assert_eq!(Pixels::new(16_384).unwrap().get(), 16_384);
        assert_eq!(SecondsAfter::new(3600).unwrap().get(), 3600);
    }

    #[test]
    fn a_number_goes_through_json() {
        let days = serde_json::from_str::<Days>("30").unwrap();
        assert_eq!(serde_json::to_string(&days).unwrap(), "30");
        for bad in ["0", "-1", "1.5", "\"30\"", "99999999999999999999"] {
            assert!(serde_json::from_str::<Days>(bad).is_err(), "{bad}");
        }
    }
}
