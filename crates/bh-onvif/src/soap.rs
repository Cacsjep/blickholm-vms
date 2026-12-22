//! One question to a device: its text, where it goes, and what is known about it when it fails.

use bh_driver::{Function, Transport};

use crate::address::Place;
use crate::write::{element, escape};

pub(crate) const SOAP_12: &str = "http://www.w3.org/2003/05/soap-envelope";
pub(crate) const SOAP_11: &str = "http://schemas.xmlsoap.org/soap/envelope/";
/// The types that all services share.
pub(crate) const TT: &str = "http://www.onvif.org/ver10/schema";
pub(crate) const DEVICE: &str = "http://www.onvif.org/ver10/device/wsdl";
pub(crate) const MEDIA1: &str = "http://www.onvif.org/ver10/media/wsdl";
pub(crate) const MEDIA2: &str = "http://www.onvif.org/ver20/media/wsdl";
pub(crate) const EVENTS: &str = "http://www.onvif.org/ver10/events/wsdl";
pub(crate) const WSNT: &str = "http://docs.oasis-open.org/wsn/b-2";
pub(crate) const ADDRESSING: &str = "http://www.w3.org/2005/08/addressing";

/// The levels of ONVIF's default access policy, as a message about a missing right names them.
pub const USER: &str = "User";
pub const OPERATOR: &str = "Operator";

/// Each has an address of its own in the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Device,
    Media1,
    Media2,
    Events,
    /// One this crate only carries questions to. `function` is what a device without it lacks.
    Other {
        namespace: &'static str,
        function: Function,
    },
}

impl Service {
    pub(crate) fn namespace(self) -> &'static str {
        match self {
            Self::Device => DEVICE,
            Self::Media1 => MEDIA1,
            Self::Media2 => MEDIA2,
            Self::Events => EVENTS,
            Self::Other { namespace, .. } => namespace,
        }
    }

    /// What a device without this service, or without a call of it, cannot do.
    pub(crate) fn function(self) -> Option<Function> {
        match self {
            Self::Device => None,
            Self::Media1 | Self::Media2 => Some(Function::Profiles),
            Self::Events => Some(Function::Events),
            Self::Other { function, .. } => Some(function),
        }
    }
}

/// What the same fault means depends on what was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Purpose {
    Read,
    /// About this profile.
    Profile(String),
    KeyFrame {
        profile: String,
    },
    Stream {
        profile: String,
        transport: Transport,
    },
    Setting {
        setting: &'static str,
        value: String,
    },
}

/// A subscription in the device, with what it wants to find in the header of each question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reference {
    pub place: Place,
    /// As the device wrote it.
    pub address: String,
    /// Header blocks, ready to be sent.
    pub parameters: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Question {
    pub service: Service,
    pub name: &'static str,
    /// Of the call and its answer. That of the service, but for calls of WS-Notification.
    pub namespace: &'static str,
    pub action: String,
    /// What stands inside the call: XML, made with `element`. The prefix `q` is that of the
    /// call, `tt` that of the shared types.
    pub inside: String,
    pub purpose: Purpose,
    pub right: &'static str,
    pub reference: Option<Reference>,
}

impl Question {
    /// One that only reads.
    pub fn new(service: Service, name: &'static str, inside: String) -> Self {
        let namespace = service.namespace();
        Self {
            service,
            name,
            namespace,
            action: format!("{namespace}/{name}"),
            inside,
            purpose: Purpose::Read,
            right: USER,
            reference: None,
        }
    }

    pub fn about(mut self, purpose: Purpose) -> Self {
        self.purpose = purpose;
        self
    }

    pub fn needs(mut self, right: &'static str) -> Self {
        self.right = right;
        self
    }

    /// `security` is the header block of the ONVIF token. `message` is a random number; only
    /// questions about events carry it.
    pub fn envelope(&self, security: Option<&str>, message: &[u8; 16]) -> String {
        let mut header = String::new();
        if self.service == Service::Events {
            header.push_str(&element("wsa:Action", &self.action));
            header.push_str(&element(
                "wsa:MessageID",
                format!("urn:uuid:{}", uuid(message)),
            ));
            if let Some(reference) = &self.reference {
                header.push_str(&element("wsa:To", &reference.address));
                header.push_str(&reference.parameters);
            }
        }
        header.push_str(security.unwrap_or_default());
        let (name, namespace, inside) = (self.name, self.namespace, &self.inside);
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><s:Envelope xmlns:s=\"{SOAP_12}\" \
             xmlns:wsa=\"{ADDRESSING}\" xmlns:tt=\"{TT}\" xmlns:q=\"{}\">\
             <s:Header>{header}</s:Header><s:Body><q:{name}>{inside}</q:{name}></s:Body>\
             </s:Envelope>",
            escape(namespace)
        )
    }
}

fn uuid(bytes: &[u8; 16]) -> String {
    let mut text = String::new();
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_envelope_is_xml_with_the_call_in_it() {
        let question = Question::new(Service::Media2, "GetProfiles", element("q:Type", "All"));
        let text = question.envelope(Some("<x xmlns=\"y\"/>"), &[0; 16]);
        let document = roxmltree::Document::parse(&text).unwrap();
        let call = document
            .descendants()
            .find(|node| node.has_tag_name((MEDIA2, "GetProfiles")))
            .unwrap();
        assert!(call.first_child().unwrap().has_tag_name((MEDIA2, "Type")));
        assert_eq!(call.first_child().unwrap().text(), Some("All"));
        assert!(!text.contains("MessageID"));
    }

    #[test]
    fn a_question_to_a_subscription_names_it() {
        let mut question = Question::new(Service::Events, "PullMessages", String::new());
        question.reference = Some(Reference {
            place: Place {
                port: 80,
                path: "/e".to_owned(),
            },
            address: "http://192.0.2.1/e?a=1&b=2".to_owned(),
            parameters: "<Id>7</Id>".to_owned(),
        });
        let text = question.envelope(None, &[0xab; 16]);
        assert!(text.contains("<wsa:To>http://192.0.2.1/e?a=1&amp;b=2</wsa:To><Id>7</Id>"));
        assert!(text.contains(">urn:uuid:abababab-abab-abab-abab-abababababab<"));
    }
}
