//! Serving both channels and running the background work, until the stop.

use std::sync::Arc;
use std::time::Duration;

use bh_http::{LocalName, serve_https, serve_local};
use bh_model::error::ApiError;
use tokio::net::TcpListener;
use tokio::task::{JoinError, JoinSet};
use tokio::time::timeout;

use crate::health::Health;
use crate::node::Node;
use crate::routes;
use crate::service::{Service, Work};

/// What requests and background work get after the stop. `bh-http` gives requests 10 seconds of
/// it, and `bh-service` ends the process after 20.
const END_LIMIT: Duration = Duration::from_secs(15);

/// How a service came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// It was told to stop.
    Stopped,
    /// It was asked to restart; the caller sees to that.
    Restart,
}

/// Serves the routes of the node and of `service` until the stop of the node, on a port that is
/// open already and on the local channel, and runs the work of `service`. When it returns, every
/// answer is sent and the work has ended or was cut off.
///
/// [`crate::run`] calls it. It is public for the tests of a service, which give it a listener on
/// `127.0.0.1:0` and a [`LocalName::at`] of their own.
pub async fn serve(
    node: &Node,
    service: Service,
    listener: TcpListener,
    local: &LocalName,
) -> Result<Ending, ApiError> {
    serve_on(node, service, Ok(listener), local).await
}

/// Like [`serve`]. Without a port only the local channel is served, so that the tray app can ask
/// why and choose another one.
pub(crate) async fn serve_on(
    node: &Node,
    service: Service,
    listener: Result<TcpListener, ApiError>,
    local: &LocalName,
) -> Result<Ending, ApiError> {
    let Service { mut router, work } = service;
    routes::add(node, &mut router);
    let router = Arc::new(router);

    // Both live as long as the service; the first that ends without a stop ends it.
    let mut channels: JoinSet<Result<(), ApiError>> = JoinSet::new();
    match listener {
        Ok(listener) => {
            let stop = node.stop().clone();
            let https = serve_https(
                listener,
                node.acceptor().clone(),
                Arc::clone(&router),
                async move { stop.wait().await },
            );
            channels.spawn(async move {
                https.await;
                Ok(())
            });
            node.health().ok("listener");
        }
        Err(problem) => node.health().failed("listener", problem),
    }
    let (stop, name) = (node.stop().clone(), local.clone());
    channels.spawn(async move {
        serve_local(&name, router, async move { stop.wait().await })
            .await
            .map_err(|problem| {
                ApiError::new("node.local_channel", problem.to_string())
                    .with("channel", name.to_string())
            })
    });

    let mut tasks = JoinSet::new();
    for (name, work) in work {
        tasks.spawn(watched(node.health().clone(), name, work));
    }

    let failure = tokio::select! {
        biased;
        () = node.stop().wait() => None,
        ended = channels.join_next() => why_ended(ended, node.stop().is_requested()),
    };
    // Also after a failure: the other channel and the work have to end too.
    node.stop().request();
    let rest = async {
        while channels.join_next().await.is_some() {}
        while tasks.join_next().await.is_some() {}
    };
    if timeout(END_LIMIT, rest).await.is_err() {
        bh_log::warn!(
            "{} pieces of background work did not end in {} s and are cut off.",
            tasks.len(),
            END_LIMIT.as_secs()
        );
    }
    match failure {
        Some(problem) => Err(problem),
        None if node.restart_requested() => Ok(Ending::Restart),
        None => Ok(Ending::Stopped),
    }
}

/// Runs one piece of work and says so when it panicked, instead of letting it vanish.
async fn watched(health: Health, name: &'static str, work: Work) {
    // A set, because dropping it stops the work.
    let mut task = JoinSet::new();
    task.spawn(work);
    if let Some(Err(ended)) = task.join_next().await
        && ended.is_panic()
    {
        let sentence = format!(
            "The part {name} of this service failed and no longer runs ({ended}): restart the \
             service and report this mistake."
        );
        let problem = ApiError::new("node.work_failed", sentence)
            .with("part", name)
            .with("reason", ended.to_string());
        health.failed(name, problem);
    }
}

