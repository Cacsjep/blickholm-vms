//! Finds cameras in a network of the server, in the words of the contract.

use std::net::Ipv4Addr;

use bh_driver::{Call, DriverError, Fault, Found, HowFound, Step};
use bh_onvif::FoundCamera;

/// Until the limit of the call.
pub(crate) async fn network(
    call: Call<'_>,
    own: Ipv4Addr,
    found: &(dyn Fn(Found) + Send + Sync),
) -> Result<(), DriverError> {
    bh_onvif::search(own, call.limit, &|camera| found(told(camera)))
        .await
        .map_err(|error| {
            let fault = Fault::DiscoverBlocked {
                network: call.at.address.clone(),
                reason: Some(error.to_string()),
            };
            DriverError::new(fault, Step::Find, call.at)
        })
}

fn told(camera: FoundCamera) -> Found {
    Found {
        address: camera.address.to_string(),
        port: camera.port,
        services: camera.services,
        name: camera.scopes.name,
        model: camera.scopes.hardware,
        serial: None,
        mac: None,
        about: camera.scopes.others,
        how: HowFound::WsDiscovery,
    }
}

#[cfg(test)]
mod tests {
    use bh_onvif::Scopes;

    use super::*;

    #[test]
    fn a_camera_is_added_at_the_address_it_answered_from() {
        let service = "http://198.51.100.1:8080/onvif/device_service".to_owned();
        let found = told(FoundCamera {
            address: Ipv4Addr::new(192, 0, 2, 7).into(),
            port: Some(8080),
            services: vec![service.clone()],
            scopes: Scopes {
                name: Some("Gate North".to_owned()),
                hardware: Some("M1".to_owned()),
                profiles: vec!["T".to_owned()],
                others: vec!["location/city/Example".to_owned()],
            },
        });
        assert_eq!(found.address, "192.0.2.7");
        assert_eq!(found.port, Some(8080));
        assert_eq!(found.services, [service]);
        assert_eq!(found.name.as_deref(), Some("Gate North"));
        assert_eq!(found.model.as_deref(), Some("M1"));
        assert_eq!(found.about, ["location/city/Example"]);
    }
}
