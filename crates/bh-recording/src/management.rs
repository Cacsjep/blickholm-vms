//! The management server this recording server belongs to: which one it is, how the link to it
//! is, and what to do next. The rules are here; `work` asks the management server, `routes`
//! answers the tray app, `problem` has the sentences.

mod belongs;
mod problem;
mod routes;
#[cfg(test)]
mod testing;
mod work;

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bh_config::Settings;
use bh_http::ClientError;
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::registration::RegistrationState;
use bh_model::server::Server;
use bh_node::{Node, Service};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

pub(crate) use belongs::{Belonging, Standing};
pub use routes::ManagementChange;

/// How the link to the management server is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    /// No management server is set.
    None,
    /// It was not reached yet since the start or since the last change.
    Contacting,
    /// It knows this server, and nobody has accepted it there yet.
    Pending,
    Accepted,
    /// Somebody rejected this server there.
    Refused,
    /// It did not answer, could not take the registration, or its address in the settings is not
    /// one that is contacted.
    Unreachable,
    /// Something answers at its address with another certificate than the remembered one.
    OtherCertificate,
}

/// The answer of every route under `/local/management`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkView {
    pub address: Option<String>,
    pub fingerprint: Option<Fingerprint>,
    pub state: LinkState,
    /// Since when the state is this one, in seconds since 1970.
    pub since: u64,
    /// What the management server last said, also while it cannot be reached.
    pub registration: Option<Server>,
    /// Why the state is refused, unreachable or another certificate.
    pub why: Option<ApiError>,
}

pub(crate) fn add(node: &Node, service: &mut Service) -> Belonging {
    let shared = Shared::new(node);
    let belonging = Belonging::new(&shared);
    routes::add(&shared, service.routes());
    service.work(problem::PART, work::keep(shared, Pauses::default()));
    belonging
}

/// Which management server: where it is and the certificate it showed at first contact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) address: String,
    pub(crate) fingerprint: Fingerprint,
}

impl Target {
    /// An address without a fingerprint was typed into the file and never contacted. It counts as
    /// none, because the first contact is a step a person takes.
    fn of(settings: &Settings) -> Option<Self> {
        let management = settings.management.as_ref()?;
        Some(Self {
            address: management.address.clone(),
            fingerprint: management.fingerprint.clone()?,
        })
    }
}

/// Servers are addressed by IPv4 address and port, never by a name: `192.0.2.10:7443`.
fn check_address(address: &str) -> Result<(), ApiError> {
    let valid = address.split_once(':').is_some_and(|(host, port)| {
        // The number parser alone would take a leading `+`.
        let digits = port.len() <= 5 && port.chars().all(|c| c.is_ascii_digit());
        host.parse::<Ipv4Addr>().is_ok() && digits && matches!(port.parse::<u16>(), Ok(1..))
    });
    if valid {
        Ok(())
    } else {
        Err(problem::address_not_ipv4(address))
    }
}

/// How long the link rests before the management server is asked again.
#[derive(Debug, Clone, Copy)]
struct Pauses {
    /// While somebody may be about to accept this server.
    pending: Duration,
    /// When only a person at the management server changes something.
    settled: Duration,
    /// After the first failure; it doubles with each further one.
    retry_first: Duration,
    retry_most: Duration,
}

impl Default for Pauses {
    fn default() -> Self {
        Self {
            pending: Duration::from_secs(5),
            settled: Duration::from_secs(30),
            retry_first: Duration::from_secs(5),
            retry_most: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, Clone)]
struct Link {
    target: Option<Target>,
    state: LinkState,
    since: u64,
    registration: Option<Server>,
    why: Option<ApiError>,
    /// Failed attempts one after the other.
    failures: u32,
}

impl Link {
    fn new(target: Option<Target>, now: u64) -> Self {
        let (state, why) = match &target {
            Some(target) => match check_address(&target.address) {
                Ok(()) => (LinkState::Contacting, None),
                // A settings file from before, or one changed by hand.
                Err(why) => (LinkState::Unreachable, Some(why)),
            },
            None => (LinkState::None, None),
        };
        Self {
            target,
            state,
            since: now,
            registration: None,
            why,
            failures: 0,
        }
    }

    /// The management server to ask, unless there is none or its address is not valid.
    fn to_ask(&self) -> Option<&Target> {
        self.target
            .as_ref()
            .filter(|target| check_address(&target.address).is_ok())
    }

