//! The storages of the recording servers. A recording server makes its first one itself and
//! reports it (`supply.rs`).

use std::sync::Arc;

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type};
use bh_model::error::ApiError;
use bh_model::id::{ServerId, StorageId};
use bh_model::name::DisplayName;
use bh_model::number::{Days, Gigabytes};
use serde::Deserialize;

use crate::config::{Config, json};
use crate::query_error;
use crate::with;

pub const LIST: Action = Action {
    name: "storage.list",
    sentence: "Lists the storages of a recording server.",
    inputs: &[],
    gives: Gives::List(Kind::Storage),
    right: Right::See,
    target: Target::One(Kind::Server),
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

pub const SET: Action = Action {
    name: "storage.set",
    sentence: "Changes a storage. With fewer days or a smaller limit older recordings are \
               deleted.",
    inputs: &[
        Input::optional("name", Type::Text { longest: 64 }, "What people call it."),
        Input::optional(
            "days",
            number(1, 3650, "d"),
            "How long recordings are kept.",
        ),
        Input::optional(
            "limit_gb",
            number(0, 1_000_000, "GB"),
            "The space all recordings may take. 0: no limit.",
        ),
        Input::optional(
            "reserve_gb",
            number(1, 1_000_000, "GB"),
            "The space that is left free on the disk.",
        ),
        Input::optional(
            "is_default",
            Type::YesNo,
            "Makes it the one for cameras for which nobody chose a storage.",
        ),
    ],
    gives: Gives::Thing(Kind::Storage),
    right: Right::Configure,
    target: Target::Many(Kind::Storage),
    effect: Effect::Loses,
    runs: Runs::AtOnce,
};

const fn number(least: i64, most: i64, unit: &'static str) -> Type {
    Type::Whole {
        least,
        most,
        step: 1,
        unit,
    }
}

#[derive(Deserialize)]
struct Given {
    name: Option<DisplayName>,
    days: Option<Days>,
    limit_gb: Option<i64>,
    reserve_gb: Option<Gigabytes>,
    is_default: Option<bool>,
}

pub(crate) fn register(config: &Config, catalogue: &mut Catalogue) -> Result<(), CatalogueError> {
    catalogue.register(LIST, with(config, list))?;
    catalogue.register(SET, with(config, set))
}

async fn list(this: Config, order: Order<NoInputs>) -> Result<Done, ApiError> {
    let server: ServerId = order.id()?;
    let storages = this.db()?.storages(&server).await;
    Done::giving(&storages.map_err(|why| query_error(&why))?)
}

async fn set(this: Config, order: Order<Given>) -> Result<Done, ApiError> {
    let id: StorageId = order.id()?;
    let db = this.db()?;
    let (given, trial) = (Arc::clone(&order.inputs), order.trial);
    let work = async move {
        let before = db.storage(&id).await.map_err(|why| query_error(&why))?;
        let before = before.ok_or_else(|| not_found(&id))?;
        let mut after = before.clone();
        if let Some(name) = &given.name {
            after.name = name.clone();
        }
        after.keep.days = given.days.unwrap_or(after.keep.days);
        after.keep.limit_gb = match given.limit_gb {
            None => after.keep.limit_gb,
            Some(0) => None,
            Some(limit) => Some(Gigabytes::new(limit).map_err(|broken| broken.api_error())?),
        };
        after.reserve_gb = given.reserve_gb.unwrap_or(after.reserve_gb);
        if given.is_default == Some(false) && before.is_default {
            return Err(ApiError::new(
                "storage.default_needed",
                "The storage was not changed, because each recording server needs a default: \
                 make another storage the default instead.",
            ));
        }
        after.is_default = given.is_default.unwrap_or(after.is_default);
        if !trial && after != before {
            let saved = db.save_storage(&after).await;
            saved.map_err(|why| query_error(&why))?;
        }
        Ok((before, after))
    };
    let (before, after) = this.change(work).await?;
    Ok(Done::giving(&after)?.changed(json(&before), json(&after)))
}

fn not_found(id: &StorageId) -> ApiError {
    let id = id.as_str();
    let sentence = format!(
        "There is no storage with the id {id}, perhaps because it was removed in the meantime: \
         load the list again."
    );
    ApiError::new("storage.not_found", sentence).with("id", id)
}
