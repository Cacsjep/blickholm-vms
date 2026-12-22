//! Ids given out by the database.

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, shown};

/// The id of a server: a UUID in its hyphenated text form, kept in lower case.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ServerId(String);

impl ServerId {
    pub fn parse(text: &str) -> Result<Self, ModelError> {
        let shaped = text.len() == 36
            && text.chars().enumerate().all(|(at, c)| match at {
                8 | 13 | 18 | 23 => c == '-',
                _ => c.is_ascii_hexdigit(),
            });
        if !shaped {
            return Err(ModelError::BadServerId { given: shown(text) });
        }
        Ok(Self(text.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ServerId {
    type Error = ModelError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<ServerId> for String {
    fn from(id: ServerId) -> Self {
        id.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOWER: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    #[test]
    fn accepts_both_cases_and_stores_lower_case() {
        let id = ServerId::parse(&LOWER.to_ascii_uppercase()).unwrap();
        assert_eq!(id.as_str(), LOWER);
        assert_eq!(id, ServerId::parse(LOWER).unwrap());
    }

    #[test]
    fn refuses_everything_that_is_not_the_hyphenated_form() {
        let bad = [
            "",
            "0f8fad5bd9cb469fa16570867728950e",
            "{0f8fad5b-d9cb-469f-a165-70867728950e}",
            "0f8fad5b-d9cb-469f-a165-70867728950",
            "0f8fad5b-d9cb-469f-a165-70867728950ee",
            "0f8fad5b-d9cb-469f-a165-70867728950g",
            "0f8fad5bd-9cb-469f-a165-70867728950e",
            "0f8fad5b-d9cb-469f-a165-7086772895é",
            " 0f8fad5b-d9cb-469f-a165-70867728950",
        ];
        for text in bad {
            assert!(ServerId::parse(text).is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn goes_through_json_as_a_plain_string() {
        let id = ServerId::parse(LOWER).unwrap();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{LOWER}\""));
        assert_eq!(serde_json::from_str::<ServerId>(&json).unwrap(), id);
    }

    #[test]
    fn reading_json_applies_the_rule() {
        assert!(serde_json::from_str::<ServerId>("\"server-1\"").is_err());
        let upper = format!("\"{}\"", LOWER.to_ascii_uppercase());
        let id = serde_json::from_str::<ServerId>(&upper).unwrap();
        assert_eq!(id.as_str(), LOWER);
    }
}
