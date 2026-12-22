//! Why a request does not fit the action it is for.

use std::fmt;

use crate::error::ApiError;
use crate::id::Kind;

/// One variant for each rule. The value of a text is repeated only where it cannot be a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    /// `known` holds the names of the inputs there are.
    Unknown {
        input: String,
        known: String,
    },
    Missing {
        input: &'static str,
    },
    WrongType {
        input: &'static str,
        wanted: &'static str,
    },
    TooLong {
        input: &'static str,
        most: usize,
    },
    ControlCharacter {
        input: &'static str,
    },
    /// The limits are written with their unit.
    OutOfRange {
        input: &'static str,
        given: String,
        least: String,
        most: String,
    },
    OffStep {
        input: &'static str,
        given: String,
        least: String,
        step: String,
    },
    NotAChoice {
        input: &'static str,
        given: String,
        choices: String,
    },
    /// `said` is the whole sentence of the rule for addresses.
    BadAddress {
        input: &'static str,
        said: String,
    },
    BadId {
        input: &'static str,
        kind: Kind,
        given: String,
    },
    TooManyInList {
        input: &'static str,
        most: usize,
    },
    NoTargetsTaken,
    TargetsMissing {
        kind: Kind,
    },
    NotOneTarget {
        kind: Kind,
    },
    TooManyTargets {
        most: usize,
    },
    BadTarget {
        kind: Kind,
        given: String,
    },
}

impl InputError {
    /// The code of this rule, see [`ApiError::code`].
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unknown { .. } => "input.unknown",
            Self::Missing { .. } => "input.missing",
            Self::WrongType { .. } => "input.wrong_type",
            Self::TooLong { .. } => "input.too_long",
            Self::ControlCharacter { .. } => "input.control_character",
            Self::OutOfRange { .. } => "input.out_of_range",
            Self::OffStep { .. } => "input.off_step",
            Self::NotAChoice { .. } => "input.not_a_choice",
            Self::BadAddress { .. } => "input.address_invalid",
            Self::BadId { .. } => "input.id_invalid",
            Self::TooManyInList { .. } => "input.too_many",
            Self::NoTargetsTaken => "targets.not_taken",
            Self::TargetsMissing { .. } => "targets.missing",
            Self::NotOneTarget { .. } => "targets.not_one",
            Self::TooManyTargets { .. } => "targets.too_many",
            Self::BadTarget { .. } => "targets.id_invalid",
        }
    }

    /// Code, values and sentence together, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        let answer = ApiError::new(self.code(), self.to_string());
        match self {
            Self::Unknown { input, known } => answer.with("input", input).with("known", known),
            Self::Missing { input } | Self::ControlCharacter { input } => {
                answer.with("input", *input)
            }
            Self::WrongType { input, wanted } => {
                answer.with("input", *input).with("wanted", *wanted)
            }
            Self::TooLong { input, most } | Self::TooManyInList { input, most } => {
                answer.with("input", *input).with("most", most.to_string())
            }
            Self::OutOfRange {
                input,
                given,
                least,
                most,
            } => answer
                .with("input", *input)
                .with("given", given)
                .with("least", least)
                .with("most", most),
            Self::OffStep {
                input,
                given,
                least,
                step,
            } => answer
                .with("input", *input)
                .with("given", given)
                .with("least", least)
                .with("step", step),
            Self::NotAChoice {
                input,
                given,
                choices,
            } => answer
                .with("input", *input)
                .with("given", given)
                .with("choices", choices),
            Self::BadAddress { input, said } => answer.with("input", *input).with("reason", said),
            Self::BadId { input, kind, given } => answer
                .with("input", *input)
                .with("kind", kind.as_str())
                .with("given", given),
            Self::NoTargetsTaken => answer,
            Self::TargetsMissing { kind } | Self::NotOneTarget { kind } => {
                answer.with("kind", kind.as_str())
            }
            Self::TooManyTargets { most } => answer.with("most", most.to_string()),
            Self::BadTarget { kind, given } => {
                answer.with("kind", kind.as_str()).with("given", given)
            }
        }
    }
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown { input, known } if known.is_empty() => write!(
                f,
                "The input {input:?} is not known, because this action takes none: leave it out."
            ),
            Self::Unknown { input, known } => write!(
                f,
                "The input {input:?} is not known to this action: leave it out, or use one of \
                 {known}."
            ),
            Self::Missing { input } => write!(
                f,
                "The input {input:?} is missing, and the action cannot run without it: fill it in."
            ),
            Self::WrongType { input, wanted } => write!(
                f,
                "The input {input:?} has the wrong form: it must be {wanted}."
            ),
            Self::TooLong { input, most } => write!(
                f,
                "The input {input:?} is too long: shorten it to at most {most} characters."
            ),
            Self::ControlCharacter { input } => write!(
                f,
                "The input {input:?} holds a control character, which cannot be shown: type the \
                 text again instead of pasting it."
            ),
            Self::OutOfRange {
                input,
                given,
                least,
                most,
            } => write!(
                f,
                "The input {input:?} is {given}, which is outside its limits: enter a value from \
                 {least} to {most}."
            ),
            Self::OffStep {
                input,
                given,
                least,
                step,
            } => write!(
                f,
                "The input {input:?} is {given}, which lies between two steps: enter {least} or \
                 a value that is a multiple of {step} above it."
            ),
            Self::NotAChoice {
                input,
                given,
                choices,
            } => write!(
                f,
                "The input {input:?} is {given:?}, which is not one of its choices: use one of \
                 {choices}."
            ),
            Self::BadAddress { input, said } => {
                write!(f, "The input {input:?} is not valid. {said}")
            }
            Self::BadId { input, kind, given } => write!(
                f,
                "The input {input:?} is {given:?}, which is not the id of a {}: choose the {} \
                 again.",
                kind.as_str(),
                kind.as_str()
            ),
            Self::TooManyInList { input, most } => write!(
                f,
                "The list {input:?} is too long: shorten it to at most {most} entries."
            ),
            Self::NoTargetsTaken => f.write_str(
                "This action is not done to a certain thing, but targets were given: leave them \
                 out.",
            ),
            Self::TargetsMissing { kind } => write!(
                f,
                "Nothing says what this action should be done to: choose at least one {}.",
                kind.as_str()
            ),
            Self::NotOneTarget { kind } => write!(
                f,
                "This action is done to one {} at a time: name exactly one by its id.",
                kind.as_str()
            ),
            Self::TooManyTargets { most } => write!(
                f,
                "These are too many targets for one action: choose at most {most} and do the \
                 rest afterwards."
            ),
            Self::BadTarget { kind, given } => write!(
                f,
                "The target {given:?} is not the id of a {}: load the list again and choose \
                 anew.",
                kind.as_str()
            ),
        }
    }
}

impl std::error::Error for InputError {}
