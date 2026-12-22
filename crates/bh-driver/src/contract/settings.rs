//! Reading and changing the settings of a device, and stream profiles of our own.

use bh_media::{Codec, PictureSize};

use super::call::{Answer, Call};
use crate::fault::DriverError;

pub trait Settings: Send + Sync {
    /// `part` is a key of the description; `None` is the device itself.
    fn read<'a>(&'a self, call: Call<'a>, part: Option<&'a str>) -> Answer<'a, Vec<Setting>>;

    /// One result for each change, in the same order, whatever order the driver needs. Each value
    /// is compared with what the device offers before it is sent. The call fails as a whole only
    /// when the device could not be asked at all.
    fn change<'a>(
        &'a self,
        call: Call<'a>,
        part: Option<&'a str>,
        changes: &'a [(String, SettingValue)],
    ) -> Answer<'a, Vec<Changed>>;

    /// Makes a large and a small stream with a key frame each second. It never changes a
    /// profile it did not make.
    fn create_profiles<'a>(
        &'a self,
        call: Call<'a>,
        wanted: &'a WantedProfiles,
    ) -> Answer<'a, ProfilesMade>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    /// The same in all drivers when it means the same, such as `stream.gop`.
    pub key: String,
    /// Its variant is the type of the setting.
    pub value: SettingValue,
    pub allowed: Allowed,
    pub unit: Option<String>,
    /// Whether a change restarts the device or a stream.
    pub restarts: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    Switch(bool),
    Whole(i64),
    Decimal(f64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Allowed {
    /// Whatever the type allows, as far as the device says.
    Any,
    /// Both ends are included.
    Range {
        min: f64,
        max: f64,
        step: Option<f64>,
    },
    OneOf(Vec<SettingValue>),
}

/// `restarts`: what runs from this part has to be started anew. `false` also when the value was
/// the same before, because then nothing was sent.
#[derive(Debug, Clone, PartialEq)]
pub enum Changed {
    Done {
        restarts: bool,
    },
    /// The device took another value than it was asked to.
    DoneOther {
        asked: SettingValue,
        got: SettingValue,
        restarts: bool,
    },
    /// `Fault::SettingOutOfRange` names what the device offers, and nothing was sent.
    /// `Fault::SettingRefused` has the reason, of the device or ours.
    Failed(DriverError),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WantedProfiles {
    /// The key of the sensor.
    pub sensor: String,
    pub large: WantedStream,
    pub small: WantedStream,
}

/// `None` leaves the choice to the driver.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WantedStream {
    pub codec: Option<Codec>,
    pub size: Option<PictureSize>,
    pub rate: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilesMade {
    pub large: ProfileMade,
    pub small: ProfileMade,
}

/// `stream` is the key of the stream to use from now on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileMade {
    Created {
        stream: String,
    },
    /// One the device had before; `why` is `Fault::StreamProfileNotCreated`.
    Existing {
        stream: String,
        why: DriverError,
    },
}
