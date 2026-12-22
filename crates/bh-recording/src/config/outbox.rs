//! What the management server still has to hear. Of each thing only the newest is kept, so it
//! never grows beyond the configuration, however long the management server is away.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bh_http::ClientError;
use bh_model::change::{Applied, AppliedState, Revision};
use bh_model::id::Kind;
use bh_node::Node;
use bh_tls::Trust;
use tokio::sync::Notify;
use tokio::time::sleep;

use super::{FoundStorage, Report, Seen};
use crate::management::{Belonging, Standing, Target};

/// Things in one report: an error with its values is up to 5 KB, and a body at most 1 MB.
const MOST: usize = 100;

type Key = (&'static str, String);

/// Clones are the same one.
#[derive(Clone, Default)]
pub(crate) struct Outbox(Arc<Inner>);

#[derive(Default)]
struct Inner {
    waiting: Mutex<Waiting>,
    more: Notify,
}

#[derive(Default)]
struct Waiting {
    applied: BTreeMap<Key, Applied>,
    /// What was said last of each thing, so that nothing is said twice.
    said: BTreeMap<Key, Applied>,
    seen: BTreeMap<String, Seen>,
    storages: Vec<FoundStorage>,
    found: Vec<FoundStorage>,
}

fn key(applied: &Applied) -> Key {
    (applied.kind.as_str(), applied.id.clone())
}

impl Outbox {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.0
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn applied(&self, kind: Kind, id: &str, revision: Revision, state: AppliedState) {
        let applied = Applied {
            kind,
            id: id.to_owned(),
            revision,
            state,
        };
        let mut waiting = self.lock();
        if waiting.said.get(&key(&applied)) == Some(&applied) {
            return;
        }
        waiting.said.insert(key(&applied), applied.clone());
        waiting.applied.insert(key(&applied), applied);
        self.0.more.notify_one();
    }

    pub(crate) fn seen(&self, seen: Seen) {
        let device = seen.device.as_str().to_owned();
        self.lock().seen.insert(device, seen);
        self.0.more.notify_one();
    }

    /// Says it once; the management server keeps a storage it knows as it is.
    pub(crate) fn storage(&self, found: FoundStorage) {
        let mut waiting = self.lock();
        if !waiting.found.contains(&found) {
            waiting.found.push(found.clone());
            waiting.storages.push(found);
            self.0.more.notify_one();
        }
    }

    /// Forgets what was said of things this server does not have any more.
    pub(crate) fn keep_only(&self, is_there: impl Fn(&str, &str) -> bool) {
        let mut waiting = self.lock();
        waiting.applied.retain(|(kind, id), _| is_there(kind, id));
        waiting.said.retain(|(kind, id), _| is_there(kind, id));
        waiting
            .seen
            .retain(|id, _| is_there(Kind::Device.as_str(), id));
    }

    /// Another management server has heard nothing yet.
    pub(crate) fn clear(&self) {
        *self.lock() = Waiting::default();
    }

    /// The next report: one kind of thing at a time, so that one that is refused takes no other
    /// with it.
    pub(crate) fn take(&self) -> Option<Report> {
        let mut waiting = self.lock();
        let mut report = Report::default();
        if !waiting.storages.is_empty() {
            report.storages = std::mem::take(&mut waiting.storages);
        } else if let Some((_, seen)) = waiting.seen.pop_first() {
            report.seen.push(seen);
        } else {
            while report.applied.len() < MOST
                && let Some((_, applied)) = waiting.applied.pop_first()
            {
                report.applied.push(applied);
            }
        }
        (report != Report::default()).then_some(report)
    }

    /// It did not arrive. What is newer stays.
    pub(super) fn put_back(&self, report: Report) {
        let mut waiting = self.lock();
        for applied in report.applied {
            waiting.applied.entry(key(&applied)).or_insert(applied);
        }
        for seen in report.seen {
            let device = seen.device.as_str().to_owned();
            waiting.seen.entry(device).or_insert(seen);
        }
        waiting.storages.extend(report.storages);
        self.0.more.notify_one();
    }
}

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
            outbox.0.more.notified().await;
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

#[cfg(test)]
mod tests {
    use bh_model::name::DisplayName;
    use bh_model::text::StoragePath;

    use super::*;
    use crate::testing::{DEVICE, SENSOR};

    fn say(outbox: &Outbox, id: &str, revision: u64, state: AppliedState) {
        outbox.applied(Kind::Sensor, id, Revision(revision), state);
    }

    #[test]
    fn only_the_newest_of_each_thing_is_sent_and_nothing_twice() {
        let outbox = Outbox::default();
        let failed = || AppliedState::Failed {
            step: None,
            error: bh_model::error::ApiError::new("a.b", "No."),
        };
        say(&outbox, SENSOR, 1, failed());
        say(&outbox, DEVICE, 1, AppliedState::Applied);
        say(&outbox, SENSOR, 1, AppliedState::Applied);
        let report = outbox.take().unwrap();
        assert_eq!(report.applied.len(), 2);
        let of_sensor = report.applied.iter().find(|one| one.id == SENSOR);
        assert_eq!(of_sensor.unwrap().state, AppliedState::Applied);
        say(&outbox, SENSOR, 1, AppliedState::Applied);
        assert_eq!(outbox.take(), None);

        // What did not arrive comes again, but never over something newer.
        say(&outbox, SENSOR, 2, failed());
        outbox.put_back(report);
        let report = outbox.take().unwrap();
        assert_eq!(report.applied.len(), 2);
        let of_sensor = report.applied.iter().find(|one| one.id == SENSOR);
        assert_eq!(of_sensor.unwrap().revision, Revision(2));

        outbox.keep_only(|_, id| id != SENSOR);
        say(&outbox, SENSOR, 2, failed());
        assert!(outbox.take().is_some());
    }

    #[test]
    fn a_storage_is_said_once() {
        let outbox = Outbox::default();
        let found = || FoundStorage {
            name: DisplayName::parse("Recordings").unwrap(),
            path: StoragePath::parse("recordings").unwrap(),
        };
        outbox.storage(found());
        outbox.storage(found());
        assert_eq!(outbox.take().unwrap().storages, [found()]);
        outbox.storage(found());
        assert_eq!(outbox.take(), None);
        outbox.clear();
        outbox.storage(found());
        assert!(outbox.take().is_some());
    }
}
