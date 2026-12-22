//! What is kept in the settings of a device and handed down with it:
//!
//! - `path`: the path of the RTSP address, for the driver `rtsp`;
//! - `transport`: by the id of a stream, the way its video travels: `udp`, `tcp`, `http` or
//!   `secure`. Without an entry it is [`TRANSPORT`];
//! - `sensitivity`: by the id of a sensor, 1 to 100, for its activity detector. Without an entry
//!   it is [`SENSITIVITY`];
//! - `retry`: a number that is another one each time somebody asks for a new attempt. It says
//!   nothing about the device: its recording server only watches it for a change.

use std::collections::BTreeMap;

use bh_model::action::Value;
use bh_model::device::{Device, DeviceTree};

pub(crate) const PATH: &str = "path";
pub(crate) const TRANSPORT: &str = "udp";
/// The same as `bh-pipeline` begins with.
pub(crate) const SENSITIVITY: i64 = 50;

const RETRY: &str = "retry";
const OF_STREAMS: &str = "transport";
const OF_SENSORS: &str = "sensitivity";

fn of<'a>(device: &'a Device, name: &str, id: &str) -> Option<&'a Value> {
    match device.settings.get(name) {
        Some(Value::Object(all)) => all.get(id),
        _ => None,
    }
}

fn set(device: &mut Device, name: &str, id: &str, value: Value) {
    let entry = device
        .settings
        .entry(name.to_owned())
        .or_insert(Value::Null);
    if let Value::Object(all) = entry {
        all.insert(id.to_owned(), value);
    } else {
        *entry = Value::Object(BTreeMap::from([(id.to_owned(), value)]));
    }
}

pub(crate) fn transport<'a>(device: &'a Device, stream: &str) -> &'a str {
    match of(device, OF_STREAMS, stream) {
        Some(Value::Text(way)) => way,
        _ => TRANSPORT,
    }
}

pub(crate) fn set_transport(device: &mut Device, stream: &str, way: &str) {
    set(device, OF_STREAMS, stream, Value::Text(way.to_owned()));
}

pub(crate) fn sensitivity(device: &Device, sensor: &str) -> i64 {
    match of(device, OF_SENSORS, sensor) {
        Some(Value::Whole(number)) => *number,
        _ => SENSITIVITY,
    }
}

pub(crate) fn set_sensitivity(device: &mut Device, sensor: &str, number: i64) {
    set(device, OF_SENSORS, sensor, Value::Whole(number));
}

/// How often a new attempt was asked for.
pub(crate) fn retry(device: &Device) -> i64 {
    match device.settings.get(RETRY) {
        Some(Value::Whole(number)) => *number,
        _ => 0,
    }
}

pub(crate) fn raise_retry(device: &mut Device) {
    let next = Value::Whole(retry(device).wrapping_add(1));
    device.settings.insert(RETRY.to_owned(), next);
}

/// Takes out what was set for streams and sensors that are gone.
pub(crate) fn prune(tree: &mut DeviceTree) {
    let DeviceTree {
        device,
        sensors,
        streams,
    } = tree;
    if let Some(Value::Object(all)) = device.settings.get_mut(OF_STREAMS) {
        all.retain(|id, _| streams.iter().any(|one| one.id.as_str() == id));
    }
    if let Some(Value::Object(all)) = device.settings.get_mut(OF_SENSORS) {
        all.retain(|id, _| sensors.iter().any(|one| one.id.as_str() == id));
    }
}