/// Why the first channel that ended is a failure. `None` when it ended because of the stop: the
/// channels wait for the same stop as [`serve_on`], and may hear of it first.
fn why_ended(
    ended: Option<Result<Result<(), ApiError>, JoinError>>,
    is_stopping: bool,
) -> Option<ApiError> {
    let reason = match ended {
        Some(Ok(Ok(()))) if is_stopping => return None,
        Some(Ok(Err(problem))) => return Some(problem),
        Some(Err(ended)) => ended.to_string(),
        Some(Ok(Ok(()))) | None => "it closed by itself".to_owned(),
    };
    let sentence = format!(
        "The service no longer listened for requests ({reason}): start it again and report this \
         mistake."
    );
    Some(ApiError::new("node.channel_ended", sentence).with("reason", reason))
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use bh_http::LocalClient;
    use bh_model::service::ServiceKind;
    use bh_service::Stop;

    use super::*;
    use crate::health::PartState;
    use crate::port;
    use crate::routes::status::Status;
    use crate::testing::{Folder, Running, local_name, node, program, soon};

    #[tokio::test]
    async fn a_channel_that_ends_because_of_the_stop_is_no_failure() {
        async fn broken() -> Result<(), ApiError> {
            panic!("on purpose")
        }
        let code = |ended, is_stopping| why_ended(Some(ended), is_stopping).map(|why| why.code);
        let failed = || Ok(Err(ApiError::new("node.local_channel", "No.")));
        assert_eq!(code(Ok(Ok(())), true), None);
        let by_itself = code(Ok(Ok(())), false);
        assert_eq!(by_itself.as_deref(), Some("node.channel_ended"));
        for is_stopping in [false, true] {
            let refused = code(failed(), is_stopping);
            assert_eq!(refused.as_deref(), Some("node.local_channel"));
            let lost = code(tokio::spawn(broken()).await, is_stopping);
            assert_eq!(lost.as_deref(), Some("node.channel_ended"));
        }
    }

    #[tokio::test]
    async fn a_stop_ends_the_service_and_its_work() {
        let running = Running::start(|node| {
            let mut service = Service::new();
            let (stop, health) = (node.stop().clone(), node.health().clone());
            service.work("sleeper", async move {
                health.ok("sleeper");
                stop.wait().await;
                health.remove("sleeper");
            });
            service
        })
        .await;
        let node = running.node.clone();
        assert!(node.health().parts().iter().any(|p| p.name == "sleeper"));
        node.stop().request();
        assert_eq!(running.end().await.unwrap(), Ending::Stopped);
        assert!(!node.health().parts().iter().any(|p| p.name == "sleeper"));
    }

    #[tokio::test]
    async fn work_that_panics_is_shown_and_the_service_goes_on() {
        async fn broken() {
            panic!("on purpose")
        }
        let running = Running::start(|_| {
            let mut service = Service::new();
            service.work("broken", broken());
            service
        })
        .await;
        let health = running.node.health().clone();
        let failed = async {
            loop {
                let parts = health.parts();
                if let Some(part) = parts.into_iter().find(|part| part.name == "broken") {
                    return part;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let part = soon(failed).await;
        assert!(
            matches!(&part.state, PartState::Failed { why } if why.code == "node.work_failed"),
            "{part:?}"
        );
        assert!(!running.node.stop().is_requested());
        running.node.stop().request();
        running.end().await.unwrap();
    }

    #[tokio::test]
    async fn a_local_channel_in_use_ends_the_service_with_its_name() {
        let running = Running::start(|_| Service::new()).await;
        let (second, _folder) = node(ServiceKind::Recording);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let ended = soon(serve(&second, Service::new(), listener, &running.local)).await;
        let problem = ended.unwrap_err();
        assert_eq!(problem.code, "node.local_channel");
        assert_eq!(problem.values["channel"], running.local.to_string());
        assert!(second.stop().is_requested());
        running.node.stop().request();
        running.end().await.unwrap();
    }

    #[tokio::test]
    async fn a_port_in_use_leaves_the_local_channel_to_say_so() {
        let holder = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await.unwrap();
        let port = holder.local_addr().unwrap().port();
        let folder = Folder::new();
        let places = folder.places();
        std::fs::write(&places.settings_file, format!(r#"{{"port":{port}}}"#)).unwrap();
        let node = Node::open(program(ServiceKind::Recording), places, Stop::new()).unwrap();
        let local = local_name();
        let listener = port::bind(node.port()).await;
        let task = {
            let (node, local) = (node.clone(), local.clone());
            tokio::spawn(async move { serve_on(&node, Service::new(), listener, &local).await })
        };
        let client = LocalClient::new(local);
        let answered = async {
            loop {
                if let Ok(status) = client.get_json::<Status>("/local/status").await {
                    return status;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let status = soon(answered).await;
        let part = status.parts.iter().find(|part| part.name == "listener");
        assert!(
            matches!(
                part.map(|part| &part.state),
                Some(PartState::Failed { why })
                    if why.code == "node.port_in_use" && why.values["port"] == port.to_string()
            ),
            "{part:?}"
        );
        node.stop().request();
        assert_eq!(soon(task).await.unwrap().unwrap(), Ending::Stopped);
    }

    #[tokio::test]
    async fn a_stop_before_the_start_is_kept() {
        let (node, _folder) = node(ServiceKind::Management);
        node.stop().request();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let ended = soon(serve(&node, Service::new(), listener, &local_name())).await;
        assert_eq!(ended.unwrap(), Ending::Stopped);
    }
}
