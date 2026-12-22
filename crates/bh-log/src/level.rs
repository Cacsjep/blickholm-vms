//! How grave a line is.

use std::str::FromStr;

use crate::LogError;

/// The graver level is the smaller one: `Error < Warn < Info < Debug`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
        }
    }
}

impl FromStr for Level {
    type Err = LogError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.to_ascii_lowercase().as_str() {
            "error" => Ok(Level::Error),
            "warn" => Ok(Level::Warn),
            "info" => Ok(Level::Info),
            "debug" => Ok(Level::Debug),
            _ => Err(LogError::UnknownLevel(text.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graver_levels_are_smaller() {
        assert!(Level::Error < Level::Warn);
        assert!(Level::Warn < Level::Info);
        assert!(Level::Info < Level::Debug);
    }

    #[test]
    fn reads_the_four_names_in_any_case() {
        assert_eq!("error".parse::<Level>().ok(), Some(Level::Error));
        assert_eq!("WARN".parse::<Level>().ok(), Some(Level::Warn));
        assert_eq!("Info".parse::<Level>().ok(), Some(Level::Info));
        assert_eq!("dEbUg".parse::<Level>().ok(), Some(Level::Debug));
    }

    #[test]
    fn refuses_other_words() {
        for word in ["", "warning", "trace", " info"] {
            assert!(word.parse::<Level>().is_err(), "{word:?}");
        }
    }
}
