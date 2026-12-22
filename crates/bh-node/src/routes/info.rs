//! What a service says about itself to everybody: a recording server reads it at first contact.

use bh_http::{Access, Method, Request, Response, Router};

use crate::node::Node;

pub(super) fn add(node: &Node, router: &mut Router) {
    router.route(
        Method::Get,
        "/api/info",
        Access::Open,
        "Says which service this is and its version.",
        node.handler(info),
    );
}

/// The fingerprint is not in it: the caller has it from the TLS handshake, where it is proven.
async fn info(node: Node, _: Request) -> Response {
    Response::json(&node.info())
}

#[cfg(test)]
mod tests {
    use bh_model::service::{ServiceInfo, ServiceKind};
    use bh_tls::Trust;

    use crate::Service;
    use crate::testing::{Running, node};

    #[tokio::test]
    async fn another_server_reads_it_over_the_network() {
        let running = Running::start(|_| Service::new()).await;
        let (other, _folder) = node(ServiceKind::Recording);
        let (info, shown) = other
            .client()
            .get_json::<ServiceInfo>(&running.address, "/api/info", &Trust::FirstContact)
            .await
            .unwrap();
        assert_eq!(info, running.node.info());
        assert_eq!(shown, running.node.fingerprint());
    }
}
