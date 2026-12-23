//! Who asks for an action, and by which way.

use bh_model::action::{Action, Effect};
use bh_model::id::KeyId;
use bh_model::user::User;

/// A program acts for a user too, and never with more rights than that user has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub user: User,
    pub way: Way,
    /// Where the request came from, for the audit log.
    pub from: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    Page,
    SmartBar,
    /// A program with an access key; `key` is the name of the key.
    Mcp {
        id: KeyId,
        key: String,
    },
    /// The user confirmed in the page what a program with this key asked for.
    Confirmed {
        key: String,
    },
    Agent,
}

impl Caller {
    /// A click of a person is their consent. What a program asks for needs that of a person,
    /// unless it only reads.
    pub(crate) fn needs_consent(&self, action: &Action) -> bool {
        self.is_program() && action.effect != Effect::Reads
    }

    pub(crate) fn is_program(&self) -> bool {
        match self.way {
            Way::Page | Way::SmartBar | Way::Confirmed { .. } => false,
            Way::Mcp { .. } | Way::Agent => true,
        }
    }
}
