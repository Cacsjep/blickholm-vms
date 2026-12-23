//! WS-Discovery: the question to everybody in a network, and what the devices answer. Anybody
//! can send such an answer, so nothing in it is believed: texts are cleaned and cut, and only
//! addresses of the web are kept.

use crate::address;
use crate::device::Scopes;
use crate::element::Element;

/// Each is asked for by itself: an older camera answers only to the first, some only to the
/// second.
pub const TYPES: [&str; 2] = ["dn:NetworkVideoTransmitter", "tds:Device"];
/// Devices in one answer. A device speaks for itself, a proxy for a few.
const MAX_MATCHES: usize = 8;
const MAX_ADDRESSES: usize = 8;

/// A camera, as it presents itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Match {
    /// Where it says its device service is, over HTTP and HTTPS. It may name several networks.
    pub services: Vec<String>,
    pub scopes: Scopes,
}

/// `kind` is one of `TYPES`, `id` a UUID that no other question has.
pub fn probe(kind: &str, id: &str) -> String {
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

/// The cameras in an answer. Empty when it is none, or when what answered is no camera.
pub fn matches(answer: &[u8]) -> Vec<Match> {
    let Some(envelope) = Element::parse(answer) else {
        return Vec::new();
    };
    envelope
        .all("Body")
        .flat_map(|body| body.all("ProbeMatches"))
        .flat_map(|all| all.all("ProbeMatch"))
        .take(MAX_MATCHES)
        .filter_map(camera)
        .collect()
}

fn camera(one: &Element) -> Option<Match> {
    let types = one.value("Types").unwrap_or_default();
    let scopes = one.value("Scopes").unwrap_or_default();
    // Computers and printers call themselves `Device` too, with another prefix.
    let is_camera = types.split_whitespace().any(|kind| {
        let name = kind.rsplit(':').next();
        name == Some("NetworkVideoTransmitter")
            || (name == Some("Device") && scopes.contains("onvif://www.onvif.org/"))
    });
    is_camera.then(|| Match {
        services: one
            .value("XAddrs")
            .unwrap_or_default()
            .split_whitespace()
            .filter(|address| address::is_web(address))
            .take(MAX_ADDRESSES)
            .map(str::to_owned)
            .collect(),
        scopes: Scopes::from_list(scopes),
    })
}

impl Match {
    /// The port of its service over HTTP; an address with the host `sender` comes first. `None`
    /// for the usual one, or when it names none.
    pub fn port(&self, sender: &str) -> Option<u16> {
        let ports: Vec<(bool, u16)> = self
            .services
            .iter()
            .filter_map(|address| {
                let place = address.strip_prefix("http://")?.split('/').next()?;
                if place.starts_with('[') {
                    return None;
                }
                let (host, port) = place.split_once(':').unwrap_or((place, "80"));
                Some((host == sender, port.parse().ok()?))
            })
            .collect();
        let of_sender = ports.iter().find(|(is_sender, _)| *is_sender);
        let (_, port) = of_sender.or(ports.first())?;
        (*port != 80).then_some(*port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENDER: &str = "192.0.2.7";
    const ID: &str = "00000000-0000-4000-8000-000000000001";

    /// As cameras write it, with the namespaces declared at the top.
    fn answer(types: &str, scopes: &str, addresses: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <SOAP-ENV:Envelope xmlns:SOAP-ENV=\"http://www.w3.org/2003/05/soap-envelope\" \
             xmlns:wsa=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" \
             xmlns:d=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\" \
             xmlns:dn=\"http://www.onvif.org/ver10/network/wsdl\"><SOAP-ENV:Header>\
             <wsa:MessageID>uuid:00000000-0000-4000-8000-000000000002</wsa:MessageID>\
             <wsa:RelatesTo>uuid:{ID}</wsa:RelatesTo></SOAP-ENV:Header><SOAP-ENV:Body>\
             <d:ProbeMatches><d:ProbeMatch><wsa:EndpointReference>\
             <wsa:Address>urn:uuid:00000000-0000-4000-8000-000000000003</wsa:Address>\
             </wsa:EndpointReference><d:Types>{types}</d:Types><d:Scopes>{scopes}</d:Scopes>\
             <d:XAddrs>{addresses}</d:XAddrs><d:MetadataVersion>1</d:MetadataVersion>\
             </d:ProbeMatch></d:ProbeMatches></SOAP-ENV:Body></SOAP-ENV:Envelope>"
        )
    }

    fn one(types: &str, scopes: &str, addresses: &str) -> Match {
        let mut found = matches(answer(types, scopes, addresses).as_bytes());
        assert_eq!(found.len(), 1);
        found.remove(0)
    }

    fn at(addresses: &str) -> Match {
        one("dn:NetworkVideoTransmitter", "", addresses)
    }

    #[test]
    fn a_camera_says_what_it_is_and_where() {
        let found = one(
            "dn:NetworkVideoTransmitter tds:Device",
            "onvif://www.onvif.org/type/video_encoder onvif://www.onvif.org/Profile/T\n \
             onvif://www.onvif.org/name/Gate%20North onvif://www.onvif.org/hardware/M1 \
             onvif://www.onvif.org/location/city/Example%20Town http://vms.example/yard",
            "http://192.0.2.7/onvif/device_service https://192.0.2.7/onvif/device_service",
        );
        assert_eq!(
            found.services,
            [
                "http://192.0.2.7/onvif/device_service",
                "https://192.0.2.7/onvif/device_service"
            ]
        );
        assert_eq!(found.scopes.name.as_deref(), Some("Gate North"));
        assert_eq!(found.scopes.hardware.as_deref(), Some("M1"));
        assert_eq!(found.scopes.profiles, ["T"]);
        assert_eq!(
            found.scopes.others,
            [
                "type/video_encoder",
                "location/city/Example Town",
                "http://vms.example/yard"
            ]
        );
    }

    #[test]
    fn what_is_no_camera_is_left_out() {
        let printer = answer("wsdp:Printer", "", "http://192.0.2.7/");
        let computer = answer("wsdp:Device", "", "http://192.0.2.7/");
        for text in [
            printer.as_str(),
            &computer,
            "",
            "no XML",
            "<a/>",
            "<!DOCTYPE a []><a/>",
        ] {
            assert_eq!(matches(text.as_bytes()), []);
        }
        let device = "onvif://www.onvif.org/name/x";
        assert!(one("tds:Device", device, "").services.is_empty());
    }

    #[test]
    fn hostile_texts_are_cleaned_and_cut() {
        let long = format!("onvif://www.onvif.org/name/a%0D%0Ab%00{}", "x".repeat(3000));
        let name = one("dn:NetworkVideoTransmitter", &long, "").scopes.name;
        let name = name.unwrap();
        assert!(name.starts_with("abx") && name.len() == 256);

        let many = "urn:x ".repeat(500);
        let scopes = one("dn:NetworkVideoTransmitter", &many, "").scopes;
        assert_eq!(scopes.others.len(), 32);

        let bad = "file:///etc/x javascript:x http://u:p@192.0.2.7/ http://192.0.2.7:99999/ \
                   http:// http://192.0.2.7/\u{e4}";
        assert_eq!(at(bad).services, [""; 0]);
        assert_eq!(at(&"http://192.0.2.7/ ".repeat(100)).services.len(), 8);

        let all = "<ProbeMatch><Types>a:NetworkVideoTransmitter</Types></ProbeMatch>".repeat(100);
        let all = format!("<e><Body><ProbeMatches>{all}</ProbeMatches></Body></e>");
        assert_eq!(matches(all.as_bytes()).len(), 8);
    }

    #[test]
    fn the_port_is_that_of_http_unless_it_is_the_usual_one() {
        for (addresses, port) in [
            ("http://198.51.100.1/x http://192.0.2.7:8080/x", Some(8080)),
            ("http://192.0.2.7/x", None),
            ("https://192.0.2.7:8443/x http://[2001:db8::1]:81/", None),
            ("http://198.51.100.1:81/", Some(81)),
            ("", None),
        ] {
            assert_eq!(at(addresses).port(SENDER), port, "{addresses}");
        }
    }

    #[test]
    fn the_question_is_xml_and_asks_for_the_type() {
        for kind in TYPES {
            let question = Element::parse(probe(kind, ID).as_bytes()).unwrap();
            let header = question.all("Header").next().unwrap();
            assert_eq!(
                header.value("MessageID"),
                Some(format!("uuid:{ID}").as_str())
            );
            let body = question.all("Body").next().unwrap();
            let asked = body.all("Probe").next().unwrap();
            assert_eq!(asked.value("Types"), Some(kind));
        }
    }
}
