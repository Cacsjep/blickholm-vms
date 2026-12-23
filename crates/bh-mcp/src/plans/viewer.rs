//! Who a plan is for: the user of its key, and whoever holds the right of its action at all its
//! targets. For everybody else it does not exist.

use std::sync::Arc;

use bh_action::{Caller, Catalogue, Host};
use bh_model::access::{Held, may};
use bh_model::error::ApiError;
use bh_model::id::UserId;
use bh_model::plan::Plan;

use super::Plans;
use crate::query_error;

pub(super) struct Viewer<'a> {
    plans: &'a Plans,
    user: &'a UserId,
    held: Vec<Held>,
    catalogue: Arc<Catalogue>,
    host: Box<dyn Host>,
}

impl<'a> Viewer<'a> {
    pub async fn of(plans: &'a Plans, caller: &'a Caller) -> Result<Self, ApiError> {
        let (catalogue, host) = plans.house()?;
        let held = host.held(caller).await?;
        Ok(Self {
            plans,
            user: &caller.user.id,
            held,
            catalogue,
            host,
        })
    }

    pub async fn may_open(&self, plan: &Plan) -> Result<bool, ApiError> {
        if plan.user.id == *self.user {
            return Ok(true);
        }
        // An action of an earlier version may be gone.
        let Some(action) = self.catalogue.all().find(|one| one.name == plan.action) else {
            return Ok(false);
        };
        // A grant on the whole installation reaches every target, so nobody has to look at them.
        if may(&self.held, action.right, &[]) {
            return Ok(true);
        }
        let Some(kind) = plan.kind else {
            return Ok(false);
        };
        let targets = self.plans.db()?.plan_targets(&plan.id).await;
        let targets = targets.map_err(|why| query_error(&why))?;
        let lines = self.host.lines(kind, &targets).await?;
        // A target that is gone lies nowhere, and only the whole installation reaches that.
        Ok(!targets.is_empty()
            && targets.iter().all(|id| {
                let line = lines.get(id);
                line.is_some_and(|line| may(&self.held, action.right, line))
            }))
    }
}
