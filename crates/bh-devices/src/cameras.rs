//! What a person sees and sets of the cameras: the rows of the tree, the view of one camera
//! with what it does and why, the wishes for its streams, and its sensitivity to motion.

use std::sync::Arc;

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Input, Kind, Runs, Target, Type};
use bh_model::choice::Choice;
use bh_model::device::{Device, Sensor};
use bh_model::error::ApiError;
use bh_model::id::{DeviceId, SensorId, ServerId, StreamId};
use bh_model::number::{Days, Pixels};
use bh_model::rule::{RecordedStream, Rule};
use bh_model::stream::{Codec, PictureSize, Profile, Stream, StreamUse, StreamWish, serving};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::config::{Config, Password};
use crate::query_error;
use crate::settings;
use crate::state::{State, States};
use crate::with;
use crate::world::Part;

const AUTOMATIC: &str = "automatic";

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

pub const STREAM_SET: Action = Action {
    name: "stream.set",
    sentence: "Changes what a stream of a camera should look like and how it travels. What is \
               not named stays.",
    inputs: &[
        Input::optional(
            "codec",
            Type::Choice(&[AUTOMATIC, "h264", "h265", "av1", "mjpeg"]),
            "The codec of the pictures.",
        ),
        Input::optional(
            "width",
            side(),
            "Only together with the height. 0: automatic.",
        ),
        Input::optional(
            "height",
            side(),
            "Only together with the width. 0: automatic.",
        ),
        Input::optional(
            "rate",
            Type::Decimal {
                least: 0.0,
                most: 120.0,
                step: 1.0,
                unit: "fps",
            },
            "Pictures a second. 0: automatic.",
        ),
        Input::optional(
            "kilobits",
            whole(0, 200_000, "kbit/s"),
            "The bit rate. 0: automatic.",
        ),
        Input::optional(
            "gop",
            whole(0, 1000, ""),
            "Pictures from one key frame to the next. 0: automatic.",
        ),
        Input::optional(
            "transport",
            Type::Choice(&[settings::TRANSPORT, "tcp", "http", "secure"]),
            "How the video travels from the camera.",
        ),
        Input::optional(
            "always_runs",
            Type::YesNo,
            "Whether it runs also while nobody needs it.",
        ),
    ],
    gives: Gives::Thing(Kind::Stream),
    right: Right::Configure,
    target: Target::Many(Kind::Stream),
    effect: Effect::Changes,
    runs: Runs::AtOnce,
};

