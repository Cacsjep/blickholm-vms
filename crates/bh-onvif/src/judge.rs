//! What an answer means for the one who asked: a value, a refused login, or a fault.

use bh_driver::{Fault, Login, offers, status_fault};

use crate::clean::clean;
use crate::fault::{Failure, SoapFault, meaning};
use crate::http::Reply;
use crate::read::{Opened, Reader, open, short};
use crate::sign::{Offer, strongest};
use crate::soap::{Purpose, Question};

pub(crate) enum Verdict<T> {
    Answer(T),
    /// The login is refused, or missing.
    Refused(Refusal),
}

pub(crate) struct Refusal {
    pub offer: Offer,
    pub detail: String,
}

/// What an answer means. A fault in the body counts before the status of HTTP.
pub(crate) fn judge<T>(
    reply: &Reply,
    question: &Question,
    login: Option<&Login>,
    read: Reader<T>,
) -> Result<Verdict<T>, Failure> {
    let password = login.map(|login| login.password.as_str());
    let cleaned = |text: &str| clean(text.as_bytes(), password);
    let detail = || {
        let (status, reason) = (reply.status, cleaned(&reply.reason));
        format!("{status} {reason}\n{}", clean(&reply.body, password))
    };
    let refused = || {
        let offer = strongest(offers(reply.challenges.iter().map(String::as_str)));
        Ok(Verdict::Refused(Refusal {
            offer,
            detail: detail(),
        }))
    };
    let good = (200..300).contains(&reply.status);
    let problem = match open(&reply.body, question.namespace, question.name, read) {
        Ok(Opened::Fault(soap)) if soap.is_refusal() => return refused(),
        Ok(Opened::Fault(_)) if reply.status == 401 => return refused(),
        Ok(Opened::Fault(soap)) => {
            let soap = SoapFault {
                reason: soap.reason.as_deref().map(cleaned),
                ..soap
            };
            let mut failure = Failure::new(meaning(&soap, question)).with_detail(detail());
            failure.soap = Some(Box::new(soap));
            return Err(failure);
        }
        Ok(Opened::Answer(answer)) if good => return Ok(Verdict::Answer(answer)),
        Ok(Opened::Answer(_)) => String::new(),
        Err(problem) => cleaned(&problem),
    };
    if reply.status == 401 {
        return refused();
    }
    let fault = if good {
        Fault::AnswerNotUnderstood {
            asked: question.name.to_owned(),
            answer: problem,
        }
    } else {
        status(reply, question, login, &cleaned(&reply.reason))
    };
    Err(Failure::new(fault).with_detail(detail()))
}

/// A status without a SOAP fault that says more.
fn status(reply: &Reply, question: &Question, login: Option<&Login>, reason: &str) -> Fault {
    let to_https = reply.location.as_deref().is_some_and(|location| {
        let start = location.get(..8).unwrap_or_default();
        start.eq_ignore_ascii_case("https://")
    });
    if to_https && (300..400).contains(&reply.status) {
        return Fault::TlsRequired;
    }
    let user = login.map(|login| login.user.as_str());
    let reason = short(reason);
    status_fault(reply.status, &reason, question.name, user).unwrap_or_else(|| {
        match &question.purpose {
            Purpose::Setting { setting, value } if reply.status == 400 => Fault::SettingRefused {
                setting: (*setting).to_owned(),
                value: value.clone(),
                reason: Some(format!("{} {reason}", reply.status)),
            },
            _ => Fault::Unexpected {
                asked: question.name.to_owned(),
                answer: format!("{} {reason}", reply.status),
            },
        }
    })
}

/// The very first answer: whoever does not speak SOAP here is no ONVIF device.
pub(crate) fn no_onvif(failure: Failure) -> Failure {
    let found = match &failure.fault {
        Fault::AnswerNotUnderstood { answer, .. } | Fault::Unexpected { answer, .. } => {
            answer.clone()
        }
        _ => return late_sign_in(failure),
    };
    let wanted = "ONVIF".to_owned();
    Failure::new(Fault::ProtocolOther { wanted, found }).with_detail(failure.detail)
}

pub(crate) fn late_sign_in(mut failure: Failure) -> Failure {
    if let Fault::TimeoutRead { asked, seconds } = failure.fault {
        failure.fault = Fault::TimeoutSignIn { asked, seconds };
    }
    failure
}
