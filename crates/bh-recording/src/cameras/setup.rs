//! What the pipeline is told of a camera: plain functions over the configuration.

use std::sync::Arc;

use bh_driver::Transport;
use bh_model::action::Value;
use bh_model::choice::Choice;
use bh_model::device::{Device, Sensor};
use bh_model::error::ApiError;
use bh_model::id::StorageId;
use bh_model::rule::Rule;
use bh_model::stream::{Stream, StreamKind, StreamUse, serving};
use bh_pipeline::{CameraSetup, Sensitivity, StreamSetup, Threshold, Uses};

use super::{Connection, parts};
use crate::config::World;

/// Until the management server has given the first storage its id: with it there is live video
/// and nothing is recorded.
const NO_STORAGE: &str = "00000000-0000-0000-0000-000000000000";

pub(super) fn setup(
    world: &World,
    device: &Device,
    sensor: &Sensor,
    connection: &Connection,
    rules: &Arc<[Rule]>,
) -> Result<CameraSetup, ApiError> {
    let streams = world.streams_of(sensor);
    let of = |wanted, choice: &Choice<_>| {
        serving(wanted, choice, &streams)
            // The chosen stream is gone.
            .or_else(|| serving(wanted, &Choice::Automatic, &streams))
            .ok_or_else(|| no_stream(sensor))
    };
    let large = of(StreamUse::Recording, &Choice::Automatic)?;
    let small = of(StreamUse::LiveSmall, &Choice::Automatic)?;
    let live = of(StreamUse::Live, &sensor.uses.live)?;
    let live_small = of(StreamUse::LiveSmall, &sensor.uses.live_small)?;
    let analysis = of(StreamUse::Analysis, &sensor.uses.analysis)?;
    let storage = match storage(world, sensor) {
        Some(storage) => storage,
        None => StorageId::parse(NO_STORAGE).map_err(|broken| broken.api_error())?,
    };
    Ok(CameraSetup {
        // Whoever has the device has the camera, also after a start without the management server.
        server: device.server.clone(),
        sensor: sensor.id.clone(),
        device: connection.device.clone(),
        at: connection.at.clone(),
        transports: transports(device, large),
        uses: Uses {
            large: large.id.clone(),
            small: small.id.clone(),
            live: live.id.clone(),
            live_small: live_small.id.clone(),
            analysis: analysis.id.clone(),
        },
        streams: streams
            .iter()
            .filter(|stream| stream.kind == StreamKind::Video)
            .map(|stream| StreamSetup {
                id: stream.id.clone(),
                key: stream.key.as_str().to_owned(),
                always_runs: stream.always_runs,
                codec: stream.offer.codec,
            })
            .collect(),
        parts: parts::setups(rules, sensor, &streams),
        rules: rules.clone(),
        storage,
        sensitivity: of_motion(device, "sensitivity", sensor, Sensitivity::new)
            .unwrap_or(Sensitivity::USUAL),
        threshold: of_motion(device, "threshold", sensor, Threshold::new)
            .unwrap_or(Threshold::USUAL),
    })
}

/// The one that was chosen, else the default one, else any.
pub(super) fn storage(world: &World, sensor: &Sensor) -> Option<StorageId> {
    if let Choice::This(chosen) = &sensor.storage
        && world.storages.contains_key(chosen.as_str())
    {
        return Some(chosen.clone());
    }
    let all = || world.storages.values();
    let found = all().find(|one| one.is_default).or_else(|| all().next());
    found.map(|one| one.id.clone())
}

pub(super) fn text(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::Text(text)) => Some(text),
        _ => None,
    }
}

fn of_part<'a>(device: &'a Device, setting: &str, id: &str) -> Option<&'a Value> {
    match device.settings.get(setting) {
        Some(Value::Object(all)) => all.get(id),
        _ => None,
    }
}

/// The RTSP driver then signs in through HTTP, too, and all its streams come that way.
pub(super) fn is_through_http(device: &Device) -> bool {
    all_go(device, "http")
}

/// The same with encrypted RTSP. It goes before HTTP where the streams differ: what somebody
/// wants encrypted never goes openly.
pub(super) fn is_through_tls(device: &Device) -> bool {
    all_go(device, "secure")
}

