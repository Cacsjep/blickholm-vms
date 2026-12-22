//! The audit log: who did what, when, by which way, and how it ended.

use serde::{Deserialize, Serialize};

use crate::action::Value;
use crate::id::{Kind, UserId};

/// What is written. No secret may be in it: whoever makes it takes them out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    /// `None` for somebody who is not signed in, and for the system itself.
    pub user: Option<UserId>,
    /// Their name at that time, which stays when the user is removed.
    pub who: String,
    /// `page`, `smart_bar`, `mcp` or `agent`.
    pub way: String,
    /// The name of the access key, over MCP.
    pub key: Option<String>,
    /// Where the request came from, as far as it is known.
    pub from: Option<String>,
    /// The name of the action, such as `server.accept`.
    pub action: String,
    pub target: Option<AuditTarget>,
    /// It was only tried, and nothing was changed.
    pub trial: bool,
    /// The code of the error. `None`: it was done.
    pub failed: Option<String>,
    pub before: Value,
    pub after: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditTarget {
    pub kind: Kind,
    pub id: String,
}

/// An entry as it is read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditLine {
    /// Rises with each entry; the next page is asked for with the last one of this page.
    pub number: i64,
    /// Milliseconds since 1970, UTC.
    pub at: i64,
    pub entry: AuditEntry,
}
