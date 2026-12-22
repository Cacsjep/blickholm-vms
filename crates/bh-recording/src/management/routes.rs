//! The routes of the tray app: showing, setting and forgetting the management server.

use std::time::Duration;

use bh_config::Management;
use bh_http::{Access, Method, Request, Response, Router};
use bh_node::settings_refused;
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use super::{LinkState, LinkView, Shared, Target, check_address, problem, work};

const PATH: &str = "/local/management";
/// How long a change waits for the first word on the registration. After it the answer says that
/// the management server is still being contacted, which is true.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);

/// The body of `PUT /local/management`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagementChange {
    /// The IPv4 address and the port, such as `192.0.2.10:7443`.
    pub address: String,
    /// The confirmation that a management server at another address, or with another certificate
    /// than the remembered one, takes the place of the current one.
    #[serde(default)]
    pub replace: bool,
}

pub(super) fn add(shared: &Shared, router: &mut Router) {
    router
        .route(
            Method::Get,
            PATH,
            Access::Local,
            "Shows the management server and how the link to it is.",
            handler(
                shared,
                |shared, _| async move { Response::json(&shared.view()) },
            ),
        )
        .route(
            Method::Put,
            PATH,
            Access::LocalAdmin,
            "Contacts a management server, remembers it and registers there.",
            handler(shared, put),
        )
        .route(
            Method::Delete,
            PATH,
            Access::LocalAdmin,
            "Forgets the management server.",
            handler(shared, |shared, _| async move {
                let view = forget(&shared).await?;
                Ok::<_, Response>(Response::json(&view))
            }),
        );
}

/// Like [`bh_node::Node::handler`], for a handler that needs the link too.
fn handler<H, Fut>(
    shared: &Shared,
    handler: H,
) -> impl Fn(Request) -> Fut + Send + Sync + 'static + use<H, Fut>
where
    H: Fn(Shared, Request) -> Fut + Send + Sync + 'static,
    Fut: Future + Send + 'static,
{
    let shared = shared.clone();
    move |request| handler(shared.clone(), request)
}

async fn put(shared: Shared, request: Request) -> Result<Response, Response> {
    let wanted: ManagementChange = request.json()?;
    Ok(Response::json(&set(&shared, &wanted).await?))
}

async fn set(shared: &Shared, wanted: &ManagementChange) -> Result<LinkView, Response> {
    let node = &shared.node;
    let address = wanted.address.trim().to_owned();
    check_address(&address).map_err(|problem| Response::from_error(400, problem))?;
    // Replacing needs a confirmation only where there is something to replace.
    let current = Target::of(&node.settings()).filter(|_| !wanted.replace);
    // A host name from before has to give way to an address; the certificate below still tells
    // whether it is the same server.
    if let Some(current) = &current
        && check_address(&current.address).is_ok()
        && current.address != address
    {
        let problem = problem::other_address(current, &address);
        return Err(Response::from_error(409, problem));
    }

    let shown = work::contact(node, &address)
        .await
        .map_err(|problem| Response::from_error(502, problem))?;
    if let Some(current) = current
        && current.fingerprint != shown
    {
        let asked = Target { address, ..current };
        let problem = problem::other_certificate(&asked, &shown);
        return Err(Response::from_error(409, problem));
    }

    let line = format!("The management server is now {address} with the certificate {shown}.");
    let management = Management {
        address,
        fingerprint: Some(shown),
    };
    node.change_settings(move |settings| settings.management = Some(management))
        .await
        .map_err(|problem| settings_refused(&problem))?;
    bh_log::info!("{line}");

    let mut news = shared.link.subscribe();
    shared.start_anew();
    let first_word = async {
        let _ = news
            .wait_for(|link| link.state != LinkState::Contacting)
            .await;
    };
    // Late is no error: the work goes on asking, and the view says so.
    let _ = timeout(ANSWER_LIMIT, first_word).await;
    Ok(shared.view())
}

