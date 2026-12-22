//! The rules that can be broken, and the answer every interface gives when it refuses.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::registration::RegistrationState;
use crate::service::RecordingRole;

/// One variant for each rule. Its text is shown to the person who sent the value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelError {
    BadServerId { given: String },
    BadFingerprint { given: String },
    BadHostName { given: String },
    BadAddress { given: String },
    BadAddressHost { given: String },
    BadPort { given: String },
    RoleOnManagement { role: RecordingRole },
    MissingRole,
    AlreadyInState { state: RegistrationState },
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadServerId { given } => write!(
                f,
                "{given:?} is not a server id: it must be 36 characters, hex digits in groups \
                 of 8, 4, 4, 4 and 12 joined by hyphens."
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
            Self::RoleOnManagement { role } => {
                let role = match role {
                    RecordingRole::Active => "active",
                    RecordingRole::Failover => "failover",
                };
                write!(
                    f,
                    "A management server cannot have the role {role}: only a recording server \
                     has a role."
                )
            }
            Self::MissingRole => {
                f.write_str("A recording server needs a role: it must be active or failover.")
            }
            Self::AlreadyInState { state } => {
                let state = match state {
                    RegistrationState::Pending => "pending",
                    RegistrationState::Accepted => "accepted",
                    RegistrationState::Rejected => "rejected",
                };
                write!(
                    f,
                    "This registration is already {state}: only a different decision changes it."
                )
            }
        }
    }
}

impl std::error::Error for ModelError {}

/// The JSON of every refusal: `{ "error": "<sentence>" }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}

impl From<ModelError> for ApiError {
    fn from(broken: ModelError) -> Self {
        Self {
            error: broken.to_string(),
        }
    }
}

/// The start of a refused value. It is repeated in answers and log lines, and whoever sent it
/// chooses its length.
pub(crate) fn shown(text: &str) -> String {
    text.chars().take(100).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_error() -> Vec<ModelError> {
        let given = || "x y".to_owned();
        vec![
            ModelError::BadServerId { given: given() },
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
        ]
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
    fn api_error_has_one_field_with_the_sentence() {
        let answer = ApiError::from(ModelError::MissingRole);
        let json = serde_json::to_string(&answer).unwrap();
        assert_eq!(
            json,
            r#"{"error":"A recording server needs a role: it must be active or failover."}"#
        );
        assert_eq!(serde_json::from_str::<ApiError>(&json).unwrap(), answer);
        assert!(serde_json::from_str::<ApiError>("{}").is_err());
    }
}
