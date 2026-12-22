//! The names people give to things.

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, shown};
use crate::service::HostName;

const MAX_CHARS: usize = 64;

/// 1 to 64 characters of any language, none of them a control character. Spaces around it are
/// taken off, because nobody sees that they typed them.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct DisplayName(String);

impl DisplayName {
    pub fn parse(text: &str) -> Result<Self, ModelError> {
        let name = text.trim();
        if !is_name(name) {
            return Err(ModelError::BadDisplayName { given: shown(text) });
        }
        Ok(Self(name.to_owned()))
    }

    /// What a server is called until a person names it: the start of its host name, which can be
    /// longer than a display name.
    pub fn of_host(host: &HostName) -> Self {
        Self(host.as_str().chars().take(MAX_CHARS).collect())
    }

    /// For names in this crate, which its tests see to be valid.
    pub(crate) fn fixed(name: &'static str) -> Self {
        Self(name.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for DisplayName {
    type Error = ModelError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<DisplayName> for String {
    fn from(name: DisplayName) -> Self {
        name.0
    }
}

/// The rule for the names of things and of users, for a text that is trimmed already.
pub(crate) fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text.trim() == text
        && text.chars().count() <= MAX_CHARS
        && !text.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_may_be_in_any_language_and_loses_the_spaces_around_it() {
        for good in ["a", "Lager Süd", "倉庫", &"é".repeat(64)] {
            assert_eq!(DisplayName::parse(good).unwrap().as_str(), good);
        }
        assert_eq!(DisplayName::parse("  Hall 1 ").unwrap().as_str(), "Hall 1");
    }

    #[test]
    fn a_name_outside_the_rule_is_refused() {
        for bad in ["", "   ", "a\nb", "a\0", &"é".repeat(65)] {
            let error = DisplayName::parse(bad).unwrap_err();
            assert!(
                matches!(error, ModelError::BadDisplayName { .. }),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_host_name_gives_a_valid_name() {
        let short = HostName::parse("rec-01.vms.example").unwrap();
        assert_eq!(DisplayName::of_host(&short).as_str(), short.as_str());
        let long = HostName::parse(&"a".repeat(253)).unwrap();
        let name = DisplayName::of_host(&long);
        assert_eq!(DisplayName::parse(name.as_str()).unwrap(), name);
    }

    #[test]
    fn reading_json_applies_the_rule() {
        let name = serde_json::from_str::<DisplayName>("\" Hall 1\"").unwrap();
        assert_eq!(serde_json::to_string(&name).unwrap(), "\"Hall 1\"");
        assert!(serde_json::from_str::<DisplayName>("\"\"").is_err());
    }
}
