//! The settings as the tray app shows them, and changing the port and the role. The settings of
//! the database and of the management server are changed by the service that uses them.

use bh_config::Settings;
use bh_http::{Access, Method, Request, Response, Router};
use bh_model::fingerprint::Fingerprint;
use bh_model::service::RecordingRole;
use serde::{Deserialize, Serialize};

use crate::node::Node;
use crate::port;
use crate::settings::settings_refused;

/// The answer of `GET /local/settings` and of a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsView {
    /// The port of the settings; [`crate::Status`] has the one in use.
    pub port: u16,
    pub restart_needed: bool,
    pub database: Option<DatabaseView>,
    pub management: Option<ManagementView>,
    /// The role of a recording server; a management server has none.
    pub role: Option<RecordingRole>,
}

/// Without the password: everybody at the computer may read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseView {
    pub host: String,
    pub port: u16,
    pub name: String,
    pub user: String,
    pub password_set: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagementView {
    pub address: String,
    pub fingerprint: Option<Fingerprint>,
}

/// The body of `PUT /local/settings/port`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortChange {
    /// Wider than a port, so that 70000 gets an answer about ports and not about JSON.
    pub port: i64,
}

/// The body of `PUT /local/settings/role`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleChange {
    pub role: RecordingRole,
}

impl SettingsView {
    /// Also for a service that answers a change of its own part of the settings.
    pub fn new(settings: &Settings, restart_needed: bool) -> Self {
        Self {
            port: settings.port,
            restart_needed,
            database: settings.database.as_ref().map(|database| DatabaseView {
                host: database.host.clone(),
                port: database.port,
                name: database.name.clone(),
                user: database.user.clone(),
                password_set: !database.password.is_empty(),
            }),
            management: settings
                .management
                .as_ref()
                .map(|management| ManagementView {
                    address: management.address.clone(),
                    fingerprint: management.fingerprint.clone(),
                }),
            role: settings.role,
        }
    }
}

pub(super) fn add(node: &Node, router: &mut Router) {
    router
        .route(
            Method::Get,
            "/local/settings",
            Access::Local,
            "Shows the settings, without the password of the database.",
            node.handler(show),
        )
        .route(
            Method::Put,
            "/local/settings/port",
            Access::LocalAdmin,
            "Changes the network port, which counts after a restart.",
            node.handler(put_port),
        )
        .route(
            Method::Put,
            "/local/settings/role",
            Access::LocalAdmin,
            "Changes the role of a recording server, which counts at once.",
            node.handler(put_role),
        );
}

/// With the role in use, which is active also when the settings name none.
fn view(node: &Node, settings: &Settings, restart_needed: bool) -> SettingsView {
    SettingsView {
        role: node.info().role(),
        ..SettingsView::new(settings, restart_needed)
    }
}

async fn show(node: Node, _: Request) -> Response {
    Response::json(&view(&node, &node.settings(), node.restart_needed()))
}

async fn put_port(node: Node, request: Request) -> Result<Response, Response> {
    let wanted: PortChange = request.json()?;
    Ok(Response::json(&change_port(&node, &wanted).await?))
}

async fn change_port(node: &Node, wanted: &PortChange) -> Result<SettingsView, Response> {
    let port = port::valid(wanted.port).map_err(|problem| Response::from_error(400, problem))?;
    // Tried now: with a port it cannot open the service would not come back from the restart,
    // and then the tray app could not change it any more.
    if port != node.port() {
        port::bind(port)
            .await
            .map_err(|problem| Response::from_error(409, problem))?;
    }
    let changed = node
        .change_settings(move |settings| settings.port = port)
        .await
        .map_err(|problem| settings_refused(&problem))?;
    Ok(view(node, &changed.settings, changed.restart_needed))
}

async fn put_role(node: Node, request: Request) -> Result<Response, Response> {
    let wanted: RoleChange = request.json()?;
    Ok(Response::json(&change_role(&node, wanted.role).await?))
}

