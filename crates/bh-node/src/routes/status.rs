//! How the service is, as the tray app shows it.

use bh_http::{Access, Method, Request, Response, Router};
use bh_model::service::ServiceInfo;
use serde::{Deserialize, Serialize};

use crate::health::Part;
use crate::node::Node;

/// The answer of `GET /local/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub info: ServiceInfo,
    /// Seconds since 1970. After a restart it is another one, which shows that it happened.
    pub running_since: u64,
    /// The port the service listens on now; the part `listener` says when it could not be opened.
    pub port: u16,
    /// Whether the settings hold something that only counts after a restart.
    pub restart_needed: bool,
    pub parts: Vec<Part>,
}

pub(super) fn add(node: &Node, router: &mut Router) {
    router.route(
        Method::Get,
        "/local/status",
        Access::Local,
        "Says how the service and each of its parts is.",
        node.handler(|node: Node, _: Request| async move { Response::json(&status(&node)) }),
    );
}

fn status(node: &Node) -> Status {
    node.check_certificate();
    Status {
        info: node.info(),
        running_since: node.running_since(),
        port: node.port(),
        restart_needed: node.restart_needed(),
        parts: node.health().parts(),
    }
}

#[cfg(test)]
mod tests {
    use bh_model::error::ApiError;

    use super::*;
    use crate::testing::Running;
    use crate::{PartState, Service};

    #[tokio::test]
    async fn it_shows_the_parts_of_the_node_and_of_the_service() {
        let running = Running::start(|node| {
            let why = ApiError::new("database.unreachable", "No.").with("host", "vms.example");
            node.health().failed("database", why);
            Service::new()
        })
        .await;
        let status: Status = running.client.get_json("/local/status").await.unwrap();
        assert_eq!(status.info, running.node.info());
        assert_eq!(status.port, running.node.port());
        assert!(!status.restart_needed);
        assert!(status.running_since > 0);
        let names: Vec<&str> = status.parts.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(names, ["certificate", "database", "listener"]);
        assert_eq!(status.parts[0].state, PartState::Ok);
        assert!(matches!(
            &status.parts[1].state,
            PartState::Failed { why } if why.values["host"] == "vms.example"
        ));
    }
}
