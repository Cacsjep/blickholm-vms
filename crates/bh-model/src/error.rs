//! The rules that can be broken, and the answer every interface gives when it refuses.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::id::Kind;
use crate::number::NumberKind;
use crate::registration::RegistrationState;
use crate::service::RecordingRole;
use crate::text::TextKind;

/// One variant for each rule. Its text is shown to the person who sent the value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelError {
    BadId {
        kind: Kind,
        given: String,
    },
    BadFingerprint {
        given: String,
    },
    BadHostName {
        given: String,
    },
    BadAddress {
        given: String,
    },
    BadAddressHost {
        given: String,
    },
    BadPort {
        given: String,
    },
    RoleOnManagement {
        role: RecordingRole,
    },
    MissingRole,
    AlreadyInState {
        state: RegistrationState,
    },
    BadDisplayName {
        given: String,
    },
    BadUserName {
        given: String,
    },
    BadText {
        kind: TextKind,
        given: String,
    },
    BadNumber {
        kind: NumberKind,
        given: i64,
    },
    /// A device, its sensors and its streams do not belong together, or are too many.
    BadDeviceParts,
    /// Sound and metadata have no wishes, and video none for a codec of theirs.
    WishNotVideo,
    /// Without the password: an error is shown and logged.
    WeakPassword,
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadId { kind, given } => write!(
                f,
                "{given:?} is not the id of a {}: it must be 36 characters, hex digits in groups \
                 of 8, 4, 4, 4 and 12 joined by hyphens.",
                kind.as_str()
            ),
            Self::BadFingerprint { given } => write!(
                f,
                "{given:?} is not a certificate fingerprint: it must be 64 hex digits, with or \
                 without a colon between each pair."
            ),
            Self::BadHostName { given } => write!(
                f,
                "{given:?} is not a host name: it must be 1 to 253 letters, digits, hyphens or \
                 dots, and must not start or end with a hyphen or a dot."
            ),
            Self::BadAddress { given } => write!(
                f,
                "{given:?} is not an address: it must be a host and a port joined by a colon, \
                 such as vms.example:8443."
            ),
            Self::BadAddressHost { given } => write!(
                f,
                "The host in the address {given:?} is not valid: it must be a host name, an \
                 IPv4 address or an IPv6 address in square brackets."
            ),
            Self::BadPort { given } => write!(
                f,
                "The port in the address {given:?} is not valid: it must be a number from 1 \
                 to 65535."
            ),
            Self::RoleOnManagement { role } => write!(
                f,
                "A management server cannot have the role {}: only a recording server has a role.",
                role_text(*role)
            ),
            Self::MissingRole => {
                f.write_str("A recording server needs a role: it must be active or failover.")
            }
            Self::AlreadyInState { state } => write!(
                f,
                "This registration is already {}: only a different decision changes it.",
                state_text(*state)
            ),
            Self::BadDisplayName { given } => write!(
                f,
                "{given:?} is not a name: it must be 1 to 64 characters without control \
                 characters."
            ),
            Self::BadUserName { given } => write!(
                f,
                "{given:?} is not a user name: it must be 1 to 64 characters without control \
                 characters, and must not start or end with a space."
            ),
            Self::BadText { kind, given } => write!(f, "{given:?} is not {}.", kind.rule()),
            Self::BadNumber { kind, given } => {
                let (least, most) = kind.limits();
                write!(
                    f,
                    "{given} is not a valid {}: it must be from {least} to {most}.",
                    kind.what()
                )
            }
            Self::BadDeviceParts => f.write_str(
                "The cameras and streams do not fit the device: each must belong to it, a chosen \
                 stream must be a video stream of the same camera, and there may be at most \
                 256 cameras and 1024 streams. Load the device again and repeat the change.",
            ),
            Self::WishNotVideo => f.write_str(
                "The stream was not changed: codec, size, pictures a second, bit rate and key \
                 frames can be set for video only, and the codec must be one of video. For sound \
                 and metadata set the transport and whether the stream always runs.",
            ),
            Self::WeakPassword => {
                f.write_str("The password is not accepted: it must have 10 to 256 characters.")
            }
        }
    }
}

impl std::error::Error for ModelError {}

