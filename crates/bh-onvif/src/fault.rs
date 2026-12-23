//! What a device refuses, and what that means for us.

use std::fmt;

use bh_driver::{Fault, KeyFrameWay};
pub(crate) use bh_soap::fault::SoapFault;
use bh_soap::fault::TER;

use crate::soap::{Purpose, Question};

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
