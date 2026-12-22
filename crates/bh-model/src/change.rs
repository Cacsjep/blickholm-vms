//! How a recording server learns its part of the configuration, and says what became of it.

use serde::{Deserialize, Serialize};

use crate::device::{Device, Sensor};
use crate::error::ApiError;
use crate::id::Kind;
use crate::rule::Rule;
use crate::storage::Storage;
use crate::stream::Stream;
use crate::text::Word;

/// Raised by one with every write of the configuration. 0 is before the first.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Revision(pub u64);

/// What changed for one recording server since the revision it asked with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigChange {
    /// To ask with the next time.
    pub revision: Revision,
    /// `put` is everything there is: whatever is not in it is gone.
    pub full: bool,
    pub put: Vec<Put>,
    pub gone: Vec<Gone>,
}

/// A thing that is new or changed, whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Put {
    Storage(Storage),
    /// In a box, because it is much larger than the others.
    Device(Box<Device>),
    Sensor(Sensor),
    Stream(Stream),
    Rule(Rule),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gone {
    pub kind: Kind,
    pub id: String,
}

/// What became of one thing at the recording server. Each is applied alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    pub kind: Kind,
    pub id: String,
    /// The revision it was asked for with.
    pub revision: Revision,
    #[serde(flatten)]
    pub state: AppliedState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AppliedState {
    Applying {
        step: Word,
    },
    Applied,
    Failed {
        /// Where it stopped, when it had steps.
        step: Option<Word>,
        error: ApiError,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::RuleId;

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    #[test]
    fn a_change_goes_through_json() {
        let change = ConfigChange {
            revision: Revision(815),
            full: false,
            put: vec![Put::Rule(Rule::shipped(RuleId::parse(ID).unwrap()))],
            gone: vec![Gone {
                kind: Kind::Sensor,
                id: ID.to_owned(),
            }],
        };
        let json = serde_json::to_string(&change).unwrap();
        let start = r#"{"revision":815,"full":false,"put":[{"kind":"rule","value":{"id":"#;
        assert!(json.starts_with(start), "{json}");
        assert_eq!(serde_json::from_str::<ConfigChange>(&json).unwrap(), change);
    }

    #[test]
    fn what_was_applied_goes_through_json() {
        let step = || Word::parse("sign_in").unwrap();
        for (state, text) in [
            (AppliedState::Applied, r#""state":"applied""#),
            (
                AppliedState::Applying { step: step() },
                r#""state":"applying","step":"sign_in""#,
            ),
            (
                AppliedState::Failed {
                    step: Some(step()),
                    error: ApiError::new("a.b", "No."),
                },
                r#""state":"failed","step":"sign_in","error":{"code":"a.b","error":"No."}"#,
            ),
        ] {
            let applied = Applied {
                kind: Kind::Device,
                id: ID.to_owned(),
                revision: Revision(7),
                state,
            };
            let json = serde_json::to_string(&applied).unwrap();
            assert!(json.contains(text), "{json}");
            assert_eq!(serde_json::from_str::<Applied>(&json).unwrap(), applied);
        }
    }
}
