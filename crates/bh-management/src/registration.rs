//! How recording servers join: one asks and is stored as pending, an administrator accepts it
//! once, and from then on it is recognised by the certificate it showed. The rules are those of
//! `bh-model`.

mod queue;
mod rules;
mod steps;

use bh_http::{Access, Method, Request, Response};
use bh_model::fingerprint::Fingerprint;
use bh_model::id::ServerId;
use bh_model::registration::{Decision, RegistrationRequest};
use bh_node::{Node, Service};

use crate::database::Database;
use crate::with;
use queue::Queue;

pub use steps::{Asked, accepted, ask, decide, remove};

/// Whoever reaches the port may ask, so what nobody has decided about yet has an upper end.
pub const MAX_PENDING: usize = 1000;

#[derive(Clone)]
struct Registrations {
    database: Database,
    /// Every change goes through here, so that no two run at the same time.
    changes: Queue,
}

pub fn add(node: &Node, database: &Database, service: &mut Service) {
    let (changes, jobs) = queue::new();
    let stop = node.stop().clone();
    let work = queue::work(jobs, async move { stop.wait().await });
    service.work("registrations", work);
    let this = Registrations {
        database: database.clone(),
        changes,
    };
    service
        .routes()
        .route(
            Method::Post,
            "/api/registrations",
            Access::Peer,
            "Asks to join, or says again who is asking, and answers how the registration stands.",
            with(&this, post),
        )
        .route(
            Method::Get,
            "/api/registrations/self",
            Access::Peer,
            "Shows the caller its own registration.",
            with(&this, show_own),
        )
        .route(
            Method::Get,
            "/api/servers/self",
            Access::Peer,
            "Shows an accepted recording server its registration and refuses every other caller.",
            with(&this, show_accepted),
        )
        .route(
            Method::Get,
            "/local/registrations",
            Access::Local,
            "Lists the recording servers that asked to join.",
            with(&this, list),
        )
        .route(
            Method::Post,
            "/local/registrations/{id}/accept",
            Access::LocalAdmin,
            "Accepts a recording server.",
            with(&this, accept),
        )
        .route(
            Method::Post,
            "/local/registrations/{id}/refuse",
            Access::LocalAdmin,
            "Refuses a recording server, also one that was accepted.",
            with(&this, refuse),
        )
        .route(
            Method::Delete,
            "/local/registrations/{id}",
            Access::LocalAdmin,
            "Forgets a recording server, which may then ask again.",
            with(&this, delete),
        );
}

async fn post(this: Registrations, request: Request) -> Result<Response, Response> {
    let shown = shown(&request)?;
    let wanted: RegistrationRequest = request.json()?;
    rules::check_version(wanted.version()).map_err(|why| Response::from_error(400, why))?;

    // A waiting server asks again and again. While nothing changes, that needs no turn.
    let known = steps::find(&this.database.get()?, &shown).await?;
    if let Some(known) = known
        && rules::updated(&known, &wanted) == known
    {
        return Ok(Response::json(&known));
    }

    let database = this.database;
    let work = async move { ask(&database.get()?, &shown, &wanted, MAX_PENDING).await };
    let asked = this.changes.run(work).await??;
    Ok(if asked.is_new {
        Response::created(&asked.registration)
    } else {
        Response::json(&asked.registration)
    })
}

async fn show_own(this: Registrations, request: Request) -> Result<Response, Response> {
    let shown = shown(&request)?;
    let known = steps::find(&this.database.get()?, &shown).await?;
    known
        .map(|known| Response::json(&known))
        .ok_or_else(|| Response::from_error(404, rules::unknown()))
}

async fn show_accepted(this: Registrations, request: Request) -> Result<Response, Response> {
    let shown = shown(&request)?;
    let server = accepted(&this.database.get()?, &shown).await?;
    Ok(Response::json(&server))
}

async fn list(this: Registrations, _: Request) -> Result<Response, Response> {
    let all = steps::all(&this.database.get()?).await?;
    Ok(Response::json(&all))
}

async fn accept(this: Registrations, request: Request) -> Result<Response, Response> {
    decided(this, request, Decision::Accept).await
}

async fn refuse(this: Registrations, request: Request) -> Result<Response, Response> {
    decided(this, request, Decision::Reject).await
}

