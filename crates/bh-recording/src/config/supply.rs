//! Asks the management server for what changed, all the time, and has it applied. At the start,
//! and whenever the management server cannot be reached, the last configuration counts.

use std::time::Duration;

use bh_http::ClientError;
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_node::Node;
use bh_tls::Trust;
use tokio::task::spawn_blocking;
use tokio::time::sleep;

use super::kept::Kept;
use super::{Handed, World};
use crate::cameras::Cameras;
use crate::management::{Belonging, Standing, Target};

/// Between two tries after a failure. The link says to the person what is wrong with it.
const PAUSE: Duration = Duration::from_secs(5);

pub(super) struct Supply {
    node: Node,
    belonging: Belonging,
    cameras: Cameras,
    kept: Kept,
    /// Whose configuration is in use.
    from: Option<Fingerprint>,
}

impl Supply {
    pub(super) fn new(node: &Node, belonging: &Belonging, cameras: &Cameras) -> Self {
        let places = node.places();
        Self {
            node: node.clone(),
            belonging: belonging.clone(),
            cameras: cameras.clone(),
            kept: Kept::new(&places.settings_file, &places.data_folder),
            from: None,
        }
    }

    /// Until the service stops; then every file is closed.
    pub(super) async fn run(mut self) {
        let stop = self.node.stop().clone();
        tokio::select! {
            biased;
            () = stop.wait() => {}
            () = self.follow() => {}
        }
        self.cameras.end().await;
    }

    async fn follow(&mut self) {
        loop {
            let standing = self.belonging.standing();
            match &standing {
                Standing::Alone => self.belong_to(None).await,
                Standing::Waits(target) | Standing::Accepted(target) => {
                    self.belong_to(Some(&target.fingerprint)).await;
                }
            }
            let Standing::Accepted(target) = &standing else {
                self.belonging.differs_from(&standing).await;
                continue;
            };
            let after = self.cameras.revision();
            let answer = tokio::select! {
                () = self.belonging.differs_from(&standing) => continue,
                answer = ask(&self.node, target, after) => answer,
            };
            match answer {
                Ok(handed) => self.take(&target.fingerprint, handed).await,
                Err(why) => {
                    bh_log::warn!("The configuration could not be asked for: {why}");
                    sleep(PAUSE).await;
                }
            }
        }
    }

    /// Begins with what is kept of this management server. The cameras of another one end.
    async fn belong_to(&mut self, management: Option<&Fingerprint>) {
        if self.from.as_ref() == management {
            return;
        }
        if self.from.is_some() {
            self.cameras.outbox().clear();
            self.cameras.apply(World::default()).await;
        }
        self.from = management.cloned();
        let kept = self.kept.clone();
        let Some(management) = management.cloned() else {
            log(on_disk(move || kept.forget()).await);
            return;
        };
        match on_disk(move || kept.read(&management)).await {
            Ok(Some(world)) => {
                bh_log::info!(
                    "Starting with the configuration {} of the last time.",
                    world.revision.0
                );
                self.cameras.apply(world).await;
            }
            Ok(None) => {}
            Err(why) => bh_log::error!("{}", why.error),
        }
    }

    async fn take(&self, management: &Fingerprint, handed: Handed) {
        let change = &handed.change;
        let is_new = change.full || !change.put.is_empty() || !change.gone.is_empty();
        let mut world = self.cameras.world();
        world.take(handed);
        self.cameras.apply(world.clone()).await;
        self.cameras.offer_storage();
        if is_new {
            let (kept, management) = (self.kept.clone(), management.clone());
            log(on_disk(move || kept.write(&management, &world)).await);
        }
    }
}

async fn ask(node: &Node, target: &Target, after: u64) -> Result<Handed, ClientError> {
    let trust = Trust::Pinned(target.fingerprint.clone());
    let path = format!("/api/server/config?after={after}");
    let (handed, _) = node
        .client()
        .get_json(&target.address, &path, &trust)
        .await?;
    Ok(handed)
}

async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    spawn_blocking(work).await.unwrap_or_else(|ended| {
        let sentence = format!(
            "The configuration could not be read or kept, because this part of the service \
             failed ({ended}): restart the service and report this mistake."
        );
        Err(ApiError::new("configuration.failed", sentence).with("reason", ended.to_string()))
    })
}

fn log(done: Result<(), ApiError>) {
    if let Err(why) = done {
        bh_log::error!("{}", why.error);
    }
}

#[cfg(test)]
mod tests;
