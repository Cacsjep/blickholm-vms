//! A large and a small stream of our own in a device that is new here.

use bh_driver::{
    Call, Connected, Description, DriverError, ProfileMade, WantedProfiles, WantedStream,
};
use bh_model::device::{Device, DeviceSeen};
use bh_model::error::ApiError;

use crate::config::World;

/// Whether nobody has signed in to it yet, as far as the configuration knows. Later a person may
/// have changed our streams, and making them again would undo that.
pub(super) fn is_new(world: &World, device: &Device) -> bool {
    let is_below = |sensor: &str| {
        let sensor = world.sensors.get(sensor);
        sensor.is_some_and(|sensor| sensor.device == device.id)
    };
    let mut streams = world.streams.values();
    device.seen == DeviceSeen::default() && !streams.any(|one| is_below(one.sensor.as_str()))
}

/// Makes them for each sensor. What comes back is why the camera's own are used instead: that
/// is worth a word, but the camera works.
pub(super) async fn make(
    call: Call<'_>,
    connected: &Connected,
    found: &Description,
) -> Vec<ApiError> {
    let mut notices = Vec::new();
    let Some(settings) = connected.device.settings() else {
        return notices;
    };
    let mut note = |why: &DriverError| {
        let why = why.api_error();
        if !notices.contains(&why) {
            bh_log::warn!("{}", why.error);
            notices.push(why);
        }
    };
    for sensor in &found.sensors {
        let wanted = WantedProfiles {
            sensor: sensor.key.clone(),
            large: WantedStream::default(),
            small: WantedStream::default(),
        };
        match settings.create_profiles(call, &wanted).await {
            Ok(made) => {
                for one in [&made.large, &made.small] {
                    if let ProfileMade::Existing { why, .. } = one {
                        note(why);
                    }
                }
            }
            Err(why) => note(&why),
        }
    }
    notices
}
