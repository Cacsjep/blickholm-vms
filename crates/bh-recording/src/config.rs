//! The part of the configuration that is for this server: `supply` asks the management server
//! for it, `world` holds it, `kept` keeps it in a file for a start without the management server,
//! and `outbox` tells the management server what became of each thing. Here are the forms in
//! which both sides speak.

mod kept;
mod outbox;
mod supply;
mod world;

use std::num::NonZeroU16;

use bh_model::change::{Applied, ConfigChange};
use bh_model::device::DeviceSeen;
use bh_model::error::ApiError;
use bh_model::id::DeviceId;
use bh_model::name::DisplayName;
use bh_model::stream::{Profile, StreamOffer};
use bh_model::text::{DriverKey, Secret, StoragePath};
use bh_node::{Node, Service};
use serde::{Deserialize, Serialize};

use crate::cameras::Cameras;
use crate::management::Belonging;

pub(crate) use outbox::Outbox;
pub(crate) use world::World;

pub(crate) fn add(node: &Node, belonging: &Belonging, cameras: &Cameras, service: &mut Service) {
    let supply = supply::Supply::new(node, belonging, cameras);
    service.work("configuration", supply.run());
    let sending = outbox::send(
        node.clone(),
        belonging.clone(),
        cameras.outbox().clone(),
        outbox::PAUSE,
    );
    service.work("reports", sending);
}

/// The answer of `GET /api/server/config`.
#[derive(Deserialize)]
pub(crate) struct Handed {
    pub(crate) change: ConfigChange,
    /// Of the devices in `change.put`. One that is not here has no password.
    #[serde(default)]
    pub(crate) passwords: Vec<DevicePassword>,
}

#[derive(Deserialize)]
pub(crate) struct DevicePassword {
    pub(crate) device: DeviceId,
    pub(crate) password: Secret,
}

/// The body of `POST /api/server/report`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(crate) struct Report {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) applied: Vec<Applied>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) seen: Vec<Seen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) storages: Vec<FoundStorage>,
}

/// What the driver found at a device.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Seen {
    pub(crate) device: DeviceId,
    pub(crate) facts: DeviceSeen,
    pub(crate) sensors: Vec<SeenSensor>,
    /// What a person should know although the device works.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) notices: Vec<ApiError>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct SeenSensor {
    /// From 1.
    pub(crate) number: NonZeroU16,
    pub(crate) key: DriverKey,
    pub(crate) name: Option<DisplayName>,
    pub(crate) streams: Vec<SeenStream>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct SeenStream {
    pub(crate) key: DriverKey,
    pub(crate) name: DisplayName,
    pub(crate) profile: Profile,
    pub(crate) offer: StreamOffer,
}

/// A storage this server made itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct FoundStorage {
    pub(crate) name: DisplayName,
    pub(crate) path: StoragePath,
}
