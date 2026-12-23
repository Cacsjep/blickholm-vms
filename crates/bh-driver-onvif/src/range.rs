//! Asks every address of a range whether an ONVIF device is there. Without a login: a camera
//! that asks for one has answered.

use std::net::Ipv4Addr;

use bh_driver::{Call, DriverError, Fault, Found, HowFound, Step};
use bh_onvif::{Camera, Target};
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout_at};

use crate::errors::is_sign_in;

const AT_ONCE: usize = 128;
/// Sixteen networks of 256 addresses.
const MAX_ADDRESSES: u32 = 4096;

/// Until every address was asked, or the limit of the call.
pub(crate) async fn range(
    call: Call<'_>,
    first: Ipv4Addr,
    last: Ipv4Addr,
    found: &(dyn Fn(Found) + Send + Sync),
) -> Result<(), DriverError> {
    let (first, last) = (u32::from(first), u32::from(last));
    let reason = match last.checked_sub(first) {
        None => Some("the first address is behind the last".to_owned()),
        Some(count) if count >= MAX_ADDRESSES => {
            Some(format!("more than {MAX_ADDRESSES} addresses at a time"))
        }
        Some(_) => None,
    };
    if reason.is_some() {
        let network = call.at.address.clone();
        let fault = Fault::DiscoverBlocked { network, reason };
        return Err(DriverError::new(fault, Step::Find, call.at));
    }
    let end = Instant::now() + call.limit;
    // Dropped with this call, it ends all that still ask.
    let mut asking = JoinSet::new();
    let mut addresses = (first..=last).map(Ipv4Addr::from);
    loop {
        while asking.len() < AT_ONCE
            && let Some(address) = addresses.next()
        {
            asking.spawn(ask(address));
        }
        match timeout_at(end, asking.join_next()).await {
            Ok(Some(answer)) => {
                if let Ok(Some(device)) = answer {
                    found(device);
                }
            }
            Ok(None) | Err(_) => return Ok(()),
        }
    }
}

async fn ask(address: Ipv4Addr) -> Option<Found> {
    let target = Target {
        host: address.to_string(),
        // One more look at each address, for HTTPS, would double the time of the search.
        port: Some(80),
        login: None,
        certificate: None,
        encrypted: false,
        before: None,
    };
    let information = match Camera::connect(&target).await {
        Ok(camera) => camera.information(),
        Err(failure) if is_sign_in(&failure.fault) || failure.is_answer() => {
            bh_onvif::Information::default()
        }
        Err(_) => return None,
    };
    Some(Found {
        address: target.host,
        // The usual ones, so that adding it takes HTTPS where the camera has it.
        port: None,
        services: Vec::new(),
        name: None,
        model: information.model,
        serial: information.serial,
        mac: None,
        about: Vec::new(),
        how: HowFound::Range,
    })
}