async fn forget(shared: &Shared) -> Result<LinkView, Response> {
    let former = shared.node.settings().management;
    shared
        .node
        .change_settings(|settings| settings.management = None)
        .await
        .map_err(|problem| settings_refused(&problem))?;
    if let Some(former) = former {
        bh_log::info!("The management server {} was forgotten.", former.address);
    }
    shared.follow_settings();
    Ok(shared.view())
}

#[cfg(test)]
mod tests {
    use bh_model::error::ApiError;
    use bh_model::registration::RegistrationState;
    use bh_model::service::ServiceKind;
    use tokio::net::TcpListener;

    use super::super::Pauses;
    use super::super::testing::{Fake, Linked, fast, serve_recording, soon};
    use super::*;

    fn change(address: &str, replace: bool) -> ManagementChange {
        ManagementChange {
            address: address.to_owned(),
            replace,
        }
    }

    /// The status and the error of a change that was refused.
    async fn refusal(linked: &Linked, address: &str) -> (u16, ApiError) {
        let refused = soon(set(&linked.shared, &change(address, false))).await;
        let refused = refused.unwrap_err();
        let problem = serde_json::from_slice(refused.body()).unwrap();
        (refused.status(), problem)
    }

    #[tokio::test]
    async fn the_first_contact_is_remembered_and_registers() {
        let fake = Fake::start(ServiceKind::Management).await;
        // The long pauses show that the answer does not wait for one.
        let linked = Linked::with(Pauses::default());
        let typed = format!(" {} ", fake.address);
        let view = soon(set(&linked.shared, &change(&typed, false))).await;
        let view = view.unwrap();
        assert_eq!(view.state, LinkState::Pending);
        assert_eq!(view.address.as_ref(), Some(&fake.address));
        assert_eq!(view.fingerprint.as_ref(), Some(&fake.fingerprint));
        assert_eq!(
            view.registration.unwrap().fingerprint,
            linked.shared.node.fingerprint()
        );
        let kept = linked.shared.node.settings().management.unwrap();
        assert_eq!(kept.address, fake.address);
        assert_eq!(kept.fingerprint.as_ref(), Some(&fake.fingerprint));

        // The same address again asks again, without a confirmation.
        fake.answers(Ok(RegistrationState::Accepted));
        let again = soon(set(&linked.shared, &change(&fake.address, false))).await;
        assert_eq!(again.unwrap().state, LinkState::Accepted);
    }

    #[tokio::test]
    async fn a_failed_registration_still_remembers_the_server() {
        let fake = Fake::start(ServiceKind::Management).await;
        fake.answers(Err(ApiError::new("database.unreachable", "No database.")));
        let linked = Linked::with(fast());
        let view = soon(set(&linked.shared, &change(&fake.address, false))).await;
        let view = view.unwrap();
        assert_eq!(view.state, LinkState::Unreachable);
        assert_eq!(view.why.unwrap().code, "management.answered_with_error");
        assert!(linked.shared.node.settings().management.is_some());
    }

    #[tokio::test]
    async fn a_wrong_address_is_400_and_a_failed_contact_502_and_nothing_is_saved() {
        let linked = Linked::with(fast());
        for wrong in ["vms.example:7443", "[2001:db8::1]:7443", "192.0.2.10"] {
            let (status, problem) = refusal(&linked, wrong).await;
            assert_eq!(status, 400);
            assert_eq!(problem.code, "management.address_not_ipv4");
        }

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed = listener.local_addr().unwrap().to_string();
        drop(listener);
        let (status, problem) = refusal(&linked, &closed).await;
        assert_eq!(status, 502);
        assert!(problem.code.starts_with("client."), "{problem:?}");
        assert_eq!(problem.values["address"], closed);

        let recording = Fake::start(ServiceKind::Recording).await;
        let (status, problem) = refusal(&linked, &recording.address).await;
        assert_eq!(status, 502);
        assert_eq!(problem.code, "management.not_a_management_server");

        assert_eq!(linked.shared.node.settings().management, None);
        assert_eq!(linked.shared.view().state, LinkState::None);
    }

