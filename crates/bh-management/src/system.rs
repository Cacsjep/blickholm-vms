//! The system as the page shows it: this management server with its parts, the recording servers,
//! the sites and the cameras.

use bh_action::{Catalogue, CatalogueError, Done, NoInputs, Order};
use bh_devices::Config;
use bh_model::access::Right;
use bh_model::action::{Action, Effect, Gives, Runs, Target};
use bh_model::error::ApiError;
use bh_model::id::{SensorId, ServerId};
use bh_model::name::DisplayName;
use bh_model::server::Server;
use bh_model::service::ServiceInfo;
use bh_model::site::Site;
use bh_node::{Node, Part};
use serde::{Deserialize, Serialize};

use crate::database::query_error;
use crate::with;

/// More than a person looks through in a list.
const MAX_CAMERAS: usize = 2000;

pub const SHOW: Action = Action {
    name: "system.show",
    sentence: "Shows the management server with its parts, every recording server and site, and \
               the cameras that are on.",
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
    config: Config,
}

/// The value that `system.show` gives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemView {
    pub management: ManagementServer,
    /// In the order of their names.
    pub servers: Vec<Server>,
    /// Where a server can be accepted into.
    pub sites: Vec<Site>,
    /// Those that are on, in the order of their names, at most 2,000.
    #[serde(default)]
    pub cameras: Vec<Camera>,
    /// There are more than `cameras` holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cameras_more: bool,
    /// Why `servers`, `sites` and `cameras` are empty although there may be some.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servers_error: Option<ApiError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Camera {
    pub id: SensorId,
    pub name: DisplayName,
    /// Its recording server.
    pub server: ServerId,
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
    config: &Config,
    catalogue: &mut Catalogue,
) -> Result<(), CatalogueError> {
    let this = System {
        node: node.clone(),
        config: config.clone(),
    };
    catalogue.register(SHOW, with(&this, show))
}

async fn show(this: System, _: Order<NoInputs>) -> Result<Done, ApiError> {
    let ((servers, sites, cameras), servers_error) = match stored(&this.config).await {
        Ok(stored) => (stored, None),
        Err(why) => (Stored::default(), Some(why)),
    };
    let (cameras, cameras_more) = first(cameras);
    Done::giving(&SystemView {
        management: ManagementServer {
            info: this.node.info(),
            running_since: this.node.running_since(),
            parts: this.node.health().parts(),
        },
        servers,
        sites,
        cameras,
        cameras_more,
        servers_error,
    })
}

type Stored = (Vec<Server>, Vec<Site>, Vec<Camera>);

async fn stored(config: &Config) -> Result<Stored, ApiError> {
    let db = config.db()?;
    let servers = db.servers().await.map_err(|why| query_error(&why))?;
    let sites = db.sites().await.map_err(|why| query_error(&why))?;
    let world = config.world().await?;
    let cameras = world.cameras().map(|(sensor, server)| Camera {
        id: sensor.id.clone(),
        name: sensor.name.clone(),
        server: server.id.clone(),
    });
    Ok((servers, sites, cameras.collect()))
}

/// The first by name, and whether there are more.
fn first(mut cameras: Vec<Camera>) -> (Vec<Camera>, bool) {
    cameras.sort_by(|one, other| {
        let one = (one.name.as_str(), one.id.as_str());
        one.cmp(&(other.name.as_str(), other.id.as_str()))
    });
    let has_more = cameras.len() > MAX_CAMERAS;
    cameras.truncate(MAX_CAMERAS);
    (cameras, has_more)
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
        let mut service = Service::new();
        let database = crate::database::add(&node, &mut service);
        let (_, config) = crate::devices(&node, &database, &mut service);
        let why = stored(&config).await.unwrap_err();
        assert_eq!(why.code, "database.not_set");
    }

    #[test]
    fn a_list_of_cameras_that_is_cut_says_so() {
        let id = "0f8fad5b-d9cb-469f-a165-70867728950e";
        let camera = |number: usize| Camera {
            id: SensorId::parse(id).unwrap(),
            name: DisplayName::parse(&format!("Camera {number:04}")).unwrap(),
            server: ServerId::parse(id).unwrap(),
        };
        let all: Vec<_> = (0..=MAX_CAMERAS).rev().map(camera).collect();
        let (shown, has_more) = first(all.clone());
        assert_eq!((shown.len(), has_more), (MAX_CAMERAS, true));
        assert_eq!(shown.first(), Some(&camera(0)));
        let (shown, has_more) = first(all.into_iter().skip(1).collect());
        assert_eq!((shown.len(), has_more), (MAX_CAMERAS, false));
    }
}
