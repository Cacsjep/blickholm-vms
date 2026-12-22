//! The management server: what it does beside the things every service does, which are in
//! `bh-node`. It keeps the database, decides which recording servers belong to the system, and
//! serves the page with the users who may sign in to it. It may use `serde`, `tokio` and every
//! crate of ours in a lower layer.
//!
//! Each feature is a module that adds its routes and its background work; [`features_with`] names
//! them all. A feature that stores something gets the handle [`database::Database`] and asks it
//! for the connection anew for every request, because the database can be exchanged while the
//! service runs. What a user can do is an action of `bh-action`: a constant beside its handler in
//! the module of its feature, and `catalogue` names those modules.

mod actions;
pub mod database;
mod page;
mod password;
pub mod registration;
pub mod session;
pub mod setup;
pub mod system;
#[cfg(test)]
mod testing;

use bh_action::{Catalogue, CatalogueError};
use bh_node::{Node, Service};

use database::Database;
use registration::Registrations;

/// The features of the management server, for [`bh_node::run`].
pub fn features(node: &Node) -> Service {
    features_with(node, session::Limits::default())
}

/// Like [`features`], with the limits of the sign-in, which the tests take shorter.
pub fn features_with(node: &Node, limits: session::Limits) -> Service {
    let mut service = Service::new();
    let database = database::add(node, &mut service);
    let registrations = registration::add(node, &database, &mut service);
    let sessions = session::add(node, &database, limits, &mut service);
    setup::add(node, &database, &sessions, &mut service);
    let catalogue = catalogue(node, &database, &registrations).unwrap_or_else(|mistake| {
        // A test builds the same catalogue, so this never leaves our house.
        bh_log::error!("{mistake} No action can be used.");
        Catalogue::new()
    });
    actions::add(node, &database, catalogue, &mut service);
    page::add(node, &mut service);
    service
}

/// Everything a user can do, whoever asks for it: the page, or later a program.
fn catalogue(
    node: &Node,
    database: &Database,
    registrations: &Registrations,
) -> Result<Catalogue, CatalogueError> {
    let mut catalogue = Catalogue::new();
    registrations.register(&mut catalogue)?;
    system::register(node, database, &mut catalogue)?;
    Ok(catalogue)
}

/// Makes the handler of a route or an action of an `async fn(State, Request)` or
/// `async fn(State, Order<...>)`.
fn with<S, A, H, Fut>(
    state: &S,
    handler: H,
) -> impl Fn(A) -> Fut + Send + Sync + 'static + use<S, A, H, Fut>
where
    S: Clone + Send + Sync + 'static,
    A: 'static,
    H: Fn(S, A) -> Fut + Send + Sync + 'static,
    Fut: Future + Send + 'static,
{
    let state = state.clone();
    move |asked| handler(state.clone(), asked)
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
            (Get, "/api/actions", User),
            (Post, "/api/do/{name}", User),
        ]
        .map(|(method, path, access)| (method, path.to_owned(), access));
        assert_eq!(found, expected);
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
        assert_eq!(found, ["/api/actions", "/api/do/{name}", "/api/session"]);
    }
}
