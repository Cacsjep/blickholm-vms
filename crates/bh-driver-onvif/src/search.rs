//! Finds cameras in the server's own network by WS-Discovery: a question to a group of
//! addresses, and whoever is an ONVIF device answers.

use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use bh_driver::{Call, DriverError, Fault, Found, HowFound, Step};
use bh_onvif::{Element, Scopes};
use tokio::net::UdpSocket;
use tokio::time::{Instant, sleep_until, timeout_at};

const GROUP: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 3702);
/// Datagrams get lost, so each question is sent again after these times.
const REPEATS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_millis(250),
    Duration::from_millis(1000),
];
/// An older camera answers only to the first of these, some only to the second.
const TYPES: [&str; 2] = ["dn:NetworkVideoTransmitter", "tds:Device"];
const MAX_FOUND: usize = 5000;

/// Until the limit of the call.
pub(crate) async fn network(
    call: Call<'_>,
    own: Ipv4Addr,
    found: &(dyn Fn(Found) + Send + Sync),
) -> Result<(), DriverError> {
    let failed = |error: io::Error| {
        let fault = Fault::DiscoverBlocked {
            network: call.at.address.clone(),
            reason: Some(error.to_string()),
        };
        DriverError::new(fault, Step::Find, call.at)
    };
    let end = Instant::now() + call.limit;
    // Bound to its address in that network, the system sends from there.
    let socket = UdpSocket::bind((own, 0)).await.map_err(failed)?;
    let asking = async {
        let began = Instant::now();
        for wait in REPEATS {
            sleep_until(began + wait).await;
            for kind in TYPES {
                socket.send_to(question(kind).as_bytes(), GROUP).await?;
            }
        }
        // The answers are waited for beside this.
        std::future::pending::<io::Result<()>>().await
    };
    let mut known = HashSet::new();
    let hearing = async {
        let mut bytes = vec![0_u8; 64 * 1024];
        while known.len() < MAX_FOUND {
            let (count, from) = match socket.recv_from(&mut bytes).await {
                Ok(received) => received,
                // Windows reports here that an earlier datagram did not arrive.
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => continue,
                Err(error) => return Err(error),
            };
            let answer = bytes.get(..count).unwrap_or_default();
            for device in read(answer, from.ip()) {
                if known.insert((device.address.clone(), device.port)) {
                    found(device);
                }
            }
        }
        Ok(())
    };
    let searching = async {
        tokio::select! {
            asked = asking => asked,
            heard = hearing => heard,
        }
    };
    // That the time is over is the usual end.
    timeout_at(end, searching)
        .await
        .unwrap_or(Ok(()))
        .map_err(failed)
}

fn question(kind: &str) -> String {
    // The number only has to differ from others; it protects nothing.
    let random = || RandomState::new().hash_one(kind);
    let (one, two) = (random(), random());
    let id = format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        one >> 32,
        (one >> 16) & 0xffff,
        one & 0xfff,
        two >> 52,
        two & 0xffff_ffff_ffff
    );
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <e:Envelope xmlns:e=\"http://www.w3.org/2003/05/soap-envelope\" \
         xmlns:w=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" \
         xmlns:d=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\" \
         xmlns:dn=\"http://www.onvif.org/ver10/network/wsdl\" \
         xmlns:tds=\"http://www.onvif.org/ver10/device/wsdl\"><e:Header>\
         <w:MessageID>uuid:{id}</w:MessageID>\
         <w:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</w:To>\
         <w:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</w:Action>\
         </e:Header><e:Body><d:Probe><d:Types>{kind}</d:Types></d:Probe></e:Body></e:Envelope>"
    )
}

