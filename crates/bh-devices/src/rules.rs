//! The rules that say what is recorded. They hold for the whole installation, so only a right
//! there reaches them.

use std::sync::Arc;

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_db::Db;
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type};
use bh_model::error::{ApiError, ModelError};
use bh_model::id::{RuleId, SensorId};
use bh_model::name::DisplayName;
use bh_model::number::{Days, SecondsAfter, SecondsBefore};
use bh_model::rule::{BeforeFrom, Cameras, Record, RecordedStream, Rule, While};
use serde::Deserialize;
use serde_json::Value as Json;

use crate::config::{Config, json};
use crate::query_error;
use crate::with;
use crate::world::World;

const CAMERAS: Type = Type::List {
    of: &Type::Id(Kind::Sensor),
    most: 10_000,
};

pub const LIST: Action = Action {
    name: "rule.list",
    sentence: "Lists the rules that say what is recorded.",
    inputs: &[],
    gives: Gives::List(Kind::Rule),
    right: Right::See,
    target: Target::None,
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

pub const ADD: Action = Action {
    name: "rule.add",
    sentence: "Adds a rule that records cameras.",
    inputs: &inputs(true),
    gives: Gives::Thing(Kind::Rule),
    right: Right::Configure,
    target: Target::None,
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const SET: Action = Action {
    name: "rule.set",
    sentence: "Changes a rule. What is not named stays.",
    inputs: &inputs(false),
    gives: Gives::Thing(Kind::Rule),
    right: Right::Configure,
    target: Target::Many(Kind::Rule),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const REMOVE: Action = Action {
    name: "rule.remove",
    sentence: "Removes a rule. What it recorded is kept as long as it was meant to be.",
    inputs: &[],
    gives: Gives::Nothing,
    right: Right::Configure,
    target: Target::Many(Kind::Rule),
    effect: Effect::Loses,
    runs: Runs::AtOnce,
};

/// A new rule needs a name and a reason to record.
const fn inputs(is_new: bool) -> [Input; 14] {
    [
        Input {
            name: "name",
            takes: Type::Text { longest: 64 },
            needed: is_new,
            sentence: "What people call it.",
        },
        Input {
            name: "while",
            takes: Type::Choice(&["motion", "always"]),
            needed: is_new,
            sentence: "When it records.",
        },
        Input::optional("is_on", Type::YesNo, "Whether it is used."),
        Input::optional(
            "any_camera",
            Type::YesNo,
            "It is for every camera, also those added later.",
        ),
        Input::optional("cameras", CAMERAS, "The cameras it is for, instead of any."),
        Input::optional("but_not", CAMERAS, "Cameras it is not for."),
        Input::optional(
            "stream",
            Type::Choice(&["large", "small"]),
            "The stream that is recorded.",
        ),
        Input::optional(
            "before",
            number(0, 30, "s"),
            "Recorded from before the motion.",
        ),
        Input::optional("after", number(0, 3600, "s"), "Recorded after the motion."),
        Input::optional(
            "before_from",
            Type::Choice(&["same_stream", "small"]),
            "Where the seconds before come from. The small stream saves bandwidth.",
        ),
        Input::optional(
            "days",
            number(0, 3650, "d"),
            "How long it is kept. 0: as long as the storage says.",
        ),
        Input::optional(
            "storage",
            Type::Text { longest: 64 },
            "The name of the storage. Empty: that of the camera.",
        ),
        Input::optional("sound", Type::YesNo, "Whether sound is recorded."),
        Input::optional("metadata", Type::YesNo, "Whether metadata is recorded."),
    ]
}

const fn number(least: i64, most: i64, unit: &'static str) -> Type {
    Type::Whole {
        least,
        most,
        step: 1,
        unit,
    }
}

#[derive(Default, Deserialize)]
struct Given {
    name: Option<DisplayName>,
    #[serde(rename = "while")]
    lasts: Option<While>,
    is_on: Option<bool>,
    any_camera: Option<bool>,
    cameras: Option<Vec<SensorId>>,
    but_not: Option<Vec<SensorId>>,
    stream: Option<RecordedStream>,
    before: Option<SecondsBefore>,
    after: Option<SecondsAfter>,
    before_from: Option<BeforeFrom>,
    days: Option<i64>,
    storage: Option<String>,
    sound: Option<bool>,
    metadata: Option<bool>,
}

pub(crate) fn register(config: &Config, catalogue: &mut Catalogue) -> Result<(), CatalogueError> {
    catalogue.register(LIST, with(config, list))?;
    catalogue.register(ADD, with(config, add))?;
    catalogue.register(SET, with(config, set))?;
    catalogue.register(REMOVE, with(config, remove))
}

async fn list(this: Config, _: Order<NoInputs>) -> Result<Done, ApiError> {
    let rules = this.db()?.rules().await;
    Done::giving(&rules.map_err(|why| query_error(&why))?)
}

async fn add(this: Config, order: Order<Given>) -> Result<Done, ApiError> {
    let db = this.db()?;
    let id: RuleId = db.new_id().await.map_err(|why| query_error(&why))?;
    // Both are needed inputs, so what stands here for them is always replaced.
    let empty = Rule {
        id,
        name: DisplayName::parse("-").map_err(|broken| broken.api_error())?,
        is_on: true,
        cameras: Cameras::Any,
        but_not: Vec::new(),
        lasts: While::Motion,
        record: Record::default(),
    };
    let world = this.world().await?;
    let rule = changed(empty, &order.inputs, &world)?;
    let done = Done::giving(&rule)?.changed(Json::Null, json(&rule));
    if !order.trial {
        this.change(async move { save(&db, &rule).await }).await?;
    }
    Ok(done)
}

async fn set(this: Config, order: Order<Given>) -> Result<Done, ApiError> {
    let id: RuleId = order.id()?;
    let (db, world) = (this.db()?, this.world().await?);
    let (given, trial) = (Arc::clone(&order.inputs), order.trial);
    let work = async move {
        let before = stored(&db, &id).await?;
        let after = changed(before.clone(), &given, &world)?;
        if !trial && after != before {
            save(&db, &after).await?;
        }
        Ok((before, after))
    };
    let (before, after) = this.change(work).await?;
    Ok(Done::giving(&after)?.changed(json(&before), json(&after)))
}

async fn remove(this: Config, order: Order<NoInputs>) -> Result<Done, ApiError> {
    let id: RuleId = order.id()?;
    let db = this.db()?;
    let rule = stored(&db, &id).await?;
    if !order.trial {
        let work = async move {
            let removed = db.remove_rule(&id).await;
            removed.map_err(|why| query_error(&why))
        };
        this.change(work).await?;
    }
    Ok(Done::nothing().changed(json(&rule), Json::Null))
}

async fn save(db: &Db, rule: &Rule) -> Result<(), ApiError> {
    let saved = db.save_rule(rule).await;
    saved.map_err(|why| query_error(&why))
}

async fn stored(db: &Db, id: &RuleId) -> Result<Rule, ApiError> {
    let rule = db.rule(id).await.map_err(|why| query_error(&why))?;
    rule.ok_or_else(|| {
        let id = id.as_str();
        let sentence = format!(
            "There is no rule with the id {id}, perhaps because it was removed in the meantime: \
             load the list again."
        );
        ApiError::new("rule.not_found", sentence).with("id", id)
    })
}

fn changed(mut rule: Rule, given: &Given, world: &World) -> Result<Rule, ApiError> {
    let broken = |broken: ModelError| broken.api_error();
    if let Some(name) = &given.name {
        rule.name = name.clone();
    }
    rule.lasts = given.lasts.unwrap_or(rule.lasts);
    rule.is_on = given.is_on.unwrap_or(rule.is_on);
    rule.cameras = match (given.any_camera, &given.cameras) {
        (Some(true), None) => Cameras::Any,
        (None | Some(false), Some(cameras)) => Cameras::These(cameras.clone()),
        (None, None) => rule.cameras,
        (Some(false), None) if matches!(rule.cameras, Cameras::These(_)) => rule.cameras,
        _ => {
            return Err(ApiError::new(
                "rule.cameras_unclear",
                "The rule was not stored, because it is not clear which cameras it is for: \
                 choose either any camera, or a list of cameras.",
            ));
        }
    };
    if let Some(but_not) = &given.but_not {
        rule.but_not = but_not.clone();
    }
    let listed = given.cameras.iter().chain(&given.but_not).flatten();
    for camera in listed {
        if world.home(Kind::Sensor, camera.as_str()).is_none() {
            let id = camera.as_str();
            let sentence = format!(
                "The rule was not stored, because there is no camera with the id {id}: load the \
                 cameras again and choose anew."
            );
            return Err(ApiError::new("rule.camera_unknown", sentence).with("id", id));
        }
    }
    let record = &mut rule.record;
    record.stream = given.stream.unwrap_or(record.stream);
    record.before = given.before.unwrap_or(record.before);
    record.after = given.after.unwrap_or(record.after);
    record.before_from = given.before_from.unwrap_or(record.before_from);
    record.days = match given.days {
        None => record.days,
        Some(0) => None,
        Some(days) => Some(Days::new(days).map_err(broken)?),
    };
    record.storage = match given.storage.as_deref() {
        None => record.storage.take(),
        Some("") => None,
        Some(name) => Some(DisplayName::parse(name).map_err(broken)?),
    };
    record.sound = given.sound.unwrap_or(record.sound);
    record.metadata = given.metadata.unwrap_or(record.metadata);
    Ok(rule)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_changes_only_where_it_is_told_to() {
        let id = RuleId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap();
        let (rule, world) = (Rule::shipped(id), World::default());
        let same = changed(rule.clone(), &Given::default(), &world).unwrap();
        assert_eq!(same, rule);

        let given = Given {
            lasts: Some(While::Always),
            days: Some(7),
            storage: Some("Long".to_owned()),
            ..Given::default()
        };
        let other = changed(rule.clone(), &given, &world).unwrap();
        assert_eq!(other.lasts, While::Always);
        assert_eq!(other.record.days, Some(Days::new(7).unwrap()));
        assert_eq!(other.record.storage.as_ref().unwrap().as_str(), "Long");
        let back = Given {
            lasts: Some(While::Motion),
            days: Some(0),
            storage: Some(String::new()),
            ..Given::default()
        };
        assert_eq!(changed(other, &back, &world).unwrap(), rule);

        let camera = SensorId::parse("7c9e6679-7425-40de-944b-e07fc1f90ae7").unwrap();
        for (any_camera, cameras, code) in [
            (Some(true), Some(vec![]), "rule.cameras_unclear"),
            (Some(false), None, "rule.cameras_unclear"),
            (None, Some(vec![camera]), "rule.camera_unknown"),
        ] {
            let given = Given {
                any_camera,
                cameras,
                ..Given::default()
            };
            assert_eq!(
                changed(rule.clone(), &given, &world).unwrap_err().code,
                code
            );
        }
    }
}
