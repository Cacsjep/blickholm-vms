//! The system as the page shows it: this management server with its parts, the recording servers,
//! and what a user decides about them.

use bh_http::{Access, Method, Request, Response};
use bh_model::error::ApiError;
use bh_model::id::{ServerId, SiteId};
use bh_model::server::Server;
use bh_model::service::ServiceInfo;
use bh_node::{Node, Part, Service};
use serde::{Deserialize, Serialize};

use crate::database::Database;
use crate::registration::Registrations;
use crate::session::user_name;
use crate::with;

#[derive(Clone)]
struct System {
    node: Node,
    database: Database,
    registrations: Registrations,
}

/// The answer of `GET /api/system`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemView {
    pub management: ManagementServer,
    /// In the order of their names.
    pub servers: Vec<Server>,
    /// Why `servers` is empty although there may be some.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servers_error: Option<ApiError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagementServer {
    pub info: ServiceInfo,
    /// Seconds since 1970.
    pub running_since: u64,
    pub parts: Vec<Part>,
}

/// The body of accepting a server, which may also be left out.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Accept {
    /// Needed only when there are several sites.
    #[serde(default)]
    site: Option<SiteId>,
}

pub fn add(node: &Node, database: &Database, registrations: &Registrations, service: &mut Service) {
    let this = System {
        node: node.clone(),
        database: database.clone(),
        registrations: registrations.clone(),
    };
    service
        .routes()
        .route(
            Method::Get,
            "/api/system",
            Access::User,
            "Shows the management server with its parts and every recording server.",
            with(&this, show),
        )
        .route(
            Method::Post,
            "/api/servers/{id}/accept",
            Access::User,
            "Accepts a recording server into a site, which has to be named when there are several.",
            with(&this, accept),
        )
        .route(
            Method::Post,
            "/api/servers/{id}/refuse",
            Access::User,
            "Refuses a recording server, also one that was accepted.",
            with(&this, refuse),
        )
        .route(
            Method::Delete,
            "/api/servers/{id}",
            Access::User,
            "Forgets a recording server, which may then ask again.",
            with(&this, delete),
        );
}

async fn show(this: System, _: Request) -> Response {
    let (servers, servers_error) = match servers(&this.database).await {
        Ok(servers) => (servers, None),
        Err(why) => (Vec::new(), Some(why)),
    };
    Response::json(&SystemView {
        management: ManagementServer {
            info: this.node.info(),
            running_since: this.node.running_since(),
            parts: this.node.health().parts(),
        },
        servers,
        servers_error,
    })
}

async fn servers(database: &Database) -> Result<Vec<Server>, ApiError> {
    database.state()?.servers().await.map_err(|problem| {
        bh_log::warn!("The recording servers could not be read: {problem}");
        problem.api_error()
    })
}

async fn accept(this: System, request: Request) -> Result<Response, Response> {
    let (id, by) = (id(&request)?, user_name(&request)?);
    let wanted = if request.body().is_empty() {
        Accept::default()
    } else {
        request.json::<Option<Accept>>()?.unwrap_or_default()
    };
    let server = this.registrations.accept(id, wanted.site, by).await?;
    Ok(Response::json(&server))
}

async fn refuse(this: System, request: Request) -> Result<Response, Response> {
    let (id, by) = (id(&request)?, user_name(&request)?);
    let server = this.registrations.refuse(id, by).await?;
    Ok(Response::json(&server))
}

async fn delete(this: System, request: Request) -> Result<Response, Response> {
    let (id, by) = (id(&request)?, user_name(&request)?);
    this.registrations.remove(id, by).await?;
    Ok(Response::empty())
}

fn id(request: &Request) -> Result<ServerId, Response> {
    ServerId::parse(request.value("id").unwrap_or_default()).map_err(Response::from)
}

#[cfg(test)]
mod tests {
    use bh_model::service::ServiceKind;

    use super::*;
    use crate::testing::{Browser, Folder, Running, open};

    const SERVER: &str = "/api/servers/0f8fad5b-d9cb-469f-a165-70867728950e";

    #[tokio::test]
    async fn who_is_not_signed_in_sees_and_changes_nothing() {
        let running = Running::start(None, crate::features).await;
        let mut browser = Browser::new(&running);
        let (accept, refuse) = (format!("{SERVER}/accept"), format!("{SERVER}/refuse"));
        for (method, path) in [
            ("GET", "/api/system"),
            ("POST", accept.as_str()),
            ("POST", refuse.as_str()),
            ("DELETE", SERVER),
        ] {
            let answer = browser.call(method, path, None).await;
            let expected = (401, "session.none".to_owned());
            assert_eq!(answer.refusal(), expected, "{method} {path}");
        }
        running.end().await;
    }

    #[tokio::test]
    async fn without_a_database_the_servers_are_missing_with_the_reason() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let database = crate::database::add(&node, &mut Service::new());
        let why = servers(&database).await.unwrap_err();
        assert_eq!(why.code, "database.not_set");
    }
}