async fn change_role(node: &Node, role: RecordingRole) -> Result<SettingsView, Response> {
    // A management server is refused here, by the rules of the settings.
    let changed = node
        .change_settings(move |settings| settings.role = Some(role))
        .await
        .map_err(|problem| settings_refused(&problem))?;
    node.set_role(role)
        .map_err(|problem| Response::from_error(400, problem.api_error()))?;
    Ok(view(node, &changed.settings, changed.restart_needed))
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use bh_config::{Database, Management};
    use bh_model::error::ApiError;
    use bh_model::service::ServiceKind;
    use tokio::net::TcpListener;

    use super::*;
    use crate::Service;
    use crate::testing::{Running, node};

    #[tokio::test]
    async fn the_password_is_never_shown() {
        let running = Running::start(|_| Service::new()).await;
        running
            .node
            .change_settings(|settings| {
                settings.database = Some(Database {
                    host: "db.example".to_owned(),
                    name: "vms".to_owned(),
                    user: "vms".to_owned(),
                    password: "hunter2".to_owned(),
                    ..Database::default()
                });
                settings.management = Some(Management {
                    address: "vms.example:7443".to_owned(),
                    fingerprint: None,
                });
            })
            .await
            .unwrap();
        let shown: SettingsView = running.client.get_json("/local/settings").await.unwrap();
        assert!(!serde_json::to_string(&shown).unwrap().contains("hunter2"));
        let database = shown.database.unwrap();
        assert!(database.password_set);
        assert_eq!(
            (database.host.as_str(), database.port),
            ("db.example", 5432)
        );
        assert_eq!(shown.management.unwrap().address, "vms.example:7443");
        assert!(!shown.restart_needed);
    }

    #[tokio::test]
    async fn a_free_port_is_saved_and_one_in_use_is_not() {
        let (node, _folder) = node(ServiceKind::Management);
        let holder = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await.unwrap();
        let port = holder.local_addr().unwrap().port();
        let wanted = PortChange {
            port: i64::from(port),
        };
        let refused = change_port(&node, &wanted).await.unwrap_err();
        let problem: ApiError = serde_json::from_slice(refused.body()).unwrap();
        assert_eq!(
            (refused.status(), problem.code.as_str()),
            (409, "node.port_in_use")
        );
        assert!(!node.restart_needed());

        drop(holder);
        let view = change_port(&node, &wanted).await.unwrap();
        assert_eq!((view.port, view.restart_needed), (port, true));
        assert_eq!(node.settings().port, port);
    }

    #[tokio::test]
    async fn a_new_role_counts_at_once_and_only_on_a_recording_server() {
        let (recording, _one) = node(ServiceKind::Recording);
        let shown = view(&recording, &recording.settings(), false);
        assert_eq!(shown.role, Some(RecordingRole::Active));
        let changed = change_role(&recording, RecordingRole::Failover)
            .await
            .unwrap();
        assert_eq!(changed.role, Some(RecordingRole::Failover));
        assert!(!changed.restart_needed);
        assert_eq!(recording.info().role(), Some(RecordingRole::Failover));
        assert_eq!(recording.settings().role, Some(RecordingRole::Failover));

        let (management, _two) = node(ServiceKind::Management);
        let refused = change_role(&management, RecordingRole::Active).await;
        let refused = refused.unwrap_err();
        let problem: ApiError = serde_json::from_slice(refused.body()).unwrap();
        assert_eq!(
            (refused.status(), problem.code.as_str()),
            (400, "settings.role_on_management")
        );
        assert_eq!(management.settings().role, None);
    }

    #[tokio::test]
    async fn a_number_that_is_no_port_is_refused() {
        let (node, _folder) = node(ServiceKind::Management);
        let refused = change_port(&node, &PortChange { port: 70_000 }).await;
        assert_eq!(refused.unwrap_err().status(), 400);
    }
}
