//! What a person sees and sets of the cameras: the rows of the tree, the view of one camera
//! with what it does and why, and from when on it sees motion. What is set of its streams is in
//! `streams`.

mod streams;

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type};
use bh_model::choice::Choice;
use bh_model::device::Sensor;
use bh_model::error::ApiError;
use bh_model::id::{DeviceId, SensorId, ServerId, StreamId};
use bh_model::number::Days;
use bh_model::rule::{RecordedStream, Rule};
use bh_model::stream::{Stream, StreamUse, serving};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::config::{Config, Password};
use crate::query_error;
use crate::settings;
use crate::state::{State, States};
use crate::with;
use crate::world::Part;
use streams::{STREAM_SET, set_stream};

pub const DEVICES: Action = Action {
    name: "server.children",
    sentence: "Lists the devices of a recording server with their states, 200 at a time.",
    inputs: &[Input::optional(
        "after",
        Type::Id(Kind::Device),
        "The last device of the page before.",
    )],
    gives: Gives::List(Kind::Device),
    right: Right::See,
    target: Target::One(Kind::Server),
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

pub const SENSORS: Action = Action {
    name: "device.children",
    sentence: "Lists the cameras of a device with their states.",
    inputs: &[],
    gives: Gives::List(Kind::Sensor),
    right: Right::See,
    target: Target::One(Kind::Device),
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

pub const SHOW: Action = Action {
    name: "sensor.show",
    sentence: "Shows a camera with its streams, how they are, and what is recorded because of \
               which rule.",
    inputs: &[],
    gives: Gives::Value,
    right: Right::See,
    target: Target::One(Kind::Sensor),
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

pub const MOTION_SET: Action = Action {
    name: "motion.set",
    sentence: "Sets how little movement is enough for motion at a camera. What is not named \
               stays.",
    inputs: &[
        Input::optional(
            "sensitivity",
            whole(1, 100, ""),
            "With 100 the smallest stir counts, with 1 only the greatest.",
        ),
        Input::optional(
            "threshold",
            whole(1, 100, ""),
            "The value of motion from which on it counts as motion.",
        ),
    ],
    gives: Gives::Nothing,
    right: Right::Configure,
    target: Target::Many(Kind::Sensor),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

const fn whole(least: i64, most: i64, unit: &'static str) -> Type {
    Type::Whole {
        least,
        most,
        step: 1,
        unit,
    }
}

#[derive(Deserialize)]
struct After {
    after: Option<DeviceId>,
}

#[derive(Deserialize)]
struct SetMotion {
    sensitivity: Option<i64>,
    threshold: Option<i64>,
}

/// A row of the tree.
#[derive(Serialize)]
struct Row<'a, T> {
    kind: Kind,
    #[serde(flatten)]
    thing: &'a T,
    state: State,
    /// Of a device only: what did not stop it, but a technician should know.
    #[serde(skip_serializing_if = "Option::is_none")]
    notices: Option<&'a [ApiError]>,
}

/// What one rule makes of a camera.
#[derive(Debug, PartialEq, Serialize)]
struct Does<'a> {
    rule: &'a Rule,
    /// The stream it records now. None: the camera has no stream yet.
    stream: Option<StreamId>,
    /// Where to. None: the server has no storage yet.
    storage: Option<&'a str>,
    storage_name: Option<&'a str>,
    /// The rule names a storage this server does not have, so another one is used.
    is_other_storage: bool,
    days: Option<Days>,
}

pub(crate) fn register(config: &Config, catalogue: &mut Catalogue) -> Result<(), CatalogueError> {
    catalogue.register(DEVICES, with(config, devices))?;
    catalogue.register(SENSORS, with(config, sensors))?;
    catalogue.register(SHOW, with(config, show))?;
    catalogue.register(STREAM_SET, with(config, set_stream))?;
    catalogue.register(MOTION_SET, with(config, set_motion))
}

async fn devices(this: Config, order: Order<After>) -> Result<Done, ApiError> {
    let server: ServerId = order.id()?;
    let (db, world) = (this.db()?, this.world().await?);
    let (_, part) = world
        .home(Kind::Server, server.as_str())
        .ok_or_else(|| gone(Kind::Server, server.as_str()))?;
    let after = match &order.inputs.after {
        None => None,
        Some(id) => {
            let last = part.devices.get(id.as_str());
            Some(last.ok_or_else(|| gone(Kind::Device, id.as_str()))?)
        }
    };
    let after = after.map(|last| (&last.name, &last.id));
    let page = db.devices(&server, after).await;
    let page = page.map_err(|why| query_error(&why))?;
    let states = States::read(&db, &server).await?;
    let rows: Vec<_> = page
        .iter()
        .map(|device| Row {
            kind: Kind::Device,
            thing: device,
            state: states.device(part, device),
            notices: Some(&device.seen.notices),
        })
        .collect();
    Done::giving(&rows)
}

async fn sensors(this: Config, order: Order<NoInputs>) -> Result<Done, ApiError> {
    let id: DeviceId = order.id()?;
    let world = this.world().await?;
    let (server, part) = home(
        world.home(Kind::Device, id.as_str()),
        Kind::Device,
        id.as_str(),
    )?;
    let states = States::read(&this.db()?, &server.id).await?;
    let device = part.devices.get(id.as_str());
    let sensors = device.map(|device| part.sensors_of(device));
    let rows: Vec<_> = sensors
        .unwrap_or_default()
        .into_iter()
        .map(|sensor| Row {
            kind: Kind::Sensor,
            thing: sensor,
            state: states.sensor(part, sensor),
            notices: None,
        })
        .collect();
    Done::giving(&rows)
}

async fn show(this: Config, order: Order<NoInputs>) -> Result<Done, ApiError> {
    let id: SensorId = order.id()?;
    let world = this.world().await?;
    let (server, part) = home(
        world.home(Kind::Sensor, id.as_str()),
        Kind::Sensor,
        id.as_str(),
    )?;
    let missing = || gone(Kind::Sensor, id.as_str());
    let sensor = part.sensors.get(id.as_str()).ok_or_else(missing)?;
    let device = part
        .devices
        .get(sensor.device.as_str())
        .ok_or_else(missing)?;
    let db = this.db()?;
    let states = States::read(&db, &server.id).await?;
    let rules = db.rules().await.map_err(|why| query_error(&why))?;
    let streams = part.streams_of(sensor);
    let shown: Vec<_> = streams
        .iter()
        .map(|stream| {
            json!({
                "stream": stream,
                "transport": settings::transport(device, stream.id.as_str()),
                "uses": uses(sensor, stream, &streams),
                "state": states.of(Kind::Stream, stream.id.as_str()),
            })
        })
        .collect();
    let reaching = rules.iter().filter(|rule| rule.reaches(&sensor.id));
    let does: Vec<_> = reaching
        .map(|rule| does(rule, part, sensor, &streams))
        .collect();
    Done::giving(&json!({
        "sensor": sensor,
        "device": device,
        "server": { "id": server.id, "name": server.name },
        "state": states.sensor(part, sensor),
        "device_state": states.of(Kind::Device, device.id.as_str()),
        "notices": device.seen.notices,
        "sensitivity": settings::sensitivity(device, sensor.id.as_str()),
        "threshold": settings::threshold(device, sensor.id.as_str()),
        "streams": shown,
        "does": does,
    }))
}

/// What a stream serves now. Which one is recorded is said by the rules.
fn uses(sensor: &Sensor, stream: &Stream, streams: &[Stream]) -> Vec<StreamUse> {
    [StreamUse::Live, StreamUse::LiveSmall, StreamUse::Analysis]
        .into_iter()
        .filter(|wanted| {
            let serves = serving(*wanted, sensor.uses.of(*wanted), streams);
            serves.is_some_and(|one| one.id == stream.id)
        })
        .collect()
}

fn does<'a>(rule: &'a Rule, part: &'a Part, sensor: &Sensor, streams: &[Stream]) -> Does<'a> {
    let wanted = match rule.record.stream {
        RecordedStream::Large => StreamUse::Recording,
        RecordedStream::Small => StreamUse::LiveSmall,
    };
    let named = rule.record.storage.as_ref();
    let by_name = named.and_then(|name| part.storages.values().find(|one| one.name == *name));
    let chosen = match &sensor.storage {
        Choice::This(id) => part.storages.get(id.as_str()),
        Choice::Automatic => None,
    };
    let usual = || part.storages.values().find(|one| one.is_default);
    let storage = by_name.or(chosen).or_else(usual);
    Does {
        rule,
        stream: serving(wanted, sensor.uses.of(wanted), streams).map(|one| one.id.clone()),
        storage: storage.map(|one| one.id.as_str()),
        storage_name: storage.map(|one| one.name.as_str()),
        is_other_storage: named.is_some() && by_name.is_none(),
        days: rule.record.days.or(storage.map(|one| one.keep.days)),
    }
}

async fn set_motion(this: Config, order: Order<SetMotion>) -> Result<Done, ApiError> {
    let id: SensorId = order.id()?;
    let SetMotion {
        sensitivity,
        threshold,
    } = *order.inputs;
    if sensitivity.is_none() && threshold.is_none() {
        return Err(ApiError::new(
            "motion.nothing_given",
            "The motion settings were not changed, because no new value was given: enter the \
             sensitivity, the threshold or both.",
        ));
    }
    let world = this.world().await?;
    let part = home(
        world.home(Kind::Sensor, id.as_str()),
        Kind::Sensor,
        id.as_str(),
    )?
    .1;
    let device = device_of(part, id.as_str())?;
    let sensor = id.clone();
    let edited = this.edit(device, order.trial, Password::Keep, move |tree| {
        if let Some(number) = sensitivity {
            settings::set_sensitivity(&mut tree.device, sensor.as_str(), number);
        }
        if let Some(number) = threshold {
            settings::set_threshold(&mut tree.device, sensor.as_str(), number);
        }
        Ok(())
    });
    let (before, after) = edited.await?;
    let shown = |device| {
        json!({
            "sensitivity": settings::sensitivity(device, id.as_str()),
            "threshold": settings::threshold(device, id.as_str()),
        })
    };
    Ok(Done::nothing().changed(shown(&before.device), shown(&after.device)))
}

fn home<T>(found: Option<T>, kind: Kind, id: &str) -> Result<T, ApiError> {
    found.ok_or_else(|| gone(kind, id))
}

fn device_of(part: &Part, sensor: &str) -> Result<DeviceId, ApiError> {
    let sensor = home(part.sensors.get(sensor), Kind::Sensor, sensor)?;
    Ok(sensor.device.clone())
}

/// It was there when the rights were checked.
fn gone(kind: Kind, id: &str) -> ApiError {
    let kind = kind.as_str();
    let sentence = format!(
        "The {kind} with the id {id} is not there any more, because somebody removed it: load \
         the list again."
    );
    ApiError::new("thing.gone", sentence)
        .with("kind", kind)
        .with("id", id)
}
