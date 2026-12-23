//! What a person does with plans. A program only sees them.

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type, Value};
use bh_model::error::ApiError;
use bh_model::id::PlanId;
use bh_model::plan::PlanState;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use super::{Plans, Viewer, changed, ended, first_error, is_same, json_of, read};
use crate::query_error;

pub const LIST: Action = Action {
    name: "plan.list",
    sentence: "Lists what programs want to change and the user may decide, first what still waits.",
    inputs: &[],
    gives: Gives::List(Kind::Plan),
    right: Right::See,
    target: Target::None,
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

pub const SHOW: Action = Action {
    name: "plan.show",
    sentence: "Shows a plan: what would change at each target, and how it ended.",
    inputs: &[],
    gives: Gives::Thing(Kind::Plan),
    right: Right::See,
    target: Target::One(Kind::Plan),
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

pub const CONFIRM: Action = Action {
    name: "plan.confirm",
    sentence: "Runs what a program asked for, in the name of the person who confirms it. They need \
               the right for it at every target.",
    inputs: &[Input::needed(
        "version",
        Type::Whole {
            least: 1,
            most: 1_000_000_000,
            step: 1,
            unit: "",
        },
        "The version of the plan that the person has seen.",
    )],
    gives: Gives::Thing(Kind::Plan),
    // The right the action of the plan needs is checked when it runs.
    right: Right::See,
    target: Target::One(Kind::Plan),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const REFUSE: Action = Action {
    name: "plan.refuse",
    sentence: "Refuses what a program asked for, so that it is never run.",
    inputs: &[],
    gives: Gives::Nothing,
    right: Right::See,
    target: Target::Many(Kind::Plan),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

#[derive(Deserialize)]
struct Confirm {
    version: i64,
}

pub(crate) fn register(plans: &Plans, catalogue: &mut Catalogue) -> Result<(), CatalogueError> {
    let this = plans.clone();
    catalogue.register(LIST, move |order: Order<NoInputs>| {
        list(this.clone(), order)
    })?;
    let this = plans.clone();
    catalogue.register(SHOW, move |order: Order<NoInputs>| {
        show(this.clone(), order)
    })?;
    // These two are the consent itself.
    let this = plans.clone();
    catalogue.register_for_people(CONFIRM, move |order: Order<Confirm>| {
        confirm(this.clone(), order)
    })?;
    let this = plans.clone();
    catalogue.register_for_people(REFUSE, move |order: Order<NoInputs>| {
        refuse(this.clone(), order)
    })
}

async fn list(this: Plans, order: Order<NoInputs>) -> Result<Done, ApiError> {
    let plans = this.db()?.plans(&order.caller.user.id).await;
    let viewer = Viewer::of(&this, &order.caller).await?;
    let mut shown = Vec::new();
    for plan in plans.map_err(|why| query_error(&why))? {
        if viewer.may_open(&plan).await? {
            shown.push(plan);
        }
    }
    Done::giving(&shown)
}

async fn show(this: Plans, order: Order<NoInputs>) -> Result<Done, ApiError> {
    Done::giving(&this.opened(&order.caller, &order.id()?).await?)
}

async fn confirm(this: Plans, order: Order<Confirm>) -> Result<Done, ApiError> {
    let id: PlanId = order.id()?;
    let version = order.inputs.version;
    let mut found = this.waiting(&order.caller, &id).await?;
    if found.plan.version != version {
        return Err(changed());
    }
    let with = this.inputs(&id).await?;
    let caller = &order.caller;

    // One target that is not possible any more, or not for this person, stops the whole plan.
    let tried = this.run(caller, &found, &with, true).await?;
    if let Some(error) = first_error(&tried.results) {
        return Err(error.clone());
    }
    let now: Value = read(json_of(&tried.results)?)?;
    if !is_same(&found.shown, &now) {
        if !order.trial {
            let stored = this.db()?.show_plan_again(&id, version, &now).await;
            stored.map_err(|why| query_error(&why))?;
        }
        return Err(changed());
    }
    let after = json!({ "state": PlanState::Confirmed });
    if order.trial {
        return Ok(Done::nothing().changed(waits(), after));
    }

    // From here on nobody else can decide it, so it runs once.
    decide(&this, &id, version, PlanState::Confirmed, &order).await?;
    let results = match this.run(caller, &found, &with, false).await {
        Ok(answer) => json_of(&answer.results)?,
        Err(error) => json!([{ "state": "failed", "error": error }]),
    };
    let results: Value = read(results)?;
    let stored = match this.db() {
        Ok(db) => {
            let stored = db.save_plan_results(&id, &results).await;
            stored.map_err(|why| why.api_error())
        }
        Err(why) => Err(why),
    };
    if let Err(why) = stored {
        // It has run, and the answer below says how.
        bh_log::error!(
            "How the plan {} ended could not be stored: {}",
            id.as_str(),
            why.error
        );
    }
    found.plan.state = PlanState::Confirmed;
    found.plan.ended_by = Some(caller.user.name.clone());
    found.results = results;
    Ok(Done::giving(&found)?.changed(waits(), after))
}

async fn refuse(this: Plans, order: Order<NoInputs>) -> Result<Done, ApiError> {
    let id: PlanId = order.id()?;
    let found = this.waiting(&order.caller, &id).await?;
    if !order.trial {
        let version = found.plan.version;
        decide(&this, &id, version, PlanState::Refused, &order).await?;
    }
    Ok(Done::nothing().changed(waits(), json!({ "state": PlanState::Refused })))
}

/// Ends the plan, unless somebody was faster.
async fn decide<I>(
    this: &Plans,
    id: &PlanId,
    version: i64,
    state: PlanState,
    order: &Order<I>,
) -> Result<(), ApiError> {
    let by = &order.caller.user.name;
    let decided = this.db()?.decide_plan(id, version, state, by).await;
    if decided.map_err(|why| query_error(&why))? {
        return Ok(());
    }
    Err(match this.found(id).await?.plan.state {
        PlanState::Waiting => changed(),
        state => ended(state),
    })
}

fn waits() -> Json {
    json!({ "state": PlanState::Waiting })
}
