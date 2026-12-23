//! Devices with their sensors and streams. They are written and read as a whole, each in one
//! statement.

mod sql;

use bh_model::device::{Device, DeviceSeen, DeviceTree};
use bh_model::id::{DeviceId, ServerId, StreamId};
use bh_model::name::DisplayName;
use bh_model::stream::StreamOffer;

use crate::connect::{Db, bytes, text};
use crate::error::DbError;
use crate::json;

pub(crate) use sql::{device_json, sensor_json, stream_json};

/// How many devices one page holds.
pub const DEVICE_PAGE: usize = 200;

/// What becomes of the stored password of a device.
///
/// The database takes the bytes as they are and never sees the password: the caller encrypts it
/// with a key that is a file of the management server. The bytes have to hold all that is needed
/// to open them again, such as a nonce and a mark for the key, and should be bound to the id of
/// the device, so that they are worthless in another row.
#[derive(Clone, Copy)]
pub enum SealedPassword<'a> {
    /// The one that is stored, if there is one.
    Keep,
    /// The device has no password.
    Clear,
    Set(&'a [u8]),
}

impl Db {
    /// One page of the devices of a server, ordered by name and id, without what lies below
    /// them. `after` is the last one of the page before.
    pub async fn devices(
        &self,
        server: &ServerId,
        after: Option<(&DisplayName, &DeviceId)>,
    ) -> Result<Vec<Device>, DbError> {
        let (name, id) = after.map_or(("", ""), |(name, id)| (name.as_str(), id.as_str()));
        let limit = DEVICE_PAGE.to_string();
        let values: [&str; 4] = [server.as_str(), name, id, &limit];
        let rows = self.rows(sql::PAGE, &values).await?;
        rows.iter()
            .map(|row| json::read("the device", text(row, 0)?))
            .collect()
    }

    pub async fn device(&self, id: &DeviceId) -> Result<Option<DeviceTree>, DbError> {
        let rows = self.rows(sql::TREE, &[id.as_str()]).await?;
        rows.first()
            .map(|row| {
                let part = |at: usize| text(row, at);
                Ok(DeviceTree {
                    device: json::read("the device", part(0)?)?,
                    sensors: json::read("the sensors of a device", part(1)?)?,
                    streams: json::read("the streams of a device", part(2)?)?,
                })
            })
            .transpose()
    }

    /// The encrypted password as it was stored.
    pub async fn device_password(&self, id: &DeviceId) -> Result<Option<Vec<u8>>, DbError> {
        let rows = self.rows(sql::PASSWORD, &[id.as_str()]).await?;
        rows.first()
            .map(|row| bytes(row, 0))
            .transpose()
            .map(Option::flatten)
    }

    /// Adds the device with everything below it, or makes the stored one like this: what is not
    /// in `tree` is removed. When it moves to another server it is gone for the old one, and a
    /// camera that had chosen a storage there uses the default of the new one.
    ///
    /// What was seen at a device and its streams is taken from `tree` only for new ones;
    /// afterwards [`Db::save_seen`] writes it, so that an edit never brings back old facts.
    pub async fn save_device(
        &self,
        tree: &DeviceTree,
        password: SealedPassword<'_>,
    ) -> Result<(), DbError> {
        tree.check().map_err(|error| {
            DbError::bad_value("the device", tree.device.id.as_str(), &error.to_string())
        })?;
        let (what, sealed) = match password {
            SealedPassword::Keep => ("keep", String::new()),
            SealedPassword::Clear => ("clear", String::new()),
            SealedPassword::Set(sealed) => ("set", hex(sealed)),
        };
        let device = json::write(&tree.device)?;
        let sensors = json::write(&tree.sensors)?;
        let streams = json::write(&tree.streams)?;
        let values: [&str; 5] = [&device, &sensors, &streams, what, &sealed];
        self.raising(sql::SAVE, &values).await.map(drop)
    }

    /// Stores what the recording server found at the device and at these of its streams.
    /// Nothing is written and no revision raised when it is known already.
    pub async fn save_seen(
        &self,
        id: &DeviceId,
        seen: &DeviceSeen,
        offers: &[(StreamId, StreamOffer)],
    ) -> Result<(), DbError> {
        let (seen, offers) = (json::write(seen)?, json::write(&offers)?);
        let values: [&str; 3] = [id.as_str(), &seen, &offers];
        self.raising(sql::SAVE_SEEN, &values).await.map(drop)
    }

    /// Removes the device with everything below it. Whether there was one to remove.
    pub async fn remove_device(&self, id: &DeviceId) -> Result<bool, DbError> {
        self.removing(sql::REMOVE, id.as_str()).await
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_become_two_digits_each() {
        assert_eq!(hex(&[0, 10, 255]), "000aff");
    }
}