/// The address is that of the sender: what the answer claims beside it may be of another
/// network, or somebody else's.
fn read(answer: &[u8], from: IpAddr) -> Vec<Found> {
    let Some(envelope) = Element::parse(answer) else {
        return Vec::new();
    };
    let bodies = envelope
        .all("Body")
        .flat_map(|body| body.all("ProbeMatches"));
    let matches = bodies.flat_map(|all| all.all("ProbeMatch"));
    let device = |one: &Element| {
        let types = one.value("Types").unwrap_or_default();
        let scopes = one.value("Scopes").unwrap_or_default();
        // Computers and printers call themselves `Device` too, with another prefix.
        let is_camera = types.split_whitespace().any(|kind| {
            let name = kind.rsplit(':').next();
            name == Some("NetworkVideoTransmitter")
                || (name == Some("Device") && scopes.contains("onvif://www.onvif.org/"))
        });
        if !is_camera {
            return None;
        }
        let scopes = Scopes::from_list(scopes);
        Some(Found {
            address: from.to_string(),
            port: port(one.value("XAddrs").unwrap_or_default(), from),
            name: scopes.name,
            model: scopes.hardware,
            serial: None,
            mac: None,
            how: HowFound::WsDiscovery,
        })
    };
    matches.take(8).filter_map(device).collect()
}

/// The port of its service over HTTP. An address with the sender's host comes first. `None` for
/// the usual one: the camera is then asked over HTTPS first.
fn port(addresses: &str, from: IpAddr) -> Option<u16> {
    let ports: Vec<(bool, u16)> = addresses
        .split_whitespace()
        .filter_map(|address| {
            let place = address.strip_prefix("http://")?.split('/').next()?;
            if place.starts_with('[') {
                return None;
            }
            let (host, port) = place.split_once(':').unwrap_or((place, "80"));
            Some((host == from.to_string(), port.parse().ok()?))
        })
        .collect();
    let of_sender = ports.iter().find(|(is_sender, _)| *is_sender);
    let (_, port) = of_sender.or(ports.first())?;
    (*port != 80).then_some(*port)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENDER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7));

    fn answer(types: &str, addresses: &str) -> String {
        format!(
            "<e:Envelope xmlns:e='http://www.w3.org/2003/05/soap-envelope' xmlns:d='urn:d'>\
             <e:Body><d:ProbeMatches><d:ProbeMatch><d:Types>{types}</d:Types>\
             <d:Scopes>onvif://www.onvif.org/name/Gate%20North \
             onvif://www.onvif.org/hardware/M1</d:Scopes><d:XAddrs>{addresses}</d:XAddrs>\
             </d:ProbeMatch></d:ProbeMatches></e:Body></e:Envelope>"
        )
    }

    #[test]
    fn an_answer_becomes_a_device_at_the_address_of_its_sender() {
        let addresses = "http://198.51.100.1/onvif http://192.0.2.7:8080/onvif/device_service";
        let text = answer("dn:NetworkVideoTransmitter tds:Device", addresses);
        let found = read(text.as_bytes(), SENDER);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].address, "192.0.2.7");
        assert_eq!(found[0].port, Some(8080));
        assert_eq!(found[0].name.as_deref(), Some("Gate North"));
        assert_eq!(found[0].model.as_deref(), Some("M1"));
    }

    #[test]
    fn what_is_no_camera_is_left_out() {
        assert_eq!(read(answer("wsdp:Printer", "").as_bytes(), SENDER), []);
        let computer = "<e><Body><ProbeMatches><ProbeMatch><Types>wsdp:Device</Types>\
                        </ProbeMatch></ProbeMatches></Body></e>";
        for text in [computer, "", "no XML", "<a/>", "<!DOCTYPE a []><a/>"] {
            assert_eq!(read(text.as_bytes(), SENDER), []);
        }
    }

    #[test]
    fn the_port_is_that_of_http_unless_it_is_the_usual_one() {
        assert_eq!(port("http://192.0.2.7/x", SENDER), None);
        assert_eq!(
            port("https://192.0.2.7/x http://[2001:db8::1]:81/", SENDER),
            None
        );
        assert_eq!(port("http://198.51.100.1:81/", SENDER), Some(81));
        assert_eq!(port("http://192.0.2.7:99999/", SENDER), None);
    }

    #[test]
    fn each_question_has_a_number_of_its_own() {
        let one = question(TYPES[0]);
        assert_ne!(one, question(TYPES[0]));
        assert!(Element::parse(one.as_bytes()).is_some());
    }
}