fn all_go(device: &Device, asked: &str) -> bool {
    device.driver.as_str() == "rtsp"
        && matches!(
            device.settings.get("transport"),
            Some(Value::Object(all)) if all.values().any(|way| text(Some(way)) == Some(asked))
        )
}

/// The pipeline has one list for a camera, so the large stream decides. A way somebody chose
/// is not replaced by another one; the usual one is UDP, and TCP where that is blocked.
fn transports(device: &Device, large: &Stream) -> Vec<Transport> {
    if is_through_tls(device) {
        return vec![Transport::Tls, Transport::Https];
    }
    if is_through_http(device) {
        return vec![Transport::Http];
    }
    match text(of_part(device, "transport", large.id.as_str())) {
        Some("tcp") => vec![Transport::Tcp],
        Some("http") => vec![Transport::Http],
        Some("secure") => vec![Transport::Tls, Transport::Https],
        _ => vec![Transport::Udp, Transport::Tcp],
    }
}

/// A number of the motion detection of a camera; `None` when there is none, or a wrong one.
fn of_motion<T>(
    device: &Device,
    setting: &str,
    sensor: &Sensor,
    make: fn(u8) -> Option<T>,
) -> Option<T> {
    match of_part(device, setting, sensor.id.as_str()) {
        Some(Value::Whole(number)) => make(u8::try_from(*number).ok()?),
        _ => None,
    }
}

fn no_stream(sensor: &Sensor) -> ApiError {
    let name = sensor.name.as_str();
    let sentence = format!(
        "There is no video from {name}, because no stream of it is known: check in the camera \
         that it has a video stream, then switch the device off and on again here."
    );
    ApiError::new("camera.no_stream", sentence).with("name", name)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use bh_model::text::Word;

    use super::*;
    use crate::testing::{DEVICE, LARGE, SENSOR, handed, puts};

    fn world() -> World {
        let mut world = World::default();
        world.take(handed(1, true, puts()));
        world
    }

    #[test]
    fn the_settings_of_a_device_reach_its_parts() {
        let world = world();
        let (device, sensor) = (&world.devices[DEVICE], &world.sensors[SENSOR]);
        let large = &world.streams[LARGE];
        let usual = [Transport::Udp, Transport::Tcp];
        assert_eq!(transports(device, large), usual);
        let number = |device: &Device, setting: &str| {
            of_motion(device, setting, sensor, Threshold::new).map(Threshold::get)
        };
        assert_eq!(number(device, "sensitivity"), None);

        let mut device = device.clone();
        let of = |id: &str, value| Value::Object(BTreeMap::from([(id.to_owned(), value)]));
        let way = |way: &str| of(LARGE, Value::Text(way.into()));
        device.settings.insert("transport".into(), way("secure"));
        assert!(is_through_tls(&device) && !is_through_http(&device));
        let secure = [Transport::Tls, Transport::Https];
        assert_eq!(transports(&device, large), secure);
        let mut onvif = device.clone();
        onvif.driver = Word::parse("onvif").unwrap();
        assert!(!is_through_tls(&onvif));
        assert_eq!(transports(&onvif, large), secure);
        device.settings.insert("transport".into(), way("http"));
        assert!(is_through_http(&device) && !is_through_tls(&device));
        assert_eq!(transports(&device, large), [Transport::Http]);
        for (given, expected) in [(80, Some(80)), (0, None), (101, None), (-1, None)] {
            let value = of(SENSOR, Value::Whole(given));
            device.settings.insert("threshold".into(), value);
            assert_eq!(number(&device, "threshold"), expected, "{given}");
            assert_eq!(number(&device, "sensitivity"), None);
        }
    }

    #[test]
    fn a_camera_without_a_choice_records_to_the_default_storage() {
        let mut world = world();
        let mut sensor = world.sensors[SENSOR].clone();
        let default = world.storages.values().next().unwrap().id.clone();
        assert_eq!(storage(&world, &sensor), Some(default.clone()));
        sensor.storage = Choice::This(StorageId::parse(NO_STORAGE).unwrap());
        assert_eq!(storage(&world, &sensor), Some(default));
        world.storages.clear();
        assert_eq!(storage(&world, &sensor), None);
    }
}
