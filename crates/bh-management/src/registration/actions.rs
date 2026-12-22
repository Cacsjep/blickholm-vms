//! What a user decides about the servers that asked to join.

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type};
use bh_model::error::ApiError;
use bh_model::id::{ServerId, SiteId};
use bh_model::server::{Decision, Server};
use serde::Deserialize;
use serde_json::Value;

use super::Registrations;
use super::steps::{self, Change};
use crate::with;

pub const ACCEPT: Action = Action {
    name: "server.accept",
    sentence: "Accepts a server that asked to join, so that it belongs to the system.",
    inputs: &[Input::optional(
        "site",
        Type::Id(Kind::Site),
        "The site it belongs to. Needed only when there are several.",
    )],
    gives: Gives::Thing(Kind::Server),
    right: Right::Operate,
    target: Target::Many(Kind::Server),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const REFUSE: Action = Action {
    name: "server.refuse",
    sentence: "Refuses a server that asked to join, also one that was accepted.",
    inputs: &[],
    gives: Gives::Thing(Kind::Server),
    right: Right::Operate,
    target: Target::Many(Kind::Server),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const REMOVE: Action = Action {
    name: "server.remove",
    sentence: "Forgets a server, which may then ask to join again as a new one.",
    inputs: &[],
    gives: Gives::Nothing,
    right: Right::Configure,
    target: Target::Many(Kind::Server),
    effect: Effect::Loses,
    runs: Runs::AtOnce,
};

#[derive(Deserialize)]
struct Accept {
    site: Option<SiteId>,
}

impl Registrations {
    pub(crate) fn register(&self, catalogue: &mut Catalogue) -> Result<(), CatalogueError> {
        catalogue.register(ACCEPT, with(self, accept))?;
        catalogue.register(REFUSE, with(self, refuse))?;
        catalogue.register(REMOVE, with(self, remove))
    }
}

async fn accept(this: Registrations, order: Order<Accept>) -> Result<Done, ApiError> {
    let Registrations { database, changes } = this;
    let id: ServerId = order.id()?;
    let work = async move {
        let (site, by) = (order.inputs.site.clone(), &order.caller.user.name);
        steps::accept(&database.state()?, &id, site, by, order.trial).await
    };
    decided(&changes.run(work).await??)
}

async fn refuse(this: Registrations, order: Order<NoInputs>) -> Result<Done, ApiError> {
    let Registrations { database, changes } = this;
    let id: ServerId = order.id()?;
    let work = async move {
        let by = &order.caller.user.name;
        steps::decide(&database.state()?, &id, Decision::Reject, by, order.trial).await
    };
    decided(&changes.run(work).await??)
}

async fn remove(this: Registrations, order: Order<NoInputs>) -> Result<Done, ApiError> {
    let Registrations { database, changes } = this;
    let id: ServerId = order.id()?;
    let work = async move {
        let by = &order.caller.user.name;
        steps::remove(&database.state()?, &id, by, order.trial).await
    };
    let removed = changes.run(work).await??;
    Ok(Done::nothing().changed(json(&removed), Value::Null))
}

fn decided(change: &Change) -> Result<Done, ApiError> {
    let done = Done::giving(&change.after)?;
    Ok(done.changed(json(&change.before), json(&change.after)))
}

/// Writing a server cannot fail: it is plain fields with names.
fn json(server: &Server) -> Value {
    serde_json::to_value(server).unwrap_or_default()
}
