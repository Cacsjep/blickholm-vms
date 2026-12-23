//! Sends what the outbox holds to the management server.

use std::time::Duration;

use bh_http::ClientError;
use bh_node::Node;
use bh_tls::Trust;
use bh_upward::{Outbox, Report};
use tokio::time::sleep;

use crate::management::{Belonging, Standing, Target};

#[derive(Debug, Clone, Copy)]
pub(super) struct Pause {
    /// So that the steps of a device become one report.
    pub(super) gather: Duration,
    pub(super) failed: Duration,
}

pub(super) const PAUSE: Pause = Pause {
    gather: Duration::from_millis(250),
    failed: Duration::from_secs(5),
};

/// Sends what waits, whenever the management server can be reached, until the service stops.
pub(super) async fn send(node: Node, belonging: Belonging, outbox: Outbox, pause: Pause) {
    let work = async {
        loop {
            outbox.news().await;
            sleep(pause.gather).await;
            send_all(&node, &belonging, &outbox, pause).await;
        }
    };
    tokio::select! {
        biased;
        () = node.stop().wait() => {}
        () = work => {}
    }
}

async fn send_all(node: &Node, belonging: &Belonging, outbox: &Outbox, pause: Pause) {
    loop {
        let standing = belonging.standing();
        let Standing::Accepted(target) = &standing else {
            belonging.differs_from(&standing).await;
            continue;
        };
        let Some(report) = outbox.take() else {
            return;
        };
        match post(node, target, &report).await {
            Ok(()) => {}
            // It will never be taken, so what follows must not wait behind it.
            Err(ClientError::Refused { status: 400, error }) => bh_log::error!(
                "The management server did not take a report of this server: {}",
                bh_log::scrub(&error.error)
            ),
            Err(why) => {
                bh_log::debug!("A report has to wait: {why}");
                outbox.put_back(report);
                sleep(pause.failed).await;
            }
        }
    }
}

async fn post(node: &Node, target: &Target, report: &Report) -> Result<(), ClientError> {
    let trust = Trust::Pinned(target.fingerprint.clone());
    let client = node.client();
    client
        .post_json::<_, ()>(&target.address, "/api/server/report", report, &trust)
        .await
        .map(|_| ())
}
