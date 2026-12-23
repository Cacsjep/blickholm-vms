//! What goes between a recording server and its management server, without the connection itself:
//! the forms in which both sides speak, the configuration by its revision (`world`), the file it
//! is kept in for a start without the management server (`kept`), and the reports that still have
//! to be sent (`outbox`). It may use the crates below it, `serde`, `serde_json` and `tokio`, and
//! opens no connection: the recording server does that. [`testing`] is for the tests only.

mod hex;
mod kept;
mod outbox;
pub mod testing;
mod world;

use std::num::NonZeroU16;

use bh_model::change::{Applied, ConfigChange};
use bh_model::device::DeviceSeen;
use bh_model::error::ApiError;
use bh_model::id::DeviceId;
use bh_model::name::DisplayName;
use bh_model::stream::{Profile, StreamKind, StreamOffer};
use bh_model::text::{DriverKey, Secret, StoragePath};
use serde::{Deserialize, Serialize};

pub use kept::Kept;
pub use outbox::Outbox;
pub use world::World;

/// The answer of `GET /api/server/config`.
#[derive(Deserialize)]
pub struct Handed {
    pub change: ConfigChange,
    /// Of the devices in `change.put`. One that is not here has no password.
    #[serde(default)]
    pub passwords: Vec<DevicePassword>,
}

#[derive(Deserialize)]
pub struct DevicePassword {
    pub device: DeviceId,
    pub password: Secret,
}

/// The body of `POST /api/server/report`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub applied: Vec<Applied>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<Seen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub storages: Vec<FoundStorage>,
}

/// What the driver found at a device.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Seen {
    pub device: DeviceId,
    pub facts: DeviceSeen,
    pub sensors: Vec<SeenSensor>,
    /// What a person should know although the device works.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<ApiError>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SeenSensor {
    /// From 1.
    pub number: NonZeroU16,
    pub key: DriverKey,
    pub name: Option<DisplayName>,
    pub streams: Vec<SeenStream>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SeenStream {
    pub key: DriverKey,
    pub name: DisplayName,
    pub kind: StreamKind,
    pub profile: Profile,
    pub offer: StreamOffer,
}

/// A storage this server made itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundStorage {
    pub name: DisplayName,
    pub path: StoragePath,
}
