//! What a program wants to change. It is kept as a plan until a person confirms or refuses it.

use serde::{Deserialize, Serialize};

use crate::action::Value;
use crate::id::{KeyId, Kind, PlanId, UserId};
use crate::user::User;

/// How many plans of one key may wait at the same time.
pub const MAX_WAITING: usize = 100;
/// How long a plan waits before it ends by itself.
pub const WAITS_DAYS: u16 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanState {
    Waiting,
    /// It was run. How that ended stands in the results.
    Confirmed,
    Refused,
    /// Nobody decided in time.
    Expired,
}

impl PlanState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Confirmed => "confirmed",
            Self::Refused => "refused",
            Self::Expired => "expired",
        }
    }
}

/// A plan as a list shows it. All times are milliseconds since 1970, UTC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub id: PlanId,
    pub state: PlanState,
    /// The user of the key.
    pub user: User,
    /// The name of the key.
    pub key: String,
    /// The name of the action, such as `server.accept`.
    pub action: String,
    /// What it would be done to. `None` when the action takes no target.
    pub kind: Option<Kind>,
    pub count: u32,
    /// Rises when `shown` changes. Who confirms says which one they saw.
    pub version: i64,
    pub made_at: i64,
    pub ends_at: i64,
    pub ended_at: Option<i64>,
    /// Who confirmed or refused it.
    pub ended_by: Option<String>,
}

/// A plan with everything a person needs to decide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanDetail {
    #[serde(flatten)]
    pub plan: Plan,
    pub targets: Vec<String>,
    /// The inputs, with `***` for a secret.
    pub with: Value,
    /// What trying it answered for each target, with the values before and after.
    pub shown: Value,
    /// What running it answered for each target. Nothing until it was run, or when the service
    /// ended meanwhile.
    pub results: Value,
}

/// A plan that is to be stored.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewPlan {
    pub id: PlanId,
    pub key: KeyId,
    pub user: UserId,
    pub action: String,
    pub kind: Option<Kind>,
    pub targets: Vec<String>,
    pub with: Value,
    pub shown: Value,
}