    /// Takes what came of asking `asked`. When that is no longer the management server of this
    /// link, the answer came too late and changes nothing.
    fn answered(&mut self, asked: &Target, answer: Result<Server, ClientError>, now: u64) {
        if self.target.as_ref() != Some(asked) {
            return;
        }
        let (state, why) = match answer {
            Ok(registration) => {
                self.failures = 0;
                let answer = match registration.state {
                    RegistrationState::Pending => (LinkState::Pending, None),
                    RegistrationState::Accepted => (LinkState::Accepted, None),
                    RegistrationState::Rejected => (
                        LinkState::Refused,
                        Some(problem::refused(asked, &registration)),
                    ),
                };
                self.registration = Some(registration);
                answer
            }
            Err(failure) => {
                self.failures = self.failures.saturating_add(1);
                let (state, why) = problem::failed(asked, &failure);
                (state, Some(why))
            }
        };
        if state != self.state {
            self.since = now;
        }
        self.state = state;
        self.why = why;
    }

    /// How long to wait before the next question.
    fn pause(&self, pauses: &Pauses) -> Duration {
        if self.to_ask().is_none() {
            // This only looks at the settings again.
            return pauses.settled;
        }
        match self.state {
            LinkState::Contacting => Duration::ZERO,
            LinkState::Pending => pauses.pending,
            LinkState::None
            | LinkState::Accepted
            | LinkState::Refused
            | LinkState::OtherCertificate => pauses.settled,
            LinkState::Unreachable => {
                let doubled = self.failures.saturating_sub(1).min(10);
                pauses
                    .retry_first
                    .saturating_mul(1 << doubled)
                    .min(pauses.retry_most)
            }
        }
    }

    fn view(&self) -> LinkView {
        LinkView {
            address: self.target.as_ref().map(|target| target.address.clone()),
            fingerprint: self
                .target
                .as_ref()
                .map(|target| target.fingerprint.clone()),
            state: self.state,
            since: self.since,
            registration: self.registration.clone(),
            why: self.why.clone(),
        }
    }
}

/// What the routes and the work share. Only the work asks the management server for the
/// registration; the routes change the settings, start the link anew and watch it.
#[derive(Clone)]
struct Shared {
    node: Node,
    link: Arc<watch::Sender<Link>>,
}

impl Shared {
    fn new(node: &Node) -> Self {
        let link = Link::new(Target::of(&node.settings()), now());
        Self {
            node: node.clone(),
            link: Arc::new(watch::Sender::new(link)),
        }
    }

    /// Starts anew when the settings name another management server than the link. A route that
    /// was cut off after it had changed the settings is made up for in this way.
    fn follow_settings(&self) {
        self.link.send_if_modified(|link| {
            let target = Target::of(&self.node.settings());
            let changed = target != link.target;
            if changed {
                *link = Link::new(target, now());
            }
            changed
        });
    }

    /// Starts anew with the management server of the settings, also when it is the same one.
    fn start_anew(&self) {
        self.link
            .send_modify(|link| *link = Link::new(Target::of(&self.node.settings()), now()));
    }

    fn answered(&self, asked: &Target, answer: Result<Server, ClientError>) {
        self.link
            .send_modify(|link| link.answered(asked, answer, now()));
    }

    fn view(&self) -> LinkView {
        self.link.borrow().view()
    }
}

/// Seconds since 1970; a clock before that counts as 1970.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use bh_config::Management;
    use bh_model::service::ServiceKind;

    use super::*;
    use testing::{other_certificate, registration, target, unreachable};

    fn asked(answers: Vec<Result<Server, ClientError>>) -> Link {
        let mut link = Link::new(Some(target()), 0);
        for (second, answer) in (1..).zip(answers) {
            link.answered(&target(), answer, second);
        }
        link
    }

    #[test]
    fn every_answer_has_its_state_and_its_pause() {
        use RegistrationState::{Accepted, Pending, Rejected};
        let cases = [
            (Ok(registration(Pending)), LinkState::Pending, 5),
            (Ok(registration(Accepted)), LinkState::Accepted, 30),
            (Ok(registration(Rejected)), LinkState::Refused, 30),
            (Err(unreachable()), LinkState::Unreachable, 5),
            (Err(other_certificate()), LinkState::OtherCertificate, 30),
        ];
        for (answer, state, seconds) in cases {
            let link = asked(vec![answer]);
            assert_eq!(link.state, state);
            let pause = link.pause(&Pauses::default());
            assert_eq!(pause, Duration::from_secs(seconds), "{state:?}");
            let fine = matches!(state, LinkState::Pending | LinkState::Accepted);
            assert_eq!(link.why.is_none(), fine, "{state:?}");
        }
    }

    #[test]
    fn a_new_link_asks_at_once_and_one_without_a_target_rests() {
        let link = Link::new(Some(target()), 0);
        assert_eq!(link.state, LinkState::Contacting);
        assert_eq!(link.pause(&Pauses::default()), Duration::ZERO);
        let link = Link::new(None, 0);
        assert_eq!(link.state, LinkState::None);
        assert!(link.pause(&Pauses::default()) > Duration::ZERO);
    }

