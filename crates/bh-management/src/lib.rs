//! The management server: what it does beside the things every service does, which are in
//! `bh-node`. It keeps the database and decides which recording servers belong to the system. It
//! may use `serde`, `tokio` and every crate of ours in a lower layer.
//!
//! Each feature is a module that adds its routes and its background work; [`features`] names them
//! all. A feature that stores something gets the handle [`database::Database`] and asks it for the
//! connection anew for every request, because the database can be exchanged while the service runs.

pub mod database;
pub mod registration;
#[cfg(test)]
mod testing;

use bh_http::Request;
use bh_node::{Node, Service};

/// The features of the management server, for [`bh_node::run`].
pub fn features(node: &Node) -> Service {
    let mut service = Service::new();
    let database = database::add(node, &mut service);
    registration::add(node, &database, &mut service);
    service
}

/// Makes a route handler of an `async fn(State, Request)`, as `Node::handler` does for the node.
fn with<S, H, Fut>(
    state: &S,
    handler: H,
) -> impl Fn(Request) -> Fut + Send + Sync + 'static + use<S, H, Fut>
where
    S: Clone + Send + Sync + 'static,
    H: Fn(S, Request) -> Fut + Send + Sync + 'static,
    Fut: Future + Send + 'static,
{
    let state = state.clone();
    move |request| handler(state.clone(), request)
}

#[cfg(test)]
mod tests {
    use bh_http::Access::{Local, LocalAdmin, Peer};
    use bh_http::Method::{Delete, Get, Post, Put};
    use bh_model::service::ServiceKind;

    use super::*;
    use crate::testing::{Folder, open};

    #[test]
    fn every_route_has_its_access() {
        let folder = Folder::new();
        let node = open(ServiceKind::Management, &folder);
        let found: Vec<_> = features(&node)
            .routes()
            .describe()
            .into_iter()
            .map(|route| (route.method, route.path, route.access))
            .collect();
        let expected = [
            (Put, "/local/settings/database", LocalAdmin),
            (Delete, "/local/settings/database", LocalAdmin),
            (Post, "/api/registrations", Peer),
            (Get, "/api/registrations/self", Peer),
            (Get, "/api/servers/self", Peer),
            (Get, "/local/registrations", Local),
            (Post, "/local/registrations/{id}/accept", LocalAdmin),
            (Post, "/local/registrations/{id}/refuse", LocalAdmin),
            (Delete, "/local/registrations/{id}", LocalAdmin),
        ]
        .map(|(method, path, access)| (method, path.to_owned(), access));
        assert_eq!(found, expected);
    }
}
