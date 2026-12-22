//! Short texts with a rule of their own, and the secret, which is shown nowhere.

use std::fmt;

use serde::{Deserialize, Serialize, Serializer};

use crate::error::{ModelError, shown};

macro_rules! texts {
    ($($(#[$doc:meta])* $name:ident, $code:literal, $rule:literal, $valid:expr;)+) => {
        /// Which of the texts here a refused value should have been.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum TextKind {
            $($name),+
        }

        impl TextKind {
            #[cfg(test)]
            pub(crate) const ALL: &[Self] = &[$(Self::$name),+];

            pub(crate) fn code(self) -> &'static str {
                match self {
                    $(Self::$name => $code),+
                }
            }

            /// Goes on after "the value is not", such as `a word: it must be ...`.
            pub(crate) fn rule(self) -> &'static str {
                match self {
                    $(Self::$name => $rule),+
                }
            }
        }

        $(
            $(#[$doc])*
            #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
            #[serde(try_from = "String", into = "String")]
            pub struct $name(String);

            impl $name {
                pub fn parse(text: &str) -> Result<Self, ModelError> {
                    let valid: fn(&str) -> bool = $valid;
                    if !valid(text) {
                        return Err(ModelError::BadText {
                            kind: TextKind::$name,
                            given: shown(text),
                        });
                    }
                    Ok(Self(text.to_owned()))
                }

                pub fn as_str(&self) -> &str {
                    &self.0
                }
            }

            impl TryFrom<String> for $name {
                type Error = ModelError;

                fn try_from(text: String) -> Result<Self, Self::Error> {
                    Self::parse(&text)
                }
            }

            impl From<$name> for String {
                fn from(text: $name) -> Self {
                    text.0
                }
            }
        )+
    };
}

texts! {
    /// A name programs use, such as that of a driver (`onvif`) or of a step (`sign_in`).
    Word, "word.invalid",
        "a word for a program: it must be 1 to 40 lower-case letters, digits, underscores, \
         hyphens or dots",
        |text| (1..=40).contains(&text.len())
            && text.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.')
            });
    /// What a driver calls a part of its device. Only the driver knows what it means.
    DriverKey, "driver_key.invalid",
        "the key of a part of a device: it must be 1 to 256 characters without control characters",
        |text| is_plain(text, 256);
    /// The user name at a device.
    LoginName, "login_name.invalid",
        "a user name of a device: it must be 1 to 128 characters without control characters",
        |text| is_plain(text, 128);
    /// A folder on a recording server. Whether it exists only that server knows.
    StoragePath, "storage_path.invalid",
        "a folder: it must be 1 to 1000 characters without control characters",
        |text| is_plain(text, 1000);
}

fn is_plain(text: &str, most: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= most && !text.chars().any(char::is_control)
}

/// What a device says about itself. It is cut to 200 characters and its control characters
/// become spaces: a strange answer is no reason to lose the device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct DeviceText(String);

impl DeviceText {
    pub fn new(text: &str) -> Self {
        let clean = |c: char| if c.is_control() { ' ' } else { c };
        Self(text.chars().take(200).map(clean).collect())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for DeviceText {
    fn from(text: String) -> Self {
        Self::new(&text)
    }
}

impl From<DeviceText> for String {
    fn from(text: DeviceText) -> Self {
        text.0
    }
}

/// A password on its way in. It can be read from JSON, but written it is `***`, in JSON as in
/// `{:?}`, so it never comes out by mistake. Whoever needs it calls [`Secret::reveal`].
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str("***")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_text_has_its_rule() {
        for good in ["onvif", "sign_in", "a", &"a".repeat(40)] {
            assert_eq!(Word::parse(good).unwrap().as_str(), good);
        }
        for bad in ["", "Onvif", "a b", "é", &"a".repeat(41)] {
            assert!(Word::parse(bad).is_err(), "{bad:?}");
        }
        assert!(DriverKey::parse("Profile 1/é").is_ok());
        assert!(LoginName::parse(&"é".repeat(128)).is_ok());
        assert!(StoragePath::parse("D:\\Video").is_ok());
        for bad in ["", "  ", "a\nb"] {
            assert!(DriverKey::parse(bad).is_err(), "{bad:?}");
            assert!(LoginName::parse(bad).is_err(), "{bad:?}");
            assert!(StoragePath::parse(bad).is_err(), "{bad:?}");
        }
        assert!(serde_json::from_str::<Word>("\"A\"").is_err());
    }

    #[test]
    fn what_a_device_says_is_cut_and_cleaned() {
        let text = DeviceText::new("Cam\r\n1");
        assert_eq!(text.as_str(), "Cam  1");
        let long = format!("\"{}\"", "é".repeat(500));
        let read = serde_json::from_str::<DeviceText>(&long).unwrap();
        assert_eq!(read.as_str().chars().count(), 200);
    }

    #[test]
    fn a_secret_is_read_but_never_written() {
        let secret = serde_json::from_str::<Secret>("\"only-for-this-test\"").unwrap();
        assert_eq!(secret.reveal(), "only-for-this-test");
        assert_eq!(format!("{secret:?}"), "***");
        assert_eq!(serde_json::to_string(&secret).unwrap(), "\"***\"");
    }
}
