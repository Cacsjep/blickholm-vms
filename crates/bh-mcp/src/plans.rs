//! Plans: what a program wants to change waits here until a person confirms or refuses it.
//!
//! A plan holds what trying it answered. Whoever confirms sees that, and it is tried again before
//! it runs: when the answer is another one by then, nothing happens and the new one is shown.

mod actions;
mod viewer;

use std::sync::{Arc, OnceLock, Weak};

use bh_action::{Answer, Caller, Catalogue, Host, Outcome, State, Way, Wish};
use bh_auth::{SealError, SealKey};
use bh_db::Db;
use bh_model::action::{Call, Inputs, Targets, Value};
use bh_model::error::ApiError;
use bh_model::id::PlanId;
use bh_model::plan::{MAX_WAITING, NewPlan, PlanDetail, PlanState};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value as Json, json};

use crate::{Database, query_error};
use viewer::Viewer;

pub(crate) use actions::register;
#[cfg(test)]
pub(crate) use actions::{CONFIRM, LIST};

/// In bytes. More than this nobody reads before they confirm.
const MAX_SHOWN: usize = 1024 * 1024;

type HostMaker = Box<dyn Fn(&Plans) -> Box<dyn Host> + Send + Sync>;

/// Clones are the same ones.
#[derive(Clone)]
pub struct Plans(Arc<Inner>);

struct Inner {
    database: Database,
    key: Result<SealKey, SealError>,
    /// The catalogue holds the actions for plans, and these need the catalogue to run a plan. So
    /// it is given later, and weakly, or neither would ever go away.
    house: OnceLock<(Weak<Catalogue>, HostMaker)>,
}

impl Plans {
    /// `key` seals the inputs of the plans, because there may be a password among them.
    pub fn new(
        database: impl Fn() -> Result<Db, ApiError> + Send + Sync + 'static,
        key: Result<SealKey, SealError>,
    ) -> Self {
        Self(Arc::new(Inner {
            database: Arc::new(database),
            key,
            house: OnceLock::new(),
        }))
    }

    /// Says with what a confirmed plan is run. Only the first call counts.
    pub fn bind(
        &self,
        catalogue: &Arc<Catalogue>,
        host: impl Fn(&Plans) -> Box<dyn Host> + Send + Sync + 'static,
    ) {
        let house = (Arc::downgrade(catalogue), Box::new(host) as HostMaker);
        if self.0.house.set(house).is_err() {
            bh_log::error!("The plans were given a second catalogue, which is not used.");
        }
    }

    pub(crate) fn database(&self) -> &Database {
        &self.0.database
    }

    fn db(&self) -> Result<Db, ApiError> {
        (self.0.database)()
    }

    fn key(&self) -> Result<&SealKey, ApiError> {
        self.0.key.as_ref().map_err(SealError::api_error)
    }

    /// Stores the wish of a program, for [`Host::keep`].
    pub async fn keep(&self, wish: Wish<'_>) -> Result<PlanId, ApiError> {
        let Way::Mcp { id: key, .. } = &wish.caller.way else {
            return Err(no_key(wish.action.name));
        };
        let shown = json_of(&wish.results)?;
        if shown.to_string().len() > MAX_SHOWN {
            return Err(too_large());
        }
        let db = self.db()?;
        let id: PlanId = db.new_id().await.map_err(|why| query_error(&why))?;
        let with = json_of(wish.with)?.to_string();
        let sealed = self.key()?.seal(id.as_str(), &with);
        let sealed = sealed.map_err(|why| why.api_error())?;
        let targets = wish.results.iter().filter_map(|one| one.target.clone());
        let plan = NewPlan {
            id,
            key: key.clone(),
            user: wish.caller.user.id.clone(),
            action: wish.action.name.to_owned(),
            kind: wish.kind,
            targets: targets.collect(),
            with: read(wish.shown)?,
            shown: read(shown)?,
        };
        let added = db.add_plan(&plan, &sealed).await;
        if !added.map_err(|why| query_error(&why))? {
            return Err(too_many());
        }
        Ok(plan.id)
    }

    /// The plan, when the caller may open it. For everybody else there is none.
    async fn opened(&self, caller: &Caller, id: &PlanId) -> Result<PlanDetail, ApiError> {
        let found = self.found(id).await?;
        let viewer = Viewer::of(self, caller).await?;
        if viewer.may_open(&found.plan).await? {
            Ok(found)
        } else {
            Err(not_found(id))
        }
    }

    /// The same, when it still waits.
    async fn waiting(&self, caller: &Caller, id: &PlanId) -> Result<PlanDetail, ApiError> {
        let found = self.opened(caller, id).await?;
        match found.plan.state {
            PlanState::Waiting => Ok(found),
            state => Err(ended(state)),
        }
    }

    async fn found(&self, id: &PlanId) -> Result<PlanDetail, ApiError> {
        let found = self.db()?.plan(id).await;
        found
            .map_err(|why| query_error(&why))?
            .ok_or_else(|| not_found(id))
    }

    /// The inputs as the program gave them.
    async fn inputs(&self, id: &PlanId) -> Result<Inputs, ApiError> {
        let sealed = self.db()?.plan_inputs(id).await;
        let sealed = sealed.map_err(|why| query_error(&why))?;
        // Somebody decided it since it was read.
        let sealed = sealed.ok_or_else(|| ended(PlanState::Expired))?;
        let opened = self.key()?.open(id.as_str(), &sealed);
        let opened = opened.map_err(|why| why.api_error())?;
        serde_json::from_str(&opened).map_err(|why| broken(&why.to_string()))
    }

