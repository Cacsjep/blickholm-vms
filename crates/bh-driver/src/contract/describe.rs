//! What a device is and has. `None` always means that the device does not say.
//!
//! Every part has a key that stays the same over restarts and updates of the device.

use std::time::Duration;

pub use bh_media::Function;
use bh_media::{Codec, PictureSize};
pub use bh_model::stream::StreamRole;

use crate::fault::Fault;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Description {
    pub maker: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    pub mac: Option<String>,
    pub sensors: Vec<Sensor>,
    pub microphones: Vec<Part>,
    pub speakers: Vec<Part>,
    pub inputs: Vec<Part>,
    pub outputs: Vec<Part>,
    pub metadata: Vec<Part>,
    pub missing: Vec<Missing>,
}

impl Description {
    /// What a newer firmware would add.
    pub fn needs_newer_firmware(&self) -> impl Iterator<Item = &Missing> {
        self.missing
            .iter()
            .filter(|missing| matches!(missing.why, Fault::FirmwareTooOld { .. }))
    }
}

/// `Default` is for the fields a driver has nothing to say about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Part {
    pub key: String,
    pub name: String,
    /// The key of the sensor it belongs to. `None`: to all of them, or the device does not say.
    pub sensor: Option<String>,
    /// Of a microphone or metadata: how it is sent now.
    pub codec: Option<Codec>,
    /// Of sound, in hertz.
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sensor {
    pub key: String,
    pub name: String,
    pub streams: Vec<StreamFacts>,
    pub ptz: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamFacts {
    pub key: String,
    pub name: String,
    pub codec: Option<Codec>,
    pub size: Option<PictureSize>,
    /// Pictures a second.
    pub rate: Option<f32>,
    /// Pictures from one key frame to the next.
    pub gop: Option<u32>,
    /// Of a profile we made: which of the two it is. `None`: it is the device's own, and is never
    /// changed.
    pub role: Option<StreamRole>,
}

/// A function the device lacks. `why` is `FunctionMissing`, `FirmwareTooOld`, `DeviceLicence`
/// or `AuthRightMissing`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub function: Function,
    pub why: Fault,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Health {
    pub uptime: Option<Duration>,
    pub sessions: Option<u32>,
    /// Degrees Celsius.
    pub temperature: Option<f32>,
    /// The state of the memory card in the device's words.
    pub card: Option<String>,
}
