//! What a device sends in place of an answer.

use std::time::Duration;

use crate::read::{Node, child, children, short, text};
use crate::soap::{EVENTS, SOAP_12};
use crate::time::parse_duration;

/// The namespace of ONVIF's own subcodes.
pub const TER: &str = "http://www.onvif.org/ver10/error";
const WSSE: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd";
const MAX_SUBCODES: usize = 8;

/// A SOAP fault, of version 1.2 or 1.1.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoapFault {
    /// Code and subcodes, the innermost last, each with its namespace. That is `None` where the
    /// device uses a prefix it never declared.
    pub codes: Vec<(Option<String>, String)>,
    pub reason: Option<String>,
    /// The longest wait the device takes in `PullMessages`.
    pub max_timeout: Option<Duration>,
}

impl SoapFault {
    pub fn read(node: Node<'_, '_>) -> Self {
        let mut fault = Self::default();
        let mut code = child(node, SOAP_12, "Code");
        while let Some(found) = code.filter(|_| fault.codes.len() < MAX_SUBCODES) {
            fault
                .codes
                .extend(child(found, SOAP_12, "Value").and_then(qualified));
            code = child(found, SOAP_12, "Subcode");
        }
        // In version 1.1 the parts have no namespace.
        let old = |name: &str| {
            node.children()
                .find(|part| part.is_element() && part.tag_name().name() == name)
        };
        if fault.codes.is_empty() {
            fault.codes.extend(old("faultcode").and_then(qualified));
        }
        fault.reason = child(node, SOAP_12, "Reason")
            .and_then(|reason| children(reason, SOAP_12, "Text").find_map(text))
            .or_else(|| old("faultstring").and_then(text));
        fault.max_timeout = node
            .descendants()
            .find(|part| part.has_tag_name((EVENTS, "MaxTimeout")))
            .and_then(text)
            .and_then(|text| parse_duration(&text));
        fault
    }

    /// The device does not accept the login, or wants one.
    pub fn is_refusal(&self) -> bool {
        self.codes.iter().any(|(namespace, name)| {
            let ours = |wanted| namespace.as_deref().is_none_or(|found| found == wanted);
            (ours(TER) && name == "NotAuthorized")
                || (ours(WSSE)
                    && matches!(name.as_str(), "FailedAuthentication" | "InvalidSecurity"))
        })
    }

    /// The reason in its words, or the innermost code.
    pub fn said(&self) -> String {
        self.reason
            .clone()
            .or_else(|| self.codes.last().map(|(_, name)| name.clone()))
            .unwrap_or_else(|| "a fault without a reason".to_owned())
    }

    pub fn codes_and_reason(&self) -> String {
        let codes: Vec<&str> = self.codes.iter().map(|(_, name)| name.as_str()).collect();
        let reason = self.reason.as_deref().unwrap_or_default();
        short(format!("{} {reason}", codes.join("/")).trim())
    }
}

/// A name with a prefix, which stands in a text and not in a tag.
fn qualified(node: Node<'_, '_>) -> Option<(Option<String>, String)> {
    let text = text(node)?;
    Some(match text.split_once(':') {
        Some((prefix, name)) => (
            node.lookup_namespace_uri(Some(prefix)).map(str::to_owned),
            name.to_owned(),
        ),
        None => (None, text),
    })
}