impl ModelError {
    /// The code of this rule, see [`ApiError::code`].
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadId { kind, .. } => match kind {
                Kind::Site => "site_id.invalid",
                Kind::Server => "server_id.invalid",
                Kind::User => "user_id.invalid",
                Kind::Group => "group_id.invalid",
                Kind::Role => "role_id.invalid",
                Kind::Grant => "grant_id.invalid",
                Kind::Storage => "storage_id.invalid",
                Kind::Device => "device_id.invalid",
                Kind::Sensor => "sensor_id.invalid",
                Kind::Stream => "stream_id.invalid",
                Kind::Rule => "rule_id.invalid",
                Kind::Key => "key_id.invalid",
                Kind::Plan => "plan_id.invalid",
            },
            Self::BadFingerprint { .. } => "fingerprint.invalid",
            Self::BadHostName { .. } => "host_name.invalid",
            Self::BadAddress { .. } => "address.invalid",
            Self::BadAddressHost { .. } => "address.invalid_host",
            Self::BadPort { .. } => "address.invalid_port",
            Self::RoleOnManagement { .. } => "role.not_on_management",
            Self::MissingRole => "role.missing",
            Self::AlreadyInState { .. } => "registration.already_in_state",
            Self::BadDisplayName { .. } => "name.invalid",
            Self::BadUserName { .. } => "user.name_invalid",
            Self::BadText { kind, .. } => kind.code(),
            Self::BadNumber { kind, .. } => kind.code(),
            Self::BadDeviceParts => "device.parts_invalid",
            Self::WishNotVideo => "stream.wish_not_video",
            Self::WeakPassword => "user.password_weak",
        }
    }

    /// Code, values and sentence together, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        let answer = ApiError::new(self.code(), self.to_string());
        match self {
            Self::BadId { given, .. }
            | Self::BadFingerprint { given }
            | Self::BadHostName { given }
            | Self::BadAddress { given }
            | Self::BadAddressHost { given }
            | Self::BadPort { given }
            | Self::BadDisplayName { given }
            | Self::BadUserName { given }
            | Self::BadText { given, .. } => answer.with("given", given),
            Self::BadNumber { kind, given } => {
                let (least, most) = kind.limits();
                answer
                    .with("given", given.to_string())
                    .with("least", least.to_string())
                    .with("most", most.to_string())
            }
            Self::RoleOnManagement { role } => answer.with("role", role_text(*role)),
            Self::MissingRole | Self::WeakPassword | Self::BadDeviceParts | Self::WishNotVideo => {
                answer
            }
            Self::AlreadyInState { state } => answer.with("state", state_text(*state)),
        }
    }
}

fn role_text(role: RecordingRole) -> &'static str {
    match role {
        RecordingRole::Active => "active",
        RecordingRole::Failover => "failover",
    }
}

fn state_text(state: RegistrationState) -> &'static str {
    match state {
        RegistrationState::Pending => "pending",
        RegistrationState::Accepted => "accepted",
        RegistrationState::Rejected => "rejected",
    }
}

const MAX_VALUES: usize = 16;
const MAX_VALUE_CHARS: usize = 256;

/// The JSON of every refusal: `{ "code": "...", "values": { ... }, "error": "<sentence>" }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    /// What a page looks its text up by. It never changes once it is in use; empty when the
    /// other side gave none.
    #[serde(default)]
    pub code: String,
    /// What the text of the code needs filled in, such as an address.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
    /// The English sentence, shown when the page has no text for the code.
    pub error: String,
}

impl ApiError {
    /// An error without values. The code has the form [`is_code`] checks.
    pub fn new(code: &str, sentence: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            values: BTreeMap::new(),
            error: sentence.into(),
        }
    }

    /// Adds a value. It can come from outside, so it is cut to 256 characters, and a value
    /// beyond the 16th is left out.
    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        if self.values.len() < MAX_VALUES || self.values.contains_key(name) {
            let value = value.into().chars().take(MAX_VALUE_CHARS).collect();
            self.values.insert(name.to_owned(), value);
        }
        self
    }
}

