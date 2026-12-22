//! Asking the management server: the first contact, and the link kept alive in the background.

use std::time::Duration;

use bh_http::ClientError;
use bh_model::error::{ApiError, ModelError};
use bh_model::fingerprint::Fingerprint;
use bh_model::registration::RegistrationRequest;
use bh_model::server::Server;
use bh_model::service::{ServiceInfo, ServiceKind};
use bh_node::Node;
use bh_tls::Trust;
use tokio::time::{sleep, timeout};

use super::{Pauses, Shared, Target, problem};

/// Somebody waits in front of the tray app, whose own call ends after 30 seconds.
const CONTACT_LIMIT: Duration = Duration::from_secs(10);

/// Asks an address for the first time and returns the certificate it showed, when a management
/// server answers there.
pub(super) async fn contact(node: &Node, address: &str) -> Result<Fingerprint, ApiError> {
    let asking = node
        .client()
        .get_json::<ServiceInfo>(address, "/api/info", &Trust::FirstContact);
    let answer = timeout(CONTACT_LIMIT, asking).await.unwrap_or_else(|_| {
        Err(ClientError::TimedOut {
            to: address.to_owned(),
            connected: true,
        })
    });
    match answer {
        Ok((info, shown)) if info.kind() == ServiceKind::Management => Ok(shown),
        Ok(_) => Err(problem::not_management(
            address,
            "it is a Blickholm recording server",
        )),
        Err(failure) => Err(problem::contact(address, &failure)),
    }
}

/// Keeps the link alive until the service stops, and says in the health how it is.
pub(super) async fn keep(shared: Shared, pauses: Pauses) {
    let mut news = shared.link.subscribe();
    loop {
        shared.follow_settings();
        // Every change up to here is seen with this, so only a later one ends the wait below.
        let link = news.borrow_and_update().clone();
        problem::report(shared.node.health(), &link);
        let next = async {
            sleep(link.pause(&pauses)).await;
            match link.to_ask() {
                Some(target) => Some((target, ask(&shared.node, target).await)),
                None => None,
            }
        };
        let answer = tokio::select! {
            biased;
            () = shared.node.stop().wait() => return,
            // The only error is a sender that is gone, and `shared` holds it.
            _ = news.changed() => continue,
            answer = next => answer,
        };
        if let Some((asked, answer)) = answer {
            shared.answered(asked, answer);
        }
    }
}

/// Registers this server, or learns what became of its registration: it is the same question. The
/// client sets the time limit.
async fn ask(node: &Node, target: &Target) -> Result<Server, ClientError> {
    let request = request(node).map_err(|problem| ClientError::BadRequest {
        reason: problem.to_string(),
    })?;
    let trust = Trust::Pinned(target.fingerprint.clone());
    let (registration, _) = node
        .client()
        .post_json(&target.address, "/api/registrations", &request, &trust)
        .await?;
    Ok(registration)
}

fn request(node: &Node) -> Result<RegistrationRequest, ModelError> {
    let info = node.info();
    let role = info.role().ok_or(ModelError::MissingRole)?;
    let address = format!("{}:{}", info.name().as_str(), node.port());
    RegistrationRequest::new(
        info.name().clone(),
        role,
        address,
        info.version().to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use bh_model::registration::RegistrationState;
    use bh_model::service::RecordingRole;
    use bh_node::PartState;

    use super::super::LinkState;
    use super::super::testing::{Fake, Linked, fast, fingerprint, soon};
    use super::*;

    #[tokio::test]
    async fn it_waits_to_be_accepted_and_sees_every_decision() {
        let fake = Fake::start(ServiceKind::Management).await;
        let linked = Linked::to(&fake).await;
        let view = linked.reaches(LinkState::Pending).await;
        let registration = view.registration.unwrap();
        assert_eq!(registration.fingerprint, linked.shared.node.fingerprint());
        linked.part_has("management.waiting").await;

        fake.answers(Ok(RegistrationState::Accepted));
        linked.reaches(LinkState::Accepted).await;
        linked.part_is(|state| *state == PartState::Ok).await;

        fake.answers(Ok(RegistrationState::Rejected));
        let view = linked.reaches(LinkState::Refused).await;
        assert_eq!(view.why.unwrap().code, "management.refused");
        linked.part_has("management.refused").await;
    }

    #[tokio::test]
    async fn it_sends_who_this_server_is() {
        let fake = Fake::start(ServiceKind::Management).await;
        let linked = Linked::to(&fake).await;
        let node = &linked.shared.node;
        node.set_role(RecordingRole::Failover).unwrap();
        linked.shared.start_anew();
        linked.reaches(LinkState::Pending).await;
        let asked = fake.last_request();
        assert_eq!(asked.name(), node.info().name());
        assert_eq!(asked.role(), RecordingRole::Failover);
        assert_eq!(asked.version(), "1.2.3");
        let port = format!(":{}", node.port());
        assert!(asked.address().ends_with(&port), "{}", asked.address());
    }

    #[tokio::test]
    async fn an_error_there_is_shown_and_it_asks_again() {
        let fake = Fake::start(ServiceKind::Management).await;
        let error = ApiError::new("database.unreachable", "No database.");
        fake.answers(Err(error));
        let linked = Linked::to(&fake).await;
        let view = linked.reaches(LinkState::Unreachable).await;
        assert_eq!(view.why.unwrap().values["cause"], "database.unreachable");
        linked.part_has("management.answered_with_error").await;

        fake.answers(Ok(RegistrationState::Pending));
        linked.reaches(LinkState::Pending).await;
    }

    #[tokio::test]
    async fn a_management_server_that_went_away_is_unreachable() {
        let fake = Fake::start(ServiceKind::Management).await;
        let linked = Linked::to(&fake).await;
        linked.reaches(LinkState::Pending).await;
        fake.end().await;
        let view = linked.reaches(LinkState::Unreachable).await;
        assert!(view.registration.is_some());
        let why = view.why.unwrap();
        assert_eq!(why.values["address"], view.address.unwrap());
        assert!(why.code.starts_with("client."), "{why:?}");
    }

    #[tokio::test]
    async fn another_certificate_is_not_trusted() {
        let fake = Fake::start(ServiceKind::Management).await;
        let linked = Linked::to(&fake).await;
        linked.reaches(LinkState::Pending).await;
        let shown = fake.change_certificate();
        let view = linked.reaches(LinkState::OtherCertificate).await;
        assert_eq!(view.why.unwrap().values["shown"], shown.to_string());
        assert_ne!(view.fingerprint.unwrap(), shown);
        linked.part_has("management.other_certificate").await;
    }

    #[tokio::test]
    async fn a_host_name_in_the_settings_is_shown_as_the_reason() {
        let linked = Linked::with(fast());
        linked
            .remember_at("vms.example:7443", &fingerprint("ab"))
            .await;
        linked.part_has("management.address_not_ipv4").await;
    }

    #[tokio::test]
    async fn a_change_wakes_it_and_a_stop_ends_it() {
        let fake = Fake::start(ServiceKind::Management).await;
        // With these pauses only a change or a stop ends a wait within the time of the test.
        let mut linked = Linked::with(Pauses::default());
        linked.part_has("management.not_set").await;
        linked.remember(&fake).await;
        linked.shared.follow_settings();
        linked.reaches(LinkState::Pending).await;
        linked.shared.node.stop().request();
        soon(&mut linked.task).await.unwrap();
    }
}
