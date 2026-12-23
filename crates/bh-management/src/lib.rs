//! The management server: what it does beside the things every service does, which are in
//! `bh-node`. It keeps the database, decides which recording servers belong to the system, and
//! serves the page with the users who may sign in to it. It may use `serde`, `tokio` and every
//! crate of ours in a lower layer.
//!
//! Each feature is a module that adds its routes and its background work; [`features_with`] names
//! them all. A feature that stores something gets the handle [`database::Database`] and asks it
//! for the connection anew for every request, because the database can be exchanged while the
//! service runs. What a user can do is an action of `bh-action`: a constant beside its handler in
//! the module of its feature, and `catalogue` names those modules. Registrations, devices, rules
//! and storages are in `bh-devices`, signing in and the first set-up in `bh-signin`.

mod actions;
pub mod database;
#[cfg(test)]
mod entry_tests;
mod media;
mod page;
mod programs;
mod search;
pub mod system;
#[cfg(test)]
mod testing;

use bh_action::{Catalogue, CatalogueError};
use bh_auth::SealKey;
use bh_devices::Config;
use bh_http::with;
use bh_mcp::Plans;
use bh_node::{Node, Service};

use database::Database;

pub use bh_devices::registration;
pub use bh_signin::{session, setup};

/// The key for the passwords of devices, beside the data of the service: only the service and
/// administrators may read that folder. It seals the inputs of plans too.
const KEY_FILE: &str = "devices.key";

/// The features of the management server, for [`bh_node::run`].
pub fn features(node: &Node) -> Service {
    features_with(node, session::Limits::default())
}

/// Like [`features`], with the limits of the sign-in, which the tests take shorter.
pub fn features_with(node: &Node, limits: session::Limits) -> Service {
    let mut service = Service::new();
    let database = database::add(node, &mut service);
    let config = devices(node, &database, &mut service);
    registration::add(&config, service.routes());
    let sessions = sign_in(node, &database, limits, &mut service);
    service.work("forget", bh_devices::daily(config.clone()));
    bh_devices::add_routes(&config, service.routes());
    media::add(node, &config, &sessions, &mut service);
    let plans = programs::plans(node, &config);
    let catalogue = catalogue(node, &config, &plans);
    let catalogue = catalogue.unwrap_or_else(|mistake| {
        // A test builds the same catalogue, so this never leaves our house.
        bh_log::error!("{mistake} No action can be used.");
        Catalogue::new()
    });
    actions::add(node, &config, catalogue, plans, &mut service);
    page::add(node, &mut service);
    service
}

/// Everything a user can do, whoever asks for it: the page, or a program.
fn catalogue(node: &Node, config: &Config, plans: &Plans) -> Result<Catalogue, CatalogueError> {
    let mut catalogue = Catalogue::new();
    registration::register(config, &mut catalogue)?;
    system::register(node, config, &mut catalogue)?;
    bh_devices::add_actions(config, &mut catalogue)?;
    media::register(node, config, &mut catalogue)?;
    search::register(node, config, &mut catalogue)?;
    bh_mcp::add_actions(plans, &mut catalogue)?;
    Ok(catalogue)
}

/// What `bh-signin` needs of this service, and its work.
fn sign_in(
    node: &Node,
    database: &Database,
    limits: session::Limits,
    service: &mut Service,
) -> session::Sessions {
    let state = database.clone();
    let database = bh_signin::Database::new(move || state.state());
    let (cleaned, stop) = (database.clone(), node.stop().clone());
    service.work("sessions", async move {
        session::clean(cleaned, stop.wait()).await;
    });
    let (reminded, stop) = (database.clone(), node.stop().clone());
    service.work("setup", async move {
        setup::remind(reminded, stop.wait()).await;
    });
    let sessions = session::add(&database, limits, service.routes());
    setup::add(&database, &sessions, service.routes());
    sessions
}

/// What the features of `bh-devices` need of this service, with the queue of all changes.
fn devices(node: &Node, database: &Database, service: &mut Service) -> Config {
    let stop = node.stop().clone();
    let (changes, work) = bh_devices::queue(async move { stop.wait().await });
    service.work("changes", work);
    let key = SealKey::load_or_create(&node.places().data_folder.join(KEY_FILE));
    let (database, stop) = (database.clone(), node.stop().clone());
    Config::new(
        move || database.current(),
        &changes,
        key,
        registration::admit,
        move || {
            let stop = stop.clone();
            Box::pin(async move { stop.wait().await })
        },
    )
}

#[cfg(test)]
mod tests {
    use bh_http::Access::{Local, LocalAdmin, Open, Peer, User};
    use bh_http::Method::{Delete, Get, Post, Put};
    use bh_model::service::ServiceKind;

    use super::*;
    use crate::testing::{Folder, open};

    #[test]
    fn every_route_has_its_access() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        // The files of the page are not named here.
        let found: Vec<_> = features(&node)
            .routes()
            .describe()
            .into_iter()
            .filter(|route| route.path.starts_with("/api/") || route.path.starts_with("/local/"))
            .map(|route| (route.method, route.path, route.access))
            .collect();
        let expected = [
            (Put, "/local/settings/database", LocalAdmin),
            (Delete, "/local/settings/database", LocalAdmin),
            (Post, "/api/registrations", Peer),
            (Get, "/api/registrations/self", Peer),
            (Get, "/api/servers/self", Peer),
            (Post, "/api/session", Open),
            (Get, "/api/session", Open),
            (Delete, "/api/session", User),
            (Get, "/local/setup", Local),
            (Get, "/api/setup", Open),
            (Post, "/api/setup", Open),
            (Get, "/api/server/config", Peer),
            (Post, "/api/server/report", Peer),
            (Get, "/api/media/session", User),
            (Get, "/api/actions", User),
            (Post, "/api/do/{name}", User),
        ]
        .map(|(method, path, access)| (method, path.to_owned(), access));
        assert_eq!(found, expected);
    }

    /// Programs have one address, and it lets nobody in without a key.
    #[test]
    fn programs_have_an_address_of_their_own() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let routes = features(&node).routes().describe();
        let found = routes.iter().find(|route| route.path == bh_mcp::PATH);
        let found = found.map(|route| (route.method, route.access));
        assert_eq!(found, Some((Post, Open)));
    }

    /// A function of the product is an action. A route of its own would have no line in the
    /// audit log, no check of rights at the place, and no smart bar.
    #[test]
    fn a_user_reaches_functions_through_actions_only() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let mut found: Vec<_> = features(&node)
            .routes()
            .describe()
            .into_iter()
            .filter(|route| route.access == User)
            .map(|route| route.path)
            .collect();
        found.sort_unstable();
        let expected = [
            "/api/actions",
            "/api/do/{name}",
            "/api/media/session",
            "/api/session",
        ];
        assert_eq!(found, expected);
    }
}
