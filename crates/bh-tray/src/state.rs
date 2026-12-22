//! What the icon says about the service, made from the answer of `GET /local/status`.

use bh_http::ClientError;
use bh_model::error::ApiError;
use bh_model::service::{RecordingRole, ServiceKind};
use bh_node::{Activity, PartState, Status};
use bh_service::State as Installed;

use crate::texts::{Message, Texts, key};

/// Windows shows at most 127 UTF-16 units beside a tray icon.
const MAX_TEXT: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Running,
    Working,
    Problem,
    Unreachable,
}

/// How the service looks from here: the state for the icon and why, in no language yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Look {
    pub(crate) state: State,
    /// That of a recording server, as far as it is known.
    pub(crate) role: Option<RecordingRole>,
    why: Why,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Why {
    /// The key of a text that needs no reason.
    Known(&'static str),
    /// What the service or the client said, for the text of `key`. `area` is where the page has the
    /// texts for its code.
    Said {
        key: &'static str,
        area: &'static str,
        cause: ApiError,
    },
}

impl Look {
    /// Before the first answer.
    pub(crate) fn first() -> Self {
        Self {
            state: State::Working,
            role: None,
            why: Why::Known(key::ASKING),
        }
    }

    /// From an answer of the service, or from why there is none. A refusal is an answer: the
    /// service is there, but not well.
    pub(crate) fn from_answer(answer: &Result<Status, ClientError>) -> Self {
        let failed = |state, key, error: &ClientError| Self {
            state,
            role: None,
            why: Why::Said {
                key,
                area: "error",
                cause: error.api_error(),
            },
        };
        match answer {
            Ok(status) => Self::from_status(status),
            Err(
                error @ (ClientError::Refused { .. }
                | ClientError::BadAnswer { .. }
                | ClientError::TooLarge { .. }),
            ) => failed(State::Problem, key::REASON, error),
            Err(error) => failed(State::Unreachable, key::NO_ANSWER, error),
        }
    }

    fn from_status(status: &Status) -> Self {
        let said = |area, cause| Why::Said {
            key: key::REASON,
            area,
            cause,
        };
        let states = || status.parts.iter().map(|part| &part.state);
        let failed = states().find_map(|state| match state {
            PartState::Failed { why } => Some((State::Problem, said("error", why.clone()))),
            _ => None,
        });
        let working = || {
            states().find_map(|state| match state {
                PartState::Working { what } => {
                    Some((State::Working, said("activity", as_cause(what))))
                }
                _ => None,
            })
        };
        let (state, why) = failed
            .or_else(working)
            .unwrap_or((State::Running, Why::Known(key::RUNNING)));
        Self {
            state,
            role: status.info.role(),
            why,
        }
    }

    /// The same with what the service manager knows, when that explains why nobody answers.
    pub(crate) fn explained(self, installed: Installed) -> Self {
        let key = match installed {
            Installed::NotInstalled => key::NOT_INSTALLED,
            Installed::Stopped => key::STOPPED,
            Installed::Starting => key::STARTING,
            Installed::Stopping => key::STOPPING,
            Installed::Running | Installed::Unknown => return self,
        };
        Self {
            why: Why::Known(key),
            ..self
        }
    }

    /// The state and why, short enough for a tooltip.
    pub(crate) fn sentence(&self, service: ServiceKind, texts: &Texts) -> String {
        let message = |key: &'static str| {
            Message::new(key).with("service", texts.say(&service_message(service)))
        };
        let message = match &self.why {
            Why::Known(key) => message(key),
            Why::Said { key, area, cause } => message(key).with("reason", texts.cause(area, cause)),
        };
        short(&texts.say(&message))
    }
}

/// The name of the service as a person reads it.
fn service_message(service: ServiceKind) -> Message {
    Message::new(match service {
        ServiceKind::Management => key::MANAGEMENT,
        ServiceKind::Recording => key::RECORDING,
    })
}

