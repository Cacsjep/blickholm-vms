//! What running an action needs of the service: who holds what, where things lie, and the audit
//! log. `bh-management` fulfils it with its database, a test with plain values.

use std::collections::BTreeMap;

use bh_model::access::Held;
use bh_model::action::{Action, Effect, Inputs, Selection};
use bh_model::error::ApiError;
use bh_model::id::{Kind, PlanId, SiteId};
use serde_json::Value as Json;

use crate::{Caller, Later, Outcome};

/// The facts only. Whether they allow an action is decided by [`bh_model::access::may`].
pub trait Host: Send + Sync {
    /// Everything the caller holds, wherever it holds.
    fn held<'a>(&'a self, caller: &'a Caller) -> Later<'a, Result<Vec<Held>, ApiError>>;

    /// For each of these things the site it lies in and the sites above, by its id in lower
    /// case; an empty line for what belongs to no site. An id that does not exist is left out.
    fn lines<'a>(
        &'a self,
        kind: Kind,
        ids: &'a [String],
    ) -> Later<'a, Result<BTreeMap<String, Vec<SiteId>>, ApiError>>;

    /// The ids of the things a selection means. What the caller may not see is taken out
    /// afterwards. Nothing as long as the service cannot select things of this kind; it should
    /// read no more than one above [`bh_model::action::MAX_TARGETS`].
    fn select<'a>(
        &'a self,
        _kind: Kind,
        _selection: &'a Selection,
    ) -> Later<'a, Result<Option<Vec<String>>, ApiError>> {
        Box::pin(async { Ok(None) })
    }

    /// Writes one entry of the audit log. The action has ended by then, so a failure to write
    /// is the service's to log and cannot change the answer.
    fn record<'a>(&'a self, entry: Entry<'a>) -> Later<'a, ()>;

    /// Keeps what a program wants to change as a plan, until a person confirms it. A service
    /// that has no plans refuses.
    fn keep<'a>(&'a self, wish: Wish<'a>) -> Later<'a, Result<PlanId, ApiError>> {
        let name = wish.action.name;
        Box::pin(async move {
            let sentence = format!(
                "Nothing was done, because {name:?} changes something and a program may only \
                 read: do it in the page yourself."
            );
            Err(ApiError::new("action.needs_consent", sentence).with("action", name))
        })
    }
}

/// What a program asked for, after it was tried.
pub struct Wish<'a> {
    pub caller: &'a Caller,
    pub action: &'a Action,
    /// The kind of the targets.
    pub kind: Option<Kind>,
    /// Everything the action needs to run later. There may be a secret in it.
    pub with: &'a Inputs,
    /// The same to be shown, without secrets.
    pub shown: Json,
    /// The targets at which it would succeed, with the values before and after.
    pub results: &'a [Outcome],
}

/// What the audit log gets for each target. No secret among the inputs is in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry<'a> {
    pub caller: &'a Caller,
    pub action: &'static str,
    /// Lets the service keep reading apart from changing.
    pub effect: Effect,
    /// Kind and id. Nothing when the action takes no target.
    pub target: Option<(Kind, &'a str)>,
    /// Nothing was changed, it was only tried.
    pub trial: bool,
    pub ended: Ended,
    /// `null` when the handler gave none.
    pub before: Json,
    pub after: Json,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    Done,
    /// The code of the error only: its sentence and values may repeat an input. A refusal for
    /// want of a right is one of these.
    Failed {
        code: String,
    },
}
