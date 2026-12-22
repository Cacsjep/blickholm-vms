//! The routes every service has, one module for each group.

pub(crate) mod certificate;
pub(crate) mod info;
pub(crate) mod log;
pub(crate) mod restart;
pub(crate) mod settings;
pub(crate) mod status;

use bh_http::{Response, Router};

use crate::node::Node;

pub(crate) fn add(node: &Node, router: &mut Router) {
    info::add(node, router);
    status::add(node, router);
    restart::add(node, router);
    settings::add(node, router);
    certificate::add(node, router);
    log::add(node, router);
}

/// Runs work that blocks apart from the threads that answer requests.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Response> {
    tokio::task::spawn_blocking(work).await.map_err(|ended| {
        bh_log::error!("Work for a request failed: {ended}");
        Response::error(
            500,
            "node.internal",
            "The service failed while it answered this request: see the log of the service.",
        )
    })
}

#[cfg(test)]
mod tests {
    use bh_http::Access::{Local, LocalAdmin, Open};
    use bh_http::Method::{Get, Post, Put};
    use bh_model::service::ServiceKind;

    use super::*;
    use crate::testing::node;

    #[test]
    fn whatever_changes_something_is_for_administrators() {
        let (node, _folder) = node(ServiceKind::Management);
        let mut router = Router::new();
        add(&node, &mut router);
        let found: Vec<_> = router
            .describe()
            .into_iter()
            .map(|route| (route.method, route.path, route.access))
            .collect();
        let expected = [
            (Get, "/api/info", Open),
            (Get, "/local/status", Local),
            (Post, "/local/restart", LocalAdmin),
            (Get, "/local/settings", Local),
            (Put, "/local/settings/port", LocalAdmin),
            (Put, "/local/settings/role", LocalAdmin),
            (Get, "/local/certificate", Local),
            (Post, "/local/certificate", LocalAdmin),
            (Get, "/local/log", Local),
            (Get, "/local/log/tail", Local),
        ]
        .map(|(method, path, access)| (method, path.to_owned(), access));
        assert_eq!(found, expected);
    }
}