pub const MOTION_SET: Action = Action {
    name: "motion.set",
    sentence: "Sets how little movement is enough for motion at a camera.",
    inputs: &[Input::needed(
        "sensitivity",
        whole(1, 100, ""),
        "With 100 the smallest stir counts, with 1 only the greatest.",
    )],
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

const fn side() -> Type {
    whole(0, 16_384, "px")
}

#[derive(Deserialize)]
struct After {
    after: Option<DeviceId>,
}

#[derive(Default, Deserialize)]
struct SetStream {
    codec: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    rate: Option<f32>,
    kilobits: Option<u32>,
    gop: Option<u32>,
    transport: Option<String>,
    always_runs: Option<bool>,
}

#[derive(Deserialize)]
struct SetMotion {
    sensitivity: i64,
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

async fn set_stream(this: Config, order: Order<SetStream>) -> Result<Done, ApiError> {
    let id: StreamId = order.id()?;
    let world = this.world().await?;
    let part = home(
        world.home(Kind::Stream, id.as_str()),
        Kind::Stream,
        id.as_str(),
    )?
    .1;
    let sensor = part.streams.get(id.as_str()).map(|one| one.sensor.as_str());
    let device = device_of(part, sensor.unwrap_or_default())?;
    let inputs = Arc::clone(&order.inputs);
    let wanted = id.clone();
    let edited = this.edit(device, order.trial, Password::Keep, move |tree| {
        let mut all = tree.streams.iter_mut();
        let stream = all.find(|one| one.id == wanted);
        let stream = stream.ok_or_else(|| gone(Kind::Stream, wanted.as_str()))?;
        let wish = wish(stream.wish, &inputs)?;
        let is_other = wish != stream.wish;
        stream.wish = wish;
        stream.check_wish().map_err(|broken| broken.api_error())?;
        if is_other && stream.profile == Profile::Camera {
            return Err(ApiError::new(
                "stream.not_ours",
                "The stream was not changed, because its profile was in the camera before and \
                 is never changed by this system: change it in the page of the camera itself.",
            ));
        }
        stream.always_runs = inputs.always_runs.unwrap_or(stream.always_runs);
        if let Some(way) = &inputs.transport {
            settings::set_transport(&mut tree.device, wanted.as_str(), way);
        }
        Ok(())
    });
    let (before, after) = edited.await?;
    let find = |streams: &[Stream]| streams.iter().find(|one| one.id == id).cloned();
    let shown = |device: &Device, stream: Option<Stream>| json!({ "stream": stream, "transport": settings::transport(device, id.as_str()) });
    let now = find(&after.streams);
    Ok(Done::giving(&now)?.changed(
        shown(&before.device, find(&before.streams)),
        shown(&after.device, now),
    ))
}

/// 0 and `automatic` take a wish back.
fn wish(mut wish: StreamWish, given: &SetStream) -> Result<StreamWish, ApiError> {
    if let Some(codec) = given.codec.as_deref() {
        wish.codec = match codec {
            "h264" => Some(Codec::H264),
            "h265" => Some(Codec::H265),
            "av1" => Some(Codec::Av1),
            "mjpeg" => Some(Codec::Mjpeg),
            _ => None,
        };
    }
    wish.size = match (given.width, given.height) {
        (None, None) => wish.size,
        (Some(0), Some(0)) => None,
        (Some(width), Some(height)) if width > 0 && height > 0 => {
            let side = |number| Pixels::new(number).map_err(|broken| broken.api_error());
            Some(PictureSize {
                width: side(width)?,
                height: side(height)?,
            })
        }
        _ => {
            return Err(ApiError::new(
                "stream.size_incomplete",
                "The stream was not changed, because a size needs both sides: enter width and \
                 height, or 0 for both.",
            ));
        }
    };
    let rate = given.rate.map(|rate| (rate > 0.0).then_some(rate));
    wish.rate = rate.unwrap_or(wish.rate);
    let kilobits = given.kilobits.map(|number| (number > 0).then_some(number));
    wish.kilobits = kilobits.unwrap_or(wish.kilobits);
    let gop = given.gop.map(|number| (number > 0).then_some(number));
    wish.gop = gop.unwrap_or(wish.gop);
    Ok(wish)
}

async fn set_motion(this: Config, order: Order<SetMotion>) -> Result<Done, ApiError> {
    let id: SensorId = order.id()?;
    let number = order.inputs.sensitivity;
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
        settings::set_sensitivity(&mut tree.device, sensor.as_str(), number);
        Ok(())
    });
    let (before, after) = edited.await?;
    let shown = |device| json!({ "sensitivity": settings::sensitivity(device, id.as_str()) });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_changes_only_what_is_named_and_can_be_taken_back() {
        let first = SetStream {
            codec: Some("h265".to_owned()),
            width: Some(1920),
            height: Some(1080),
            rate: Some(12.0),
            ..SetStream::default()
        };
        let wished = wish(StreamWish::default(), &first).unwrap();
        assert_eq!((wished.codec, wished.rate), (Some(Codec::H265), Some(12.0)));
        assert_eq!(wished.size.unwrap().height.get(), 1080);
        assert_eq!(wish(wished, &SetStream::default()).unwrap(), wished);
        let back = SetStream {
            codec: Some(AUTOMATIC.to_owned()),
            width: Some(0),
            height: Some(0),
            rate: Some(0.0),
            ..SetStream::default()
        };
        assert_eq!(wish(wished, &back).unwrap(), StreamWish::default());
        let half = SetStream {
            width: Some(640),
            ..SetStream::default()
        };
        let refusal = wish(wished, &half).unwrap_err();
        assert_eq!(refusal.code, "stream.size_incomplete");
    }
}
