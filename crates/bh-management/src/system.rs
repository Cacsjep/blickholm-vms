//! The system as the page shows it: this management server with its parts, the recording servers
//! and the sites.

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Runs, Target};
use bh_model::error::ApiError;
use bh_model::server::Server;
use bh_model::service::ServiceInfo;
use bh_model::site::Site;
use bh_node::{Node, Part};
use serde::{Deserialize, Serialize};

use crate::database::{Database, query_error};
use crate::with;

pub const SHOW: Action = Action {
    name: "system.show",
    sentence: "Shows the management server with its parts, every recording server and every site.",
    inputs: &[],
    gives: Gives::Value,
    right: Right::See,
    target: Target::None,
    effect: Effect::Reads,
    runs: Runs::AtOnce,
};

#[derive(Clone)]
struct System {
    node: Node,
    database: Database,
}

/// The value that `system.show` gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemView {
    pub management: ManagementServer,
    /// In the order of their names.
    pub servers: Vec<Server>,
    /// Where a server can be accepted into.
    pub sites: Vec<Site>,
    /// Why `servers` and `sites` are empty although there may be some.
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

pub(crate) fn register(
    node: &Node,
    database: &Database,
    catalogue: &mut Catalogue,
) -> Result<(), CatalogueError> {
    let this = System {
        node: node.clone(),
        database: database.clone(),
    };
    catalogue.register(SHOW, with(&this, show))
}

async fn show(this: System, _: Order<NoInputs>) -> Result<Done, ApiError> {
    let (servers, sites, servers_error) = match stored(&this.database).await {
        Ok((servers, sites)) => (servers, sites, None),
        Err(why) => (Vec::new(), Vec::new(), Some(why)),
    };
    Done::giving(&SystemView {
        management: ManagementServer {
            info: this.node.info(),
            running_since: this.node.running_since(),
            parts: this.node.health().parts(),
        },
        servers,
        sites,
        servers_error,
    })
}

async fn stored(database: &Database) -> Result<(Vec<Server>, Vec<Site>), ApiError> {
    let db = database.state()?;
    let servers = db.servers().await.map_err(|why| query_error(&why))?;
    let sites = db.sites().await.map_err(|why| query_error(&why))?;
    Ok((servers, sites))
}

#[cfg(test)]
mod tests {
    use bh_model::service::ServiceKind;
    use bh_node::Service;

    use super::*;
    use crate::testing::{Folder, open};

    #[tokio::test]
    async fn without_a_database_servers_and_sites_are_missing_with_the_reason() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let database = crate::database::add(&node, &mut Service::new());
        let why = stored(&database).await.unwrap_err();
        assert_eq!(why.code, "database.not_set");
    }
}