    #[tokio::test]
    async fn another_address_needs_a_confirmation() {
        let old = Fake::start(ServiceKind::Management).await;
        let new = Fake::start(ServiceKind::Management).await;
        let linked = Linked::to(&old).await;
        let (status, problem) = refusal(&linked, &new.address).await;
        assert_eq!(status, 409);
        assert_eq!(problem.code, "management.other_address");
        assert_eq!(problem.values["address"], old.address);
        assert_eq!(linked.shared.view().address.as_ref(), Some(&old.address));

        let view = soon(set(&linked.shared, &change(&new.address, true))).await;
        let view = view.unwrap();
        assert_eq!(view.address.as_ref(), Some(&new.address));
        assert_eq!(view.fingerprint.as_ref(), Some(&new.fingerprint));
    }

    #[tokio::test]
    async fn an_address_takes_the_place_of_a_host_name_of_the_same_server() {
        let fake = Fake::start(ServiceKind::Management).await;
        let other = Fake::start(ServiceKind::Management).await;
        let linked = Linked::with(fast());
        linked
            .remember_at("vms.example:7443", &fake.fingerprint)
            .await;
        let (status, problem) = refusal(&linked, &other.address).await;
        assert_eq!(status, 409);
        assert_eq!(problem.code, "management.other_certificate");
        assert_eq!(problem.values["address"], other.address);

        let view = soon(set(&linked.shared, &change(&fake.address, false))).await;
        assert_eq!(view.unwrap().state, LinkState::Pending);
    }

    #[tokio::test]
    async fn another_certificate_needs_a_confirmation() {
        let fake = Fake::start(ServiceKind::Management).await;
        let linked = Linked::to(&fake).await;
        let shown = fake.change_certificate();
        let (status, problem) = refusal(&linked, &fake.address).await;
        assert_eq!(status, 409);
        assert_eq!(problem.code, "management.other_certificate");
        assert_eq!(problem.values["expected"], fake.fingerprint.to_string());

        let view = soon(set(&linked.shared, &change(&fake.address, true))).await;
        let view = view.unwrap();
        assert_eq!(view.fingerprint, Some(shown));
        assert_eq!(view.state, LinkState::Pending);
    }

    #[tokio::test]
    async fn forgetting_clears_settings_and_state() {
        let fake = Fake::start(ServiceKind::Management).await;
        let linked = Linked::to(&fake).await;
        linked.reaches(LinkState::Pending).await;
        let view = forget(&linked.shared).await.unwrap();
        assert_eq!((view.state, view.address), (LinkState::None, None));
        assert_eq!((view.registration, view.why), (None, None));
        assert_eq!(linked.shared.node.settings().management, None);
        linked.part_has("management.not_set").await;
        // Nothing left to forget is no error.
        assert!(forget(&linked.shared).await.is_ok());
    }

    #[test]
    fn only_an_administrator_changes_the_link() {
        let mut router = Router::new();
        let (shared, _folder) = super::super::testing::shared();
        add(&shared, &mut router);
        let found: Vec<_> = router
            .describe()
            .into_iter()
            .map(|route| (route.method, route.path, route.access))
            .collect();
        let expected = [
            (Method::Get, Access::Local),
            (Method::Put, Access::LocalAdmin),
            (Method::Delete, Access::LocalAdmin),
        ]
        .map(|(method, access)| (method, PATH.to_owned(), access));
        assert_eq!(found, expected);
    }

    #[test]
    fn replace_is_left_out_or_said() {
        let read = |json| serde_json::from_str::<ManagementChange>(json);
        let plain = read(r#"{"address":"192.0.2.10:7443"}"#).unwrap();
        assert_eq!(plain, change("192.0.2.10:7443", false));
        assert!(
            read(r#"{"address":"192.0.2.10:1","replace":true}"#)
                .unwrap()
                .replace
        );
        assert!(read(r#"{"address":"192.0.2.10:1","force":true}"#).is_err());
    }

    #[tokio::test]
    async fn the_whole_service_shows_the_link() {
        let (client, node, _folder, task) = serve_recording().await;
        let view: LinkView = client.get_json(PATH).await.unwrap();
        assert_eq!(view.state, LinkState::None);
        node.stop().request();
        soon(task).await.unwrap();
    }
}
