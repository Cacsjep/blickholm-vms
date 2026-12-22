//! How recording servers join: one asks and is stored as pending, an administrator accepts it
//! once, and from then on it is recognised by the certificate it showed. The rules are those of
//! `bh-model`.

mod queue;
mod rules;
mod steps;

use bh_http::{Access, Method, Request, Response};
use bh_model::fingerprint::Fingerprint;
use bh_model::id::{ServerId, SiteId};
use bh_model::registration::RegistrationRequest;
use bh_model::server::{Decision, Server};
use bh_node::{Node, Service};

use crate::database::Database;
use crate::session;
use crate::with;
use queue::Queue;

pub use steps::{Asked, accept, accepted, ask, decide, remove};

/// Whoever reaches the port may ask, so what nobody has decided about yet has an upper end.
pub const MAX_PENDING: usize = 1000;

/// What the feature that shows the servers needs to decide about them. Clones are the same one.
#[derive(Clone)]
pub struct Registrations {
    database: Database,
    /// Every change goes through here, so that no two run at the same time.
    changes: Queue,
}

pub fn add(node: &Node, database: &Database, service: &mut Service) -> Registrations {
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
        );
    this
}

impl Registrations {
    /// [`accept`] in its turn.
    pub(crate) async fn accept(
        self,
        id: ServerId,
        site: Option<SiteId>,
        by: String,
    ) -> Result<Server, Response> {
        let database = self.database;
        let work = async move { accept(&database.get()?, &id, site, &by).await };
        self.changes.run(work).await?
    }

    /// Refuses a server in its turn, see [`decide`].
    pub(crate) async fn refuse(self, id: ServerId, by: String) -> Result<Server, Response> {
        let database = self.database;
        let work = async move { decide(&database.get()?, &id, Decision::Reject, &by).await };
        self.changes.run(work).await?
    }

    /// [`remove`] in its turn.
    pub(crate) async fn remove(self, id: ServerId, by: String) -> Result<(), Response> {
        let database = self.database;
        let work = async move { remove(&database.get()?, &id, &by).await };
        self.changes.run(work).await?
    }
}

async fn post(this: Registrations, request: Request) -> Result<Response, Response> {
    let shown = shown(&request)?;
    let said: RegistrationRequest = request.json()?;
    rules::check_version(said.version()).map_err(|why| Response::from_error(400, why))?;
    let address = rules::seen_address(session::address(request.caller()), said.address())
        .map_err(|why| Response::from_error(400, why))?;
    let version = said.version().to_owned();
    let wanted = RegistrationRequest::new(said.name().clone(), said.role(), address, version)?;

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
        Response::created(&asked.server)
    } else {
        Response::json(&asked.server)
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

#[cfg(test)]
mod tests {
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
            .post_json::<_, Server>(address, "/api/registrations", &request, &trust)
            .await;
        let mut refusals = vec![refused(asked)];
        for path in ["/api/registrations/self", "/api/servers/self"] {
            let answer = peer.client().get_json::<Value>(address, path, &trust).await;
            refusals.push(refused(answer));
        }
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
}
