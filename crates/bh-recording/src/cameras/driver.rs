//! Which driver a device has: the one place that names the driver crates.

use std::sync::Arc;

use bh_driver::Driver;
use bh_driver_onvif::OnvifDriver;
use bh_driver_rtsp::RtspDriver;
use bh_model::action::Value;
use bh_model::device::Device;
use bh_model::error::ApiError;

use super::setup::{is_through_http, is_through_tls, text};

const HTTP_PORT: u16 = 80;
/// Of encrypted RTSP.
const TLS_PORT: u16 = 322;

/// Gives the driver for a device. A test has one of its own.
pub(crate) type Drivers = Arc<dyn Fn(&Device) -> Result<Box<dyn Driver>, ApiError> + Send + Sync>;

pub(crate) fn driver(device: &Device) -> Result<Box<dyn Driver>, ApiError> {
    match device.driver.as_str() {
        "onvif" => Ok(Box::new(OnvifDriver)),
        "rtsp" => {
            let path = text(device.settings.get("path")).unwrap_or("/").to_owned();
            let driver = RtspDriver::new(std::slice::from_ref(&path)).map_err(|why| {
                let sentence = format!(
                    "The path {path:?} of the camera's stream cannot be used ({why}): enter it \
                     as the manual of the camera gives it, such as /live/main."
                );
                ApiError::new("camera.bad_path", sentence)
                    .with("path", &path)
                    .with("reason", why.to_string())
            })?;
            Ok(if is_through_tls(device) {
                let port = device.port.map_or(TLS_PORT, std::num::NonZeroU16::get);
                Box::new(driver.through_tls(port))
            } else if is_through_http(device) {
                let port = device.port.map_or(HTTP_PORT, std::num::NonZeroU16::get);
                Box::new(driver.through_http(port))
            } else {
                Box::new(driver)
            })
        }
        other => {
            let sentence = format!(
                "This recording server has no driver {other:?}, probably because it is older \
                 than the management server: update it, or choose ONVIF or RTSP for the device."
            );
            Err(ApiError::new("camera.no_driver", sentence).with("driver", other))
        }
    }
}

/// One of each kind, for what is asked before there is a device.
pub(crate) fn all_drivers() -> Vec<Arc<dyn Driver>> {
    let rtsp = RtspDriver::new(&["/".to_owned()]).ok();
    let rtsp = rtsp.map(|driver| Arc::new(driver) as Arc<dyn Driver>);
    let onvif: Arc<dyn Driver> = Arc::new(OnvifDriver);
    [onvif].into_iter().chain(rtsp).collect()
}

/// What a driver needs of the settings beside address, port and login.
pub(super) fn path(device: &Device) -> Option<Value> {
    device.settings.get("path").cloned()
}
