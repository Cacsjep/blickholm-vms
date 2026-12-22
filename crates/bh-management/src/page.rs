//! The files of the page. What the page can do is in the routes of the other features.

use bh_http::{Access, Method, Request, Response};
use bh_node::{Node, Service};

/// Where the page begins.
const START: &str = "/app/";

pub(crate) fn add(node: &Node, service: &mut Service) {
    let router = service.routes();
    router.route(
        Method::Get,
        "/",
        Access::Open,
        "Leads a browser to the page.",
        |_: Request| async { Response::redirect(START) },
    );
    router.files("/", node.places().web_folder.clone());
}

#[cfg(test)]
mod tests {
    use crate::testing::{Browser, Running};

    #[tokio::test]
    async fn the_bare_address_leads_to_the_page() {
        let running = Running::start(None, crate::features).await;
        let answer = Browser::new(&running).call("GET", "/", None).await;
        assert!((300..400).contains(&answer.status), "{}", answer.status);
        assert_eq!(answer.header("location"), Some("/app/"));
        running.end().await;
    }
}
