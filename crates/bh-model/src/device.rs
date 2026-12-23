//! A device (the box in the network) and its sensors (one picture source each; the page calls it
//! a camera). What a person wants stands apart from what was seen at the device.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::num::NonZeroU16;

use serde::{Deserialize, Serialize};

use crate::action::Value;
use crate::choice::Choice;
use crate::error::{ApiError, ModelError};
use crate::fingerprint::Fingerprint;
use crate::id::{DeviceId, SensorId, ServerId, StorageId, StreamId};
use crate::name::DisplayName;
use crate::stream::{Stream, StreamKind, StreamUse};
use crate::text::{DeviceText, DriverKey, LoginName, Word};

const MAX_SENSORS: usize = 256;
const MAX_STREAMS: usize = 1024;

/// The password is not here, so nothing that shows a device can show it: whoever sets it sends a
/// [`crate::text::Secret`], and the database keeps it encrypted beside the device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: DeviceId,
    /// Its home server. The site is that of the server and is not repeated here.
    pub server: ServerId,
    pub name: DisplayName,
    /// The id of the driver, a text so that a new driver does not change this crate.
    pub driver: Word,
    /// The driver's own settings, as the driver describes them. No secret belongs in here.
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    pub address: Ipv4Addr,
    /// `None`: the usual ports of the driver.
    pub port: Option<NonZeroU16>,
    /// `None` for a device without a login.
    pub login: Option<LoginName>,
    pub is_on: bool,
    #[serde(default)]
    pub seen: DeviceSeen,
}

/// What the recording server found at the device. A person changes none of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceSeen {
    pub maker: Option<DeviceText>,
    pub model: Option<DeviceText>,
    pub firmware: Option<DeviceText>,
    pub serial: Option<DeviceText>,
    /// Its hardware address.
    pub mac: Option<DeviceText>,
    /// The certificate it showed. Another one is accepted only after a person confirmed it.
    pub certificate: Option<Fingerprint>,
    /// How it was signed in to. A weaker way is taken only after a person confirmed it.
    pub way: Option<SignInWay>,
    pub open: Unprotected,
    /// What did not stop the device but the technician should know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<ApiError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInWay {
    pub encrypted: bool,
    pub method: SignInMethod,
}

/// The names a driver uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInMethod {
    None,
    Basic,
    OnvifToken,
    Digest,
}

/// What anybody in the network could read. Each is a mark in the lists, and stops nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unprotected {
    pub password: bool,
    pub control: bool,
    pub video: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sensor {
    pub id: SensorId,
    pub device: DeviceId,
    /// Its number at the device, from 1.
    pub number: NonZeroU16,
    pub key: DriverKey,
    pub name: DisplayName,
    pub is_on: bool,
    /// Automatic is the default storage of the home server.
    pub storage: Choice<StorageId>,
    #[serde(default)]
    pub uses: SensorUses,
}

/// Which stream serves which use. Recording is not here: that is said by the rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SensorUses {
    pub live: Choice<StreamId>,
    pub live_small: Choice<StreamId>,
    pub analysis: Choice<StreamId>,
}

impl SensorUses {
    pub fn of(&self, wanted: StreamUse) -> &Choice<StreamId> {
        match wanted {
            StreamUse::Recording => &Choice::Automatic,
            StreamUse::Live => &self.live,
            StreamUse::LiveSmall => &self.live_small,
            StreamUse::Analysis => &self.analysis,
        }
    }
}

/// A device with everything below it. It is stored and read as a whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceTree {
    pub device: Device,
    pub sensors: Vec<Sensor>,
    pub streams: Vec<Stream>,
}

