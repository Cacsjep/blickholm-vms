//! Restarting the service from the tray app.

use bh_http::{Access, Method, Request, Response, Router};
use serde::{Deserialize, Serialize};

use crate::node::Node;

/// The answer of `POST /local/restart`: the service ends now. It is back when `/local/status`
/// answers with another `running_since`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restarting {
    pub restarting: bool,
}

pub(super) fn add(node: &Node, router: &mut Router) {
    router.route(
        Method::Post,
        "/local/restart",
        Access::LocalAdmin,
        "Ends the service and has it started again.",
        node.handler(restart),
    );
}

/// The answer reaches the caller, because the stop lets running requests finish.
async fn restart(node: Node, _: Request) -> Response {
    bh_log::info!("A restart was asked for on this computer.");
    node.restart();
    Response::json(&Restarting { restarting: true })
}

#[cfg(test)]
mod tests {
    use bh_http::ClientError;

    use super::*;
    use crate::testing::Running;
    use crate::{Ending, Service};

    #[tokio::test]
    async fn the_answer_comes_before_the_end() {
        let running = Running::start(|_| Service::new()).await;
        let answer = running
            .client
            .post_json::<_, Restarting>("/local/restart", &())
            .await;
        match answer {
            Ok(answer) => assert!(answer.restarting),
            // The tests do not run as administrator: the rest is tried without the route.
            Err(ClientError::Refused { status: 403, .. }) => {
                assert!(!running.node.stop().is_requested());
                running.node.restart();
            }
            Err(other) => panic!("{other}"),
        }
        assert_eq!(running.end().await.unwrap(), Ending::Restart);
    }
}
