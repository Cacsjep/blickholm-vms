//! Who asks for an action, and by which way.

use bh_model::action::{Action, Effect};
use bh_model::user::User;

/// A program acts for a user too, and never with more rights than that user has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub user: User,
    pub way: Way,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    Page,
    SmartBar,
    /// A program with an access key; `key` is the name of the key.
    Mcp {
        key: String,
    },
    Agent,
}

impl Caller {
    /// A click of a person is their consent. What a program asks for needs that of a person,
    /// unless it only reads.
    pub(crate) fn needs_consent(&self, action: &Action) -> bool {
        let is_program = match self.way {
            Way::Page | Way::SmartBar => false,
            Way::Mcp { .. } | Way::Agent => true,
        };
        is_program && action.effect != Effect::Reads
    }
}
