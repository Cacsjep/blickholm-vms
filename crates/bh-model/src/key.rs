//! The access key with which a program signs in as a user, without the key itself.

use serde::{Deserialize, Serialize};

use crate::id::KeyId;
use crate::name::DisplayName;
use crate::user::User;

/// How many keys one user may have, also counting those whose time is over.
pub const MAX_KEYS: usize = 20;

/// All times are milliseconds since 1970, UTC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessKey {
    pub id: KeyId,
    /// The program does what this user may do, and nothing more.
    pub user: User,
    /// No other key of the user has it, because the audit log names the key by it.
    pub name: DisplayName,
    pub made_at: i64,
    /// From then on nobody gets in with it.
    pub ends_at: i64,
    pub is_over: bool,
    /// To the minute. `None`: never.
    pub last_used_at: Option<i64>,
}