/// Whether this has the form of a code: two or more words of lower-case ASCII letters, digits
/// and underscores, joined by dots, together at most 100 characters.
pub fn is_code(text: &str) -> bool {
    let is_word = |word: &str| {
        word.starts_with(|first: char| first.is_ascii_lowercase())
            && word
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    text.len() <= 100 && text.contains('.') && text.split('.').all(is_word)
}

/// The start of a refused value. It is repeated in answers and log lines, and whoever sent it
/// chooses its length.
pub(crate) fn shown(text: &str) -> String {
    text.chars().take(100).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn every_error() -> Vec<ModelError> {
        let given = || "x y".to_owned();
        let ids = Kind::ALL.map(|kind| ModelError::BadId {
            kind,
            given: given(),
        });
        let mut all = vec![
            ModelError::BadFingerprint { given: given() },
            ModelError::BadHostName { given: given() },
            ModelError::BadAddress { given: given() },
            ModelError::BadAddressHost { given: given() },
            ModelError::BadPort { given: given() },
            ModelError::RoleOnManagement {
                role: RecordingRole::Failover,
            },
            ModelError::MissingRole,
            ModelError::AlreadyInState {
                state: RegistrationState::Accepted,
            },
            ModelError::BadDisplayName { given: given() },
            ModelError::BadUserName { given: given() },
            ModelError::BadDeviceParts,
            ModelError::WishNotVideo,
            ModelError::WeakPassword,
        ];
        all.extend(ids);
        all.extend(TextKind::ALL.iter().map(|&kind| ModelError::BadText {
            kind,
            given: given(),
        }));
        let numbers = NumberKind::ALL.iter();
        all.extend(numbers.map(|&kind| ModelError::BadNumber { kind, given: -1 }));
        all
    }

    #[test]
    fn every_error_is_a_plain_sentence() {
        for broken in every_error() {
            let text = broken.to_string();
            assert!(text.ends_with('.'), "{text}");
            assert!(text.contains(':'), "no word on what is allowed: {text}");
            assert!(!text.contains('\u{2014}'), "{text}");
            assert!(!text.contains("  "), "{text}");
            assert!(!text.contains('\n'), "{text}");
        }
    }

    #[test]
    fn a_sentence_names_what_was_refused() {
        let broken = ModelError::BadHostName {
            given: "a_b".to_owned(),
        };
        assert!(broken.to_string().starts_with("\"a_b\" is not a host name"));
        let broken = ModelError::AlreadyInState {
            state: RegistrationState::Rejected,
        };
        assert!(broken.to_string().contains("already rejected"));
    }

    #[test]
    fn a_long_value_is_cut() {
        assert_eq!(shown(&"é".repeat(5000)).chars().count(), 100);
        assert_eq!(shown("short"), "short");
    }

    #[test]
    fn errors_go_through_json() {
        for broken in every_error() {
            let json = serde_json::to_string(&broken).unwrap();
            assert_eq!(serde_json::from_str::<ModelError>(&json).unwrap(), broken);
        }
        let json = serde_json::to_string(&ModelError::MissingRole).unwrap();
        assert_eq!(json, "\"missing_role\"");
    }

    #[test]
    fn every_error_has_a_code_of_its_own() {
        let codes: BTreeSet<&str> = every_error().iter().map(ModelError::code).collect();
        assert_eq!(codes.len(), every_error().len());
        for code in codes {
            assert!(is_code(code), "{code}");
        }
    }

    #[test]
    fn a_code_is_words_joined_by_dots() {
        for good in ["http.not_found", "a.b.c2"] {
            assert!(is_code(good), "{good}");
        }
        for bad in ["", "http", "a.", ".a", "a..b", "A.b", "a b.c", "a.2"] {
            assert!(!is_code(bad), "{bad}");
        }
        assert!(!is_code(&format!("a.{}", "b".repeat(99))));
    }

    #[test]
    fn api_error_is_code_values_and_sentence() {
        let answer = ApiError::new("a.b", "No.").with("port", "0");
        let json = serde_json::to_string(&answer).unwrap();
        assert_eq!(
            json,
            r#"{"code":"a.b","values":{"port":"0"},"error":"No."}"#
        );
        assert_eq!(serde_json::from_str::<ApiError>(&json).unwrap(), answer);

        let json = serde_json::to_string(&ApiError::new("a.b", "No.")).unwrap();
        assert_eq!(json, r#"{"code":"a.b","error":"No."}"#);
        let old = serde_json::from_str::<ApiError>(r#"{"error":"No."}"#).unwrap();
        assert_eq!(old, ApiError::new("", "No."));
        assert!(serde_json::from_str::<ApiError>("{}").is_err());
    }

    #[test]
    fn api_error_holds_the_values_of_the_rule() {
        let answer = ModelError::BadPort {
            given: "vms.example:0".to_owned(),
        }
        .api_error();
        assert_eq!(answer.code, "address.invalid_port");
        assert_eq!(answer.values["given"], "vms.example:0");
        let answer = ModelError::AlreadyInState {
            state: RegistrationState::Accepted,
        }
        .api_error();
        assert_eq!(answer.values["state"], "accepted");
    }

    #[test]
    fn values_have_an_upper_end() {
        let mut answer = ApiError::new("a.b", "No.");
        for number in 0..20 {
            answer = answer.with(&format!("v{number:02}"), "é".repeat(1000));
        }
        assert_eq!(answer.values.len(), 16);
        assert_eq!(answer.values["v00"].chars().count(), 256);
        assert_eq!(answer.with("v00", "new").values["v00"], "new");
    }
}
