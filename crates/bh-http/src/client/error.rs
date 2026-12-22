//! Why a call to another service failed.

use std::fmt;

use bh_model::error::ApiError;
use bh_tls::TlsError;

/// Why a call brought no value. `to` is the address or the local channel that was called.
#[derive(Debug)]
pub enum ClientError {
    /// No connection came about.
    Unreachable {
        /// Who was called.
        to: String,
        /// What the system said.
        reason: String,
    },
    /// The other side has another certificate than expected, or no secure connection came about.
    Tls {
        /// Who was called.
        to: String,
        /// What was wrong.
        error: Box<TlsError>,
    },
    /// A time limit passed.
    TimedOut {
        /// Who was called.
        to: String,
        /// Whether there was a connection, so that only the answer was missing.
        connected: bool,
    },
    /// The connection broke, or what came back is not HTTP.
    Broken {
        /// Who was called.
        to: String,
        /// What went wrong.
        reason: String,
    },
    /// The other side answered with a status outside 200 to 299.
    Refused {
        /// The HTTP status.
        status: u16,
        /// What the other side gave as the reason. Its code is empty when it gave none.
        error: ApiError,
    },
    /// The answer is larger than [`crate::MAX_BODY`].
    TooLarge {
        /// Who was called.
        to: String,
    },
    /// The answer is not the JSON that was expected.
    BadAnswer {
        /// Who was called.
        to: String,
        /// What does not fit.
        reason: String,
    },
    /// The request could not be made from what the calling program gave.
    BadRequest {
        /// What is wrong with it.
        reason: String,
    },
}

impl ClientError {
    /// Code, values and sentence, for a service that passes on why its call failed. A refusal
    /// is passed on as the other side gave it, unless it came without a code.
    pub fn api_error(&self) -> ApiError {
        let new = |code: &str| ApiError::new(code, self.to_string());
        match self {
            Self::Unreachable { to, reason } => new("client.unreachable")
                .with("address", to)
                .with("reason", reason),
            Self::Tls { to, error } => match &**error {
                TlsError::OtherCertificate { expected, shown } => new("client.other_certificate")
                    .with("address", to)
                    .with("expected", expected.to_string())
                    .with("shown", shown.to_string()),
                error => new("client.tls")
                    .with("address", to)
                    .with("reason", error.to_string()),
            },
            Self::TimedOut { to, connected } if *connected => {
                new("client.timed_out").with("address", to)
            }
            Self::TimedOut { to, .. } => new("client.connect_timed_out").with("address", to),
            Self::Broken { to, reason } => new("client.broken")
                .with("address", to)
                .with("reason", reason),
            Self::Refused { status, error } if error.code.is_empty() => new("client.refused")
                .with("status", status.to_string())
                .with("reason", &error.error),
            Self::Refused { error, .. } => error.clone(),
            Self::TooLarge { to } => new("client.answer_too_large").with("address", to),
            Self::BadAnswer { to, reason } => new("client.bad_answer")
                .with("address", to)
                .with("reason", reason),
            Self::BadRequest { reason } => new("client.bad_request").with("reason", reason),
        }
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable { to, reason } => write!(
                f,
                "No connection to {to} ({reason}): check the address and that the service runs \
                 there."
            ),
            Self::Tls { to, error } => write!(
                f,
                "No secure connection to {to}: check that it is the right server and compare \
                 its certificate ({error})."
            ),
            Self::TimedOut { to, connected } if *connected => write!(
                f,
                "{to} did not answer in time: check that the service runs there and try again."
            ),
            Self::TimedOut { to, .. } => write!(
                f,
                "No connection to {to} came about in time: check the address, that the computer \
                 is on, and that no firewall is in between."
            ),
            Self::Broken { to, reason } => write!(
                f,
                "The connection to {to} broke before the answer was complete ({reason}): try \
                 again."
            ),
            Self::Refused { status, error } => write!(
                f,
                "The request was refused with status {status}: {}",
                error.error
            ),
            Self::TooLarge { to } => write!(
                f,
                "The answer of {to} is larger than 1 MiB: check that it is a Blickholm service."
            ),
            Self::BadAnswer { to, reason } => write!(
                f,
                "The answer of {to} was not understood ({reason}): check that it is a Blickholm \
                 service of the same version."
            ),
            Self::BadRequest { reason } => write!(
                f,
                "The request could not be sent ({reason}): this is a mistake in the program, \
                 please report it."
            ),
        }
    }
}

impl std::error::Error for ClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Tls { error, .. } => Some(error.as_ref()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use bh_model::error::is_code;
    use bh_model::fingerprint::Fingerprint;

    use super::*;

    fn tls(error: TlsError) -> ClientError {
        ClientError::Tls {
            to: "192.0.2.1:8443".to_owned(),
            error: Box::new(error),
        }
    }

    #[test]
    fn every_error_has_a_code_of_its_own_and_its_cause() {
        let to = || "192.0.2.1:8443".to_owned();
        let reason = || "the cause".to_owned();
        let print = |digit: &str| Fingerprint::parse(&digit.repeat(64)).unwrap();
        let every = [
            ClientError::Unreachable {
                to: to(),
                reason: reason(),
            },
            tls(TlsError::Handshake {
                source: std::io::Error::other("the cause"),
            }),
            tls(TlsError::OtherCertificate {
                expected: print("a"),
                shown: print("b"),
            }),
            ClientError::TimedOut {
                to: to(),
                connected: true,
            },
            ClientError::TimedOut {
                to: to(),
                connected: false,
            },
            ClientError::Broken {
                to: to(),
                reason: reason(),
            },
            ClientError::Refused {
                status: 502,
                error: ApiError::new("", "the cause"),
            },
            ClientError::TooLarge { to: to() },
            ClientError::BadAnswer {
                to: to(),
                reason: reason(),
            },
            ClientError::BadRequest { reason: reason() },
        ];
        let mut codes = BTreeSet::new();
        for error in &every {
            let answer = error.api_error();
            assert!(is_code(&answer.code), "{}", answer.code);
            assert_eq!(answer.error, error.to_string());
            assert!(!answer.values.is_empty(), "{}", answer.code);
            if let Some(reason) = answer.values.get("reason") {
                assert!(reason.contains("the cause"), "{reason}");
            }
            codes.insert(answer.code);
        }
        assert_eq!(codes.len(), every.len());
    }

    #[test]
    fn a_refusal_is_passed_on_as_it_came() {
        let error = ApiError::new("registration.refused", "Not today.").with("name", "rec-01");
        let refused = ClientError::Refused {
            status: 409,
            error: error.clone(),
        };
        assert_eq!(refused.api_error(), error);
    }
}
