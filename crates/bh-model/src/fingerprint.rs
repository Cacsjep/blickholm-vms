//! What a service remembers of another service's certificate.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, shown};

/// The SHA-256 of a certificate as 64 lower case hex characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Fingerprint(String);

impl Fingerprint {
    /// Takes the plain form and the form with `:` between the bytes, because people copy the
    /// latter from what a screen shows them.
    pub fn parse(text: &str) -> Result<Self, ModelError> {
        let bad = || ModelError::BadFingerprint { given: shown(text) };
        let hex: String = if text.contains(':') {
            if !text.split(':').all(|byte| byte.len() == 2) {
                return Err(bad());
            }
            text.split(':').collect()
        } else {
            text.to_owned()
        };
        if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(bad());
        }
        Ok(Self(hex.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Grouped by bytes, so two fingerprints can be compared by eye.
impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, c) in self.0.chars().enumerate() {
            if at > 0 && at.is_multiple_of(2) {
                f.write_str(":")?;
            }
            write!(f, "{c}")?;
        }
        Ok(())
    }
}

impl TryFrom<String> for Fingerprint {
    type Error = ModelError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<Fingerprint> for String {
    fn from(fingerprint: Fingerprint) -> Self {
        fingerprint.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> String {
        "0123456789abcdef".repeat(4)
    }

    fn grouped() -> String {
        ["01:23:45:67:89:ab:cd:ef"; 4].join(":")
    }

    #[test]
    fn accepts_plain_and_grouped_in_either_case() {
        let expected = Fingerprint::parse(&plain()).unwrap();
        assert_eq!(expected.as_str(), plain());
        for text in [
            plain().to_ascii_uppercase(),
            grouped(),
            grouped().to_ascii_uppercase(),
        ] {
            assert_eq!(Fingerprint::parse(&text).unwrap(), expected, "{text}");
        }
        assert_eq!(grouped().len(), 95);
    }

    #[test]
    fn refuses_other_lengths_digits_and_groupings() {
        let bad = [
            String::new(),
            "ab".repeat(31),
            "ab".repeat(33),
            "ag".repeat(32),
            "é".repeat(32),
            format!("{}:", grouped()),
            format!(":{}", grouped()),
            // Colons in other places than between the bytes.
            format!("0:123{}", grouped().chars().skip(5).collect::<String>()),
            grouped().replacen(':', "", 1),
            grouped().replacen(':', "::", 1),
            grouped().replace(':', "-"),
        ];
        for text in bad {
            assert!(Fingerprint::parse(&text).is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn prints_in_groups() {
        let fingerprint = Fingerprint::parse(&plain()).unwrap();
        assert_eq!(fingerprint.to_string(), grouped());
    }

    #[test]
    fn differs_by_value() {
        let one = Fingerprint::parse(&"ab".repeat(32)).unwrap();
        let other = Fingerprint::parse(&"ac".repeat(32)).unwrap();
        assert_ne!(one, other);
    }

    #[test]
    fn goes_through_json_as_the_plain_string() {
        let fingerprint = Fingerprint::parse(&grouped()).unwrap();
        let json = serde_json::to_string(&fingerprint).unwrap();
        assert_eq!(json, format!("\"{}\"", plain()));
        let back = serde_json::from_str::<Fingerprint>(&json).unwrap();
        assert_eq!(back, fingerprint);
        assert!(serde_json::from_str::<Fingerprint>("\"abcd\"").is_err());
    }
}
