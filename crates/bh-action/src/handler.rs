//! What a handler gets and gives, and how handlers of different types are held in one list.

use std::sync::Arc;

use bh_model::error::{ApiError, ModelError};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::{Caller, Later};

/// One piece of work for a handler: one target, which the caller may do this to, and inputs that
/// fit the constant. Many targets are as many orders.
pub struct Order<I> {
    pub caller: Arc<Caller>,
    /// In lower case. Nothing when the action takes no target.
    pub target: Option<String>,
    pub inputs: Arc<I>,
    /// Change nothing, and answer what would change or why it is not possible.
    pub trial: bool,
}

impl<I> Order<I> {
    /// The target as an id of its kind, such as a `ServerId`.
    pub fn id<T: TryFrom<String, Error = ModelError>>(&self) -> Result<T, ApiError> {
        let Some(id) = self.target.clone() else {
            return Err(ApiError::new(
                "action.no_target",
                "The service looked for a target of an action that takes none. This is a mistake \
                 in the program: report it to Blickholm.",
            ));
        };
        T::try_from(id).map_err(|broken| broken.api_error())
    }
}

/// The inputs of an action that has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct NoInputs {}

/// How a handler ends when it succeeded. A secret belongs into none of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Done {
    pub(crate) gives: Json,
    pub(crate) before: Json,
    pub(crate) after: Json,
}

impl Done {
    /// For an action that gives nothing.
    pub fn nothing() -> Self {
        Self::default()
    }

    /// The thing, the list or the value that the constant says in `gives`.
    pub fn giving(answer: &impl Serialize) -> Result<Self, ApiError> {
        match serde_json::to_value(answer) {
            Ok(gives) => Ok(Self {
                gives,
                ..Self::default()
            }),
            Err(reason) => Err(ApiError::new(
                "action.answer_not_written",
                format!(
                    "The action ran, but its answer could not be written, because {reason}. Load \
                     the page again to see how things are now."
                ),
            )
            .with("reason", reason.to_string())),
        }
    }

    /// What was changed, for the audit log and for the answer to a trial. `null` stands for
    /// what was not there before, or is not there any more.
    pub fn changed(mut self, before: Json, after: Json) -> Self {
        self.before = before;
        self.after = after;
        self
    }
}

/// What differs from one target to the next.
pub(crate) struct Step {
    pub caller: Arc<Caller>,
    pub target: Option<String>,
    pub trial: bool,
}

/// A handler that has read its inputs. It is called once for each target.
pub(crate) type Ready = Box<dyn Fn(Step) -> Later<'static, Result<Done, ApiError>> + Send + Sync>;

/// Reads the inputs into the type of the handler, once for all targets.
pub(crate) type Prepare = Box<dyn Fn(&Json) -> Result<Ready, serde_json::Error> + Send + Sync>;

pub(crate) fn erase<I, H, Fut>(handler: H) -> Prepare
where
    I: DeserializeOwned + Send + Sync + 'static,
    H: Fn(Order<I>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Done, ApiError>> + Send + 'static,
{
    let handler = Arc::new(handler);
    Box::new(move |with: &Json| -> Result<Ready, serde_json::Error> {
        let inputs = Arc::new(I::deserialize(with)?);
        let handler = Arc::clone(&handler);
        Ok(Box::new(
            move |step: Step| -> Later<'static, Result<Done, ApiError>> {
                Box::pin(handler(Order {
                    caller: step.caller,
                    target: step.target,
                    inputs: Arc::clone(&inputs),
                    trial: step.trial,
                }))
            },
        ))
    })
}