impl DeviceTree {
    /// Whether every part lies below this device, a use names a video stream of its own sensor,
    /// and only video has wishes.
    pub fn check(&self) -> Result<(), ModelError> {
        let has_stream = |sensor: &Sensor, choice: &Choice<StreamId>| match choice {
            Choice::Automatic => true,
            Choice::This(id) => self.streams.iter().any(|stream| {
                stream.id == *id && stream.sensor == sensor.id && stream.kind == StreamKind::Video
            }),
        };
        let sensors_fit = self.sensors.iter().all(|sensor| {
            let uses = &sensor.uses;
            sensor.device == self.device.id
                && [&uses.live, &uses.live_small, &uses.analysis]
                    .into_iter()
                    .all(|choice| has_stream(sensor, choice))
        });
        let streams_fit = self
            .streams
            .iter()
            .all(|stream| self.sensors.iter().any(|one| one.id == stream.sensor));
        let is_small = self.sensors.len() <= MAX_SENSORS && self.streams.len() <= MAX_STREAMS;
        // The size first: the other two compare every part with every other.
        if is_small && sensors_fit && streams_fit {
            self.streams.iter().try_for_each(Stream::check_wish)
        } else {
            Err(ModelError::BadDeviceParts)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::tests::stream;

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    fn sensor() -> Sensor {
        Sensor {
            id: SensorId::parse(ID).unwrap(),
            device: DeviceId::parse(ID).unwrap(),
            number: NonZeroU16::MIN,
            key: DriverKey::parse("video_1").unwrap(),
            name: DisplayName::parse("Gate").unwrap(),
            is_on: true,
            storage: Choice::Automatic,
            uses: SensorUses::default(),
        }
    }

    fn tree() -> DeviceTree {
        DeviceTree {
            device: Device {
                id: DeviceId::parse(ID).unwrap(),
                server: ServerId::parse(ID).unwrap(),
                name: DisplayName::parse("Gate").unwrap(),
                driver: Word::parse("onvif").unwrap(),
                settings: BTreeMap::from([("transport".to_owned(), Value::Text("tcp".into()))]),
                address: Ipv4Addr::new(192, 0, 2, 20),
                port: None,
                login: Some(LoginName::parse("vms").unwrap()),
                is_on: true,
                seen: DeviceSeen::default(),
            },
            sensors: vec![sensor()],
            streams: vec![stream(1, None), stream(2, None)],
        }
    }

    #[test]
    fn a_tree_goes_through_json() {
        let json = serde_json::to_string(&tree()).unwrap();
        assert!(
            json.contains(r#""address":"192.0.2.20","port":null"#),
            "{json}"
        );
        assert!(json.contains(r#""storage":null"#), "{json}");
        assert_eq!(serde_json::from_str::<DeviceTree>(&json).unwrap(), tree());
        for (from, to) in [
            ("192.0.2.20", "vms.example"),
            ("\"port\":null", "\"port\":0"),
        ] {
            let broken = json.replace(from, to);
            assert!(serde_json::from_str::<DeviceTree>(&broken).is_err(), "{to}");
        }
    }

    #[test]
    fn the_parts_have_to_belong_together() {
        assert_eq!(tree().check(), Ok(()));
        let mut chosen = tree();
        chosen.sensors[0].uses.live = Choice::This(chosen.streams[1].id.clone());
        assert_eq!(chosen.check(), Ok(()));

        let mut no_sensor = tree();
        no_sensor.sensors.clear();
        let mut lost_use = chosen.clone();
        lost_use.streams.pop();
        let mut other_device = tree();
        other_device.sensors[0].device =
            DeviceId::parse("7c9e6679-7425-40de-944b-e07fc1f90ae7").unwrap();
        let mut too_many = tree();
        too_many.sensors = vec![sensor(); MAX_SENSORS + 1];
        let mut sound_shown = chosen.clone();
        sound_shown.streams[1].kind = StreamKind::Sound;
        for tree in [no_sensor, lost_use, other_device, too_many, sound_shown] {
            assert_eq!(tree.check(), Err(ModelError::BadDeviceParts));
        }

        let mut wished = tree();
        wished.streams[1].wish.gop = Some(10);
        assert_eq!(wished.check(), Ok(()));
        wished.streams[1].kind = StreamKind::Sound;
        assert_eq!(wished.check(), Err(ModelError::WishNotVideo));
    }
}