fn as_cause(what: &Activity) -> ApiError {
    ApiError {
        code: what.code.clone(),
        values: what.values.clone(),
        error: what.sentence.clone(),
    }
}

/// The text, cut with three dots when it is too long for the system.
fn short(text: &str) -> String {
    if text.encode_utf16().count() <= MAX_TEXT {
        return text.to_owned();
    }
    let mut units = 3;
    let mut cut: String = text
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= MAX_TEXT
        })
        .collect();
    cut.push_str("...");
    cut
}

#[cfg(test)]
mod tests {
    use bh_model::service::{HostName, ServiceInfo};
    use bh_node::Part;

    use super::*;

    fn look(states: Vec<PartState>) -> Look {
        let name = HostName::parse("vms.example").unwrap();
        let role = Some(RecordingRole::Failover);
        let info = ServiceInfo::new(ServiceKind::Recording, role, name, "1".to_owned()).unwrap();
        let part = |state| Part {
            name: "database".to_owned(),
            since: 7,
            state,
        };
        let status = Status {
            info,
            running_since: 1,
            port: 8443,
            restart_needed: false,
            parts: states.into_iter().map(part).collect(),
        };
        Look::from_answer(&Ok(status))
    }

    fn working() -> PartState {
        let what = Activity::new("test.connecting", "Connecting.").with("host", "vms.example");
        PartState::Working { what }
    }

    fn failed() -> PartState {
        let why = ApiError::new("test.refused", "Refused.");
        PartState::Failed { why }
    }

    fn unreachable() -> Look {
        let error = ClientError::Unreachable {
            to: "the pipe".to_owned(),
            reason: "not found".to_owned(),
        };
        Look::from_answer(&Err(error))
    }

    /// Without any language file: the key and its values.
    fn sentence(look: &Look) -> String {
        let folder = std::path::Path::new("nonexistent");
        let texts = Texts::load(folder, crate::texts::Language::En);
        look.sentence(ServiceKind::Recording, &texts)
    }

    #[test]
    fn the_worst_part_decides() {
        assert_eq!(look(vec![]).state, State::Running);
        let well = look(vec![PartState::Ok, PartState::Ok]);
        assert_eq!(well.state, State::Running);
        assert_eq!(well.role, Some(RecordingRole::Failover));
        assert_eq!(well.why, Why::Known(key::RUNNING));
        let busy = look(vec![PartState::Ok, working()]);
        assert_eq!(busy.state, State::Working);
        assert!(sentence(&busy).contains("Connecting."));
        let broken = look(vec![working(), failed(), PartState::Ok]);
        assert_eq!(broken.state, State::Problem);
        assert!(sentence(&broken).contains("Refused."));
    }

    #[test]
    fn no_answer_is_unreachable_and_a_refusal_is_a_problem() {
        assert_eq!(unreachable().state, State::Unreachable);
        assert!(sentence(&unreachable()).starts_with(key::NO_ANSWER));
        let refused = ClientError::Refused {
            status: 500,
            error: ApiError::new("node.internal", "No."),
        };
        assert_eq!(Look::from_answer(&Err(refused)).state, State::Problem);
    }

    #[test]
    fn the_service_manager_explains_the_silence() {
        let stopped = unreachable().explained(Installed::Stopped);
        assert_eq!(stopped.state, State::Unreachable);
        assert_eq!(stopped.why, Why::Known(key::STOPPED));
        let running = unreachable().explained(Installed::Running);
        assert_eq!(running, unreachable());
    }

    #[test]
    fn a_long_sentence_is_cut() {
        for letter in ["a", "é", "\u{1F600}"] {
            let cut = short(&letter.repeat(500));
            let units = cut.encode_utf16().count();
            assert!((MAX_TEXT - 1..=MAX_TEXT).contains(&units), "{units}");
            assert!(cut.ends_with("..."));
        }
        assert_eq!(short("It is well."), "It is well.");
    }
}
