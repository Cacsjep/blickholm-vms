//! What a caller gets back: one result for each target, or one refusal of the whole call.

use bh_model::action::{Gives, InputError};
use bh_model::error::ApiError;
use bh_model::id::PlanId;
use serde::Serialize;
use serde_json::Value as Json;

use crate::handler::Done;

/// `{"results":[{"target":"...","state":"done","thing":{...}}]}`
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Answer {
    pub results: Vec<Outcome>,
    /// Set when nothing was changed yet: the results say what would change, and those that
    /// succeeded wait as this plan until a person confirms it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanId>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outcome {
    /// Nothing when the action takes no target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(flatten)]
    pub state: State,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    Done(Given),
    Failed { error: ApiError },
}

/// What is there depends on what the action gives. `before` and `after` answer a trial only.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Given {
    #[serde(skip_serializing_if = "Json::is_null")]
    pub thing: Json,
    #[serde(skip_serializing_if = "Json::is_null")]
    pub things: Json,
    #[serde(skip_serializing_if = "Json::is_null")]
    pub value: Json,
    #[serde(skip_serializing_if = "Json::is_null")]
    pub before: Json,
    #[serde(skip_serializing_if = "Json::is_null")]
    pub after: Json,
}

impl Given {
    pub(crate) fn new(gives: Gives, done: Done, trial: bool) -> Self {
        let mut given = Self::default();
        match gives {
            Gives::Nothing => {}
            Gives::Thing(_) => given.thing = done.gives,
            Gives::List(_) => given.things = done.gives,
            Gives::Value => given.value = done.gives,
        }
        if trial {
            given.before = done.before;
            given.after = done.after;
        }
        given
    }
}

/// Why nothing ran at all. The variant tells the service how to answer (its HTTP status), the
/// error tells the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// There is no such action.
    NotFound(ApiError),
    /// The request does not fit the action.
    Invalid(ApiError),
    /// A program asked for something that only a person may do.
    NeedsConsent(ApiError),
    /// The service could not find out what it needs, such as the rights of the caller.
    Service(ApiError),
}

impl Refusal {
    pub fn into_error(self) -> ApiError {
        match self {
            Self::NotFound(error)
            | Self::Invalid(error)
            | Self::NeedsConsent(error)
            | Self::Service(error) => error,
        }
    }
}

impl From<InputError> for Refusal {
    fn from(broken: InputError) -> Self {
        Self::Invalid(broken.api_error())
    }
}
