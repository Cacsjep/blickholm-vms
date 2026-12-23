//! What is kept in the settings of a device and handed down with it:
//!
//! - `path`: the path of the RTSP address, for the driver `rtsp`;
//! - `transport`: by the id of a stream, the way its video travels: `udp`, `tcp`, `http` or
//!   `secure`. Without an entry it is [`TRANSPORT`];
//! - `sensitivity`: by the id of a sensor, 1 to 100, for its activity detector. Without an entry
//!   it is [`SENSITIVITY`];
//! - `threshold`: by the id of a sensor, 1 to 100, the value from which on it is motion. Without
//!   an entry it is [`THRESHOLD`];
//! - `retry`: a number that is another one each time somebody asks for a new attempt. It says
//!   nothing about the device: its recording server only watches it for a change.

use std::collections::BTreeMap;

use bh_model::action::Value;
use bh_model::device::{Device, DeviceTree};

pub(crate) const PATH: &str = "path";
pub(crate) const TRANSPORT: &str = "udp";
/// The same as `bh-pipeline` begins with.
pub(crate) const SENSITIVITY: i64 = 50;
pub(crate) const THRESHOLD: i64 = 50;

const RETRY: &str = "retry";
const OF_STREAMS: &str = "transport";
const OF_SENSITIVITY: &str = "sensitivity";
const OF_THRESHOLD: &str = "threshold";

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
    number(device, OF_SENSITIVITY, sensor).unwrap_or(SENSITIVITY)
}

pub(crate) fn set_sensitivity(device: &mut Device, sensor: &str, number: i64) {
    set(device, OF_SENSITIVITY, sensor, Value::Whole(number));
}

pub(crate) fn threshold(device: &Device, sensor: &str) -> i64 {
    number(device, OF_THRESHOLD, sensor).unwrap_or(THRESHOLD)
}

pub(crate) fn set_threshold(device: &mut Device, sensor: &str, number: i64) {
    set(device, OF_THRESHOLD, sensor, Value::Whole(number));
}

fn number(device: &Device, name: &str, id: &str) -> Option<i64> {
    match of(device, name, id) {
        Some(Value::Whole(number)) => Some(*number),
        _ => None,
    }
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
    for name in [OF_SENSITIVITY, OF_THRESHOLD] {
        if let Some(Value::Object(all)) = device.settings.get_mut(name) {
            all.retain(|id, _| sensors.iter().any(|one| one.id.as_str() == id));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    #[test]
    fn the_two_numbers_of_motion_are_apart_and_go_with_their_sensor() {
        let device = json!({
            "id": ID, "server": ID, "name": "Camera", "driver": "onvif",
            "address": "192.0.2.20", "port": null, "login": null, "is_on": true
        });
        let mut device: Device = serde_json::from_value(device).unwrap();
        let both = |device: &Device| (sensitivity(device, ID), threshold(device, ID));
        assert_eq!(both(&device), (SENSITIVITY, THRESHOLD));
        set_threshold(&mut device, ID, 30);
        assert_eq!(both(&device), (SENSITIVITY, 30));
        set_sensitivity(&mut device, ID, 80);
        assert_eq!(both(&device), (80, 30));

        let mut tree = DeviceTree {
            device,
            sensors: Vec::new(),
            streams: Vec::new(),
        };
        prune(&mut tree);
        assert_eq!(both(&tree.device), (SENSITIVITY, THRESHOLD));
    }
}