    fn house(&self) -> Result<(Arc<Catalogue>, Box<dyn Host>), ApiError> {
        let house = self.0.house.get();
        let house = house.and_then(|(catalogue, host)| Some((catalogue.upgrade()?, host(self))));
        house.ok_or_else(|| broken("there is no catalogue"))
    }

    /// Runs the action of a plan as `caller`, whose rights count at each target.
    async fn run(
        &self,
        caller: &Caller,
        found: &PlanDetail,
        with: &Inputs,
        trial: bool,
    ) -> Result<Answer, ApiError> {
        let (catalogue, host) = self.house()?;
        let caller = Caller {
            way: Way::Confirmed {
                key: found.plan.key.clone(),
            },
            ..caller.clone()
        };
        let targets = found.plan.kind.map(|_| Targets::Ids(found.targets.clone()));
        let call = Call {
            targets,
            with: with.clone(),
            try_first: trial,
        };
        let name = &found.plan.action;
        let ended = catalogue.run(&*host, caller, name, call, trial).await;
        ended.map_err(bh_action::Refusal::into_error)
    }
}

/// The first error among the results.
fn first_error(results: &[Outcome]) -> Option<&ApiError> {
    results.iter().find_map(|one| match &one.state {
        State::Failed { error } => Some(error),
        State::Done(_) => None,
    })
}

/// Whether two trials would change the same. A new thing gets another id at each trial, and what
/// else an action answers beside the values before and after is no change.
fn is_same(one: &Value, other: &Value) -> bool {
    let essence = |shown: &Value| -> Option<Vec<Json>> {
        let results = serde_json::to_value(shown).ok()?;
        let each = results.as_array()?.iter().map(|result| {
            let (before, mut after) = (result["before"].clone(), result["after"].clone());
            if let (Json::Null, Some(fields)) = (&before, after.as_object_mut()) {
                fields.remove("id");
            }
            json!([result["target"], before, after])
        });
        Some(each.collect())
    };
    match (essence(one), essence(other)) {
        (Some(one), Some(other)) => one == other,
        _ => false,
    }
}

fn json_of(value: &impl Serialize) -> Result<Json, ApiError> {
    serde_json::to_value(value).map_err(|why| broken(&why.to_string()))
}

fn read<T: DeserializeOwned>(value: Json) -> Result<T, ApiError> {
    serde_json::from_value(value).map_err(|why| broken(&why.to_string()))
}

fn broken(reason: &str) -> ApiError {
    let sentence = format!(
        "Nothing was done, because the plan cannot be used ({reason}). This is a mistake in the \
         program: report it to Blickholm."
    );
    ApiError::new("plan.broken", sentence).with("reason", reason)
}

fn no_key(action: &str) -> ApiError {
    let sentence = format!(
        "Nothing was done, because {action:?} changes something and only a program with an access \
         key can ask for that: do it in the page yourself."
    );
    ApiError::new("action.needs_consent", sentence).with("action", action)
}

fn too_large() -> ApiError {
    ApiError::new(
        "plan.too_large",
        "Nothing was kept, because this would change more at once than a person can look through: \
         ask for it in several parts.",
    )
}

fn too_many() -> ApiError {
    let sentence = format!(
        "Nothing was kept, because {MAX_WAITING} plans of this access key wait already, or the \
         key was ended: let a person confirm or refuse some of them in the page first."
    );
    ApiError::new("plan.too_many", sentence).with("most", MAX_WAITING.to_string())
}

fn not_found(id: &PlanId) -> ApiError {
    let id = id.as_str();
    let sentence = format!(
        "There is no plan with the id {id}: plans are kept for 30 days after their time is over. \
         Load the list again."
    );
    ApiError::new("plan.not_found", sentence).with("id", id)
}

fn ended(state: PlanState) -> ApiError {
    let state = state.as_str();
    let sentence = format!(
        "Nothing was done, because this plan no longer waits ({state}): load it again to see how \
         it ended."
    );
    ApiError::new("plan.ended", sentence).with("state", state)
}

fn changed() -> ApiError {
    ApiError::new(
        "plan.changed",
        "Nothing was done, because the plan would now change something else than it showed: load \
         it again, look at it, and then confirm it.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(json: Json) -> Value {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn a_plan_is_the_same_while_it_changes_the_same() {
        let one = |before: Json, after: Json, more: i64| {
            let thing = json!({ "more": more });
            shown(json!([{ "target": "a", "state": "done", "thing": thing,
                "before": before, "after": after }]))
        };
        let old = one(json!({ "rate": 25 }), json!({ "rate": 12 }), 1);
        assert!(is_same(
            &old,
            &one(json!({ "rate": 25 }), json!({ "rate": 12 }), 2)
        ));
        assert!(!is_same(
            &old,
            &one(json!({ "rate": 20 }), json!({ "rate": 12 }), 1)
        ));
        assert!(!is_same(&old, &shown(json!([]))));
        assert!(!is_same(&shown(json!(1)), &shown(json!(1))));
    }

    #[test]
    fn a_new_thing_has_another_id_each_time() {
        let made = |id: &str, name: &str| {
            shown(json!([{ "target": "a", "after": { "id": id, "name": name } }]))
        };
        assert!(is_same(&made("1", "Gate"), &made("2", "Gate")));
        assert!(!is_same(&made("1", "Gate"), &made("2", "Yard")));
        let kept = |id: &str| {
            shown(json!([{ "target": "a", "before": { "id": "1" }, "after": { "id": id } }]))
        };
        assert!(!is_same(&kept("1"), &kept("2")));
    }
}