    #[test]
    fn the_pause_grows_to_its_upper_end_and_starts_again_after_an_answer() {
        let mut link = Link::new(Some(target()), 0);
        let mut seconds = Vec::new();
        for _ in 0..6 {
            link.answered(&target(), Err(unreachable()), 1);
            seconds.push(link.pause(&Pauses::default()).as_secs());
        }
        assert_eq!(seconds, [5, 10, 20, 40, 60, 60]);
        link.failures = u32::MAX;
        link.answered(&target(), Err(unreachable()), 1);
        assert_eq!(link.pause(&Pauses::default()).as_secs(), 60);

        let accepted = registration(RegistrationState::Accepted);
        link.answered(&target(), Ok(accepted), 2);
        link.answered(&target(), Err(unreachable()), 3);
        assert_eq!(link.pause(&Pauses::default()).as_secs(), 5);
    }

    #[test]
    fn a_state_keeps_its_beginning_and_a_failure_keeps_the_registration() {
        let accepted = || Ok(registration(RegistrationState::Accepted));
        let link = asked(vec![accepted(), accepted()]);
        assert_eq!(link.since, 1);
        let link = asked(vec![accepted(), Err(unreachable()), Err(unreachable())]);
        assert_eq!((link.state, link.since), (LinkState::Unreachable, 2));
        assert!(link.registration.is_some());
    }

    #[test]
    fn an_answer_of_a_former_management_server_changes_nothing() {
        let former = Target {
            address: "192.0.2.11:7443".to_owned(),
            ..target()
        };
        for current in [Some(target()), None] {
            let mut link = Link::new(current, 0);
            let before = link.view();
            let accepted = registration(RegistrationState::Accepted);
            link.answered(&former, Ok(accepted), 1);
            assert_eq!(link.view(), before);
        }
    }

    #[test]
    fn only_an_ipv4_address_with_a_port_is_an_address() {
        for good in ["192.0.2.10:7443", "127.0.0.1:1", "198.51.100.7:65535"] {
            assert_eq!(check_address(good), Ok(()), "{good}");
        }
        for bad in [
            "",
            "192.0.2.10",
            "192.0.2.10:",
            "192.0.2.10:0",
            "192.0.2.10:65536",
            "192.0.2.10:+80",
            "192.0.2.10:7443/",
            "192.0.2:7443",
            "192.0.2.256:7443",
            " 192.0.2.10:7443",
            "vms.example:7443",
            "localhost:7443",
            "[2001:db8::1]:7443",
            "2001:db8::1",
            "https://192.0.2.10:7443",
        ] {
            let problem = check_address(bad).unwrap_err();
            assert_eq!(problem.code, "management.address_not_ipv4", "{bad}");
            assert_eq!(problem.values["given"], bad);
        }
    }

    #[test]
    fn a_host_name_in_the_settings_is_never_asked() {
        let named = Target {
            address: "vms.example:7443".to_owned(),
            ..target()
        };
        let link = Link::new(Some(named), 0);
        assert_eq!(link.state, LinkState::Unreachable);
        assert_eq!(link.to_ask(), None);
        assert_eq!(link.pause(&Pauses::default()), Pauses::default().settled);
        let view = link.view();
        assert_eq!(view.address.unwrap(), "vms.example:7443");
        assert_eq!(view.why.unwrap().code, "management.address_not_ipv4");
    }

    #[test]
    fn an_address_that_was_never_contacted_is_no_target() {
        let mut settings = Settings::defaults(ServiceKind::Recording);
        assert_eq!(Target::of(&settings), None);
        settings.management = Some(Management {
            address: target().address,
            fingerprint: None,
        });
        assert_eq!(Target::of(&settings), None);
        settings.management = Some(Management {
            address: target().address,
            fingerprint: Some(target().fingerprint),
        });
        assert_eq!(Target::of(&settings), Some(target()));
    }

    #[test]
    fn the_view_is_json_with_every_field() {
        let json = serde_json::to_string(&Link::new(None, 7).view()).unwrap();
        assert_eq!(
            json,
            r#"{"address":null,"fingerprint":null,"state":"none","since":7,"registration":null,"why":null}"#
        );
        let view = asked(vec![Err(other_certificate())]).view();
        let json = serde_json::to_string(&view).unwrap();
        assert!(json.contains(r#""state":"other_certificate""#), "{json}");
        assert_eq!(serde_json::from_str::<LinkView>(&json).unwrap(), view);
    }
}
