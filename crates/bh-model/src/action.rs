//! How a function of the product is described, once for the page, the smart bar and MCP: a
//! [`Thing`] says what exists, an [`Action`] what can be done with it. Both are plain constants
//! that stand beside the handler.
//!
//! A request is checked against the constant before the handler sees it ([`Action::check`],
//! [`Action::check_targets`]). The example bodies ([`Action::example`]) show at the first start
//! that the type the handler reads fits the constant.

mod body;
mod check;
mod error;
mod example;

use serde::Serialize;

use crate::access::Right;

pub use crate::id::Kind;
pub use body::{Call, Inputs, Selection, Targets, Value};
pub use check::MAX_TARGETS;
pub use error::InputError;
pub use example::Example;

/// Something that exists and has a place in the tree and the search.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Thing {
    pub kind: Kind,
    /// What it is, in English.
    pub sentence: &'static str,
    /// The kinds it lies under.
    pub under: &'static [Kind],
    /// The right that shows it.
    pub right: Right,
    /// The names of what the search looks at.
    pub found_by: &'static [&'static str],
}

/// Something that can be done.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Action {
    /// `kind.verb`, such as `server.accept`. It never changes once it is released.
    pub name: &'static str,
    /// What it does, in English.
    pub sentence: &'static str,
    pub inputs: &'static [Input],
    pub gives: Gives,
    /// What the user needs at each target.
    pub right: Right,
    pub target: Target,
    pub effect: Effect,
    pub runs: Runs,
}

/// One value a request carries under `with`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Input {
    pub name: &'static str,
    pub takes: Type,
    pub needed: bool,
    /// What it means, in English.
    pub sentence: &'static str,
}

impl Input {
    pub const fn needed(name: &'static str, takes: Type, sentence: &'static str) -> Self {
        Self {
            name,
            takes,
            needed: true,
            sentence,
        }
    }

    pub const fn optional(name: &'static str, takes: Type, sentence: &'static str) -> Self {
        Self {
            name,
            takes,
            needed: false,
            sentence,
        }
    }
}

/// What an input may hold. As JSON: `{"type":"whole","limits":{"least":1,...}}`. A `unit` is
/// empty when there is none.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "type", content = "limits", rename_all = "snake_case")]
pub enum Type {
    /// `longest` counts characters.
    Text {
        longest: usize,
    },
    /// A text that is never logged, never in the audit log and never in an answer.
    Secret {
        longest: usize,
    },
    /// The steps are counted from `least`; a step of 1 allows every number.
    Whole {
        least: i64,
        most: i64,
        step: i64,
        unit: &'static str,
    },
    /// The step is for the form only and not checked: most steps, such as 0.1, have no exact
    /// binary form.
    Decimal {
        least: f64,
        most: f64,
        step: f64,
        unit: &'static str,
    },
    Choice(&'static [&'static str]),
    YesNo,
    /// `host:port`, see [`crate::registration::check_address`].
    Address,
    Id(Kind),
    List {
        of: &'static Type,
        most: usize,
    },
}

/// The kind of answer for each target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "gives", content = "kind", rename_all = "snake_case")]
pub enum Gives {
    Nothing,
    Thing(Kind),
    List(Kind),
    /// A value of its own.
    Value,
}

/// What an action is done to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "count", content = "kind", rename_all = "snake_case")]
pub enum Target {
    None,
    One(Kind),
    Many(Kind),
}

/// Over MCP everything but `Reads` waits for a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Reads,
    Changes,
    /// Something cannot be got back.
    Loses,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Runs {
    AtOnce,
    /// For work that takes time.
    Job,
}

#[cfg(test)]
mod tests;
