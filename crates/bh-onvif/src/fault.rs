//! What a device refuses, and what that means for us.

use std::fmt;
use std::time::Duration;

use bh_driver::{Fault, KeyFrameWay};

use crate::read::{Node, child, children, short, text};
use crate::soap::{EVENTS, Purpose, Question, SOAP_12};
use crate::time::parse_duration;

/// The namespace of ONVIF's own subcodes.
const TER: &str = "http://www.onvif.org/ver10/error";
const WSSE: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd";
const MAX_SUBCODES: usize = 8;

/// Why a call failed. The driver adds the step and the place and makes a `DriverError` of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub fault: Fault,
    /// The raw answer, for the log only. Logins are taken out of it already.
    pub detail: String,
    /// What the device itself said, when it was a fault it sent.
    pub(crate) soap: Option<Box<SoapFault>>,
}

impl Failure {
    pub fn new(fault: Fault) -> Self {
        Self {
            fault,
            detail: String::new(),
            soap: None,
        }
    }

    /// It goes to the log as it is: logins are taken out before.
    pub fn with_detail(mut self, detail: String) -> Self {
        self.detail = detail;
        self
    }

    /// The device answered, only not what was wished for. So it is there, and another way may
    /// work.
    pub fn is_answer(&self) -> bool {
        self.soap.is_some()
            || matches!(
                self.fault,
                Fault::AnswerNotUnderstood { .. }
                    | Fault::Unexpected { .. }
                    | Fault::FunctionMissing { .. }
                    | Fault::DeviceFault { .. }
                    | Fault::StreamEncodersFull { .. }
            )
    }

    pub(crate) fn is_about_login(&self) -> bool {
        self.fault.code().starts_with("driver.auth.")
    }

    /// In a few words, for a sentence that gives the reason of something else.
    pub fn reason(&self) -> String {
        match (&self.fault, &self.soap) {
            (Fault::AuthRightMissing { right, .. }, _) => format!(
                "the user needs the right {}",
                right.as_deref().unwrap_or("to change it")
            ),
            (Fault::StreamEncodersFull { .. }, _) => {
                "the camera has no free encoder configuration: each one belongs to a profile \
                 already, and changing it would change that profile too"
                    .to_owned()
            }
            (_, Some(soap)) => soap.said(),
            (Fault::Unexpected { answer, .. }, None) => answer.clone(),
            (Fault::AnswerNotUnderstood { asked, .. }, _) => {
                format!("its answer to {asked} was not understood")
            }
            (fault, None) => fault.code().to_owned(),
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.fault.code(), self.reason())
    }
}

impl std::error::Error for Failure {}

/// A SOAP fault, of version 1.2 or 1.1.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SoapFault {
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

    fn codes_and_reason(&self) -> String {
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

/// The innermost subcode we know decides. A refused login is handled before.
pub(crate) fn meaning(soap: &SoapFault, question: &Question) -> Fault {
    soap.codes
        .iter()
        .rev()
        .filter(|(namespace, _)| namespace.as_deref().is_none_or(|found| found == TER))
        .find_map(|(_, name)| known(name, soap, question))
        .unwrap_or_else(|| Fault::Unexpected {
            asked: question.name.to_owned(),
            answer: soap.codes_and_reason(),
        })
}

fn known(name: &str, soap: &SoapFault, question: &Question) -> Option<Fault> {
    let reason = || Some(soap.said());
    Some(match (name, &question.purpose) {
        ("ActionNotSupported" | "UnknownAction", Purpose::KeyFrame { .. }) => {
            Fault::StreamKeyFrameUnsupported {
                ways: vec![KeyFrameWay::Onvif],
                gop: None,
            }
        }
        ("ActionNotSupported" | "UnknownAction", _) => Fault::FunctionMissing {
            function: question.service.function()?,
        },
        (
            "NoProfile",
            Purpose::Profile(profile)
            | Purpose::KeyFrame { profile }
            | Purpose::Stream { profile, .. },
        ) => Fault::StreamProfileMissing {
            profile: profile.clone(),
            offered: Vec::new(),
        },
        (
            "ConfigModify" | "SettingsInvalid" | "InvalidArgVal" | "OperationProhibited" | "Action",
            Purpose::Setting { setting, value },
        ) => Fault::SettingRefused {
            setting: (*setting).to_owned(),
            value: value.clone(),
            reason: reason(),
        },
        ("InvalidStreamSetup" | "TLSNotConfigured", Purpose::Stream { transport, .. }) => {
            Fault::StreamTransportRefused {
                asked: *transport,
                offered: Vec::new(),
            }
        }
        ("OperationProhibited" | "Action" | "CriticalError", _) => {
            Fault::DeviceFault { reason: reason() }
        }
        ("OutofMemory", _) => Fault::DeviceBusy { reason: reason() },
        _ => return None,
    })
}