async fn decided(
    this: Registrations,
    request: Request,
    decision: Decision,
) -> Result<Response, Response> {
    let id = id(&request)?;
    let database = this.database;
    let work = async move { decide(&database.get()?, &id, decision).await };
    let changed = this.changes.run(work).await??;
    Ok(Response::json(&changed))
}

async fn delete(this: Registrations, request: Request) -> Result<Response, Response> {
    let id = id(&request)?;
    let database = this.database;
    let work = async move { remove(&database.get()?, &id).await };
    this.changes.run(work).await??;
    Ok(Response::empty())
}

/// The certificate the caller proved to own. What the body says about it does not count.
fn shown(request: &Request) -> Result<Fingerprint, Response> {
    // The router lets nobody without one into a `Peer` route.
    request.caller().fingerprint().cloned().ok_or_else(|| {
        Response::error(
            403,
            "http.certificate_needed",
            "This is for other Blickholm servers only: the caller must show its certificate.",
        )
    })
}

fn id(request: &Request) -> Result<ServerId, Response> {
    ServerId::parse(request.value("id").unwrap_or_default()).map_err(Response::from)
}

#[cfg(test)]
mod tests {
    use bh_model::registration::Registration;
    use bh_model::service::{HostName, RecordingRole, ServiceKind};
    use bh_tls::Trust;
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::{Folder, Running, open, refused};

    #[tokio::test]
    async fn without_a_database_every_route_says_why() {
        let running = Running::start(None, crate::features).await;
        let folder = Folder::new();
        let peer = open(ServiceKind::Recording, &folder);
        let (address, trust) = (running.address.as_str(), Trust::FirstContact);
        let request = RegistrationRequest::new(
            HostName::parse("rec-01.vms.example").unwrap(),
            RecordingRole::Active,
            "192.0.2.7:7444".to_owned(),
            "0.1.0".to_owned(),
        )
        .unwrap();
        let asked = peer
            .client()
            .post_json::<_, Registration>(address, "/api/registrations", &request, &trust)
            .await;
        let mut refusals = vec![refused(asked)];
        for path in ["/api/registrations/self", "/api/servers/self"] {
            let answer = peer.client().get_json::<Value>(address, path, &trust).await;
            refusals.push(refused(answer));
        }
        let listed = running.client.get_json::<Value>("/local/registrations");
        refusals.push(refused(listed.await));
        for (status, error) in refusals {
            assert_eq!((status, error.code.as_str()), (503, "database.not_set"));
        }
        running.end().await;
    }

    #[tokio::test]
    async fn a_request_that_breaks_a_rule_is_a_400() {
        let running = Running::start(None, crate::features).await;
        let folder = Folder::new();
        let peer = open(ServiceKind::Recording, &folder);
        let cases = [
            ("192.0.2.7", "0.1.0", "http.bad_json"),
            ("192.0.2.7:7444", "a b", "registration.version_invalid"),
        ];
        for (address, version, code) in cases {
            let body = json!({
                "name": "rec-01", "role": "active", "address": address, "version": version
            });
            let (to, path) = (running.address.as_str(), "/api/registrations");
            let answer = peer
                .client()
                .post_json::<_, Value>(to, path, &body, &Trust::FirstContact)
                .await;
            let (status, error) = refused(answer);
            assert_eq!((status, error.code.as_str()), (400, code));
        }
        running.end().await;
    }

    #[tokio::test]
    async fn deciding_is_not_possible_over_the_network() {
        let running = Running::start(None, crate::features).await;
        let folder = Folder::new();
        let peer = open(ServiceKind::Recording, &folder);
        let path = "/local/registrations/0f8fad5b-d9cb-469f-a165-70867728950e/accept";
        let answer = peer
            .client()
            .post_json::<_, Value>(&running.address, path, &(), &Trust::FirstContact)
            .await;
        assert_eq!(refused(answer).0, 404);

        let local = running.client.post_json::<_, Value>(path, &()).await;
        let (status, error) = refused(local);
        // It depends on whether the tests run as administrator.
        let expected = if status == 403 {
            "http.administrator_needed"
        } else {
            "database.not_set"
        };
        assert_eq!(error.code, expected);
        running.end().await;
    }
}
