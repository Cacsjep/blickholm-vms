//! One picture on the page: a task that does what was asked for last. A newer request ends the
//! one before.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use bh_http::ws::Sender;
use bh_media::UtcMicros;
use bh_model::id::SensorId;
use tokio::sync::{Notify, watch};

use super::beside::{Beside, Part};
use super::message::{Frames, Wanted, Way};
use super::out::{Common, Ended, Out};
use super::{Cameras, Task};
use super::{archive, live};

/// More than any page has a use for; it only keeps the sum from growing without end.
const MOST_CREDIT: i64 = 64 * 1024 * 1024;

#[derive(Clone)]
pub(super) enum Order {
    Rest,
    Live {
        req: u32,
    },
    Goto {
        req: u32,
        at: UtcMicros,
        frames: Frames,
    },
    Play {
        req: u32,
        from: UtcMicros,
        way: Way,
        frames: Frames,
        credit: Arc<Credit>,
    },
}

/// How many bytes the page still takes. Each request that plays has its own.
#[derive(Default)]
pub(super) struct Credit {
    bytes: AtomicI64,
    more: Notify,
}

impl Credit {
    pub(super) fn add(&self, bytes: u32) {
        let more = |left: i64| Some(left.saturating_add(i64::from(bytes)).min(MOST_CREDIT));
        // The change never refuses.
        let _ = self
            .bytes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, more);
        self.more.notify_one();
    }

    /// The last frame may go over what is left, so that a large one passes, too.
    pub(super) fn spend(&self, bytes: usize) {
        let bytes = i64::try_from(bytes).unwrap_or(MOST_CREDIT);
        self.bytes.fetch_sub(bytes, Ordering::Relaxed);
    }

    /// Waits until something may be sent.
    pub(super) async fn wait(&self) {
        while self.bytes.load(Ordering::Relaxed) <= 0 {
            self.more.notified().await;
        }
    }
}

/// What the task of a track works with.
pub(super) struct Work {
    pub(super) cameras: Arc<dyn Cameras>,
    pub(super) sensor: SensorId,
    pub(super) wanted: Wanted,
    pub(super) width: u32,
    pub(super) out: Out,
    pub(super) beside: Arc<Beside>,
    /// What was said last of the recorded parts.
    pub(super) parts_told: Option<Vec<Part>>,
    orders: watch::Receiver<Order>,
}

impl Work {
    pub(super) fn is_over(&self) -> bool {
        self.orders.has_changed().unwrap_or(true)
    }

    /// Something to ask on another thread.
    pub(super) fn over(&self) -> impl Fn() -> bool + Send + use<> {
        let orders = self.orders.clone();
        move || orders.has_changed().unwrap_or(true)
    }

    /// Completes when another request came or the track is closed. The request itself stays
    /// unread.
    pub(super) fn next_order(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut orders = self.orders.clone();
        async move {
            // An error means that the track is closed.
            let _ = orders.changed().await;
        }
    }
}

pub(super) struct Track {
    pub(super) sensor: SensorId,
    pub(super) wanted: Wanted,
    pub(super) width: u32,
    pub(super) beside: Arc<Beside>,
    orders: watch::Sender<Order>,
    _task: Task,
}

impl Track {
    pub(super) fn open(
        cameras: &Arc<dyn Cameras>,
        sensor: SensorId,
        (wanted, width): (Wanted, u32),
        (number, sender, common): (u16, Sender, Arc<Common>),
    ) -> Self {
        let (orders, received) = watch::channel(Order::Rest);
        let beside = Arc::new(Beside::default());
        let work = Work {
            cameras: cameras.clone(),
            sensor: sensor.clone(),
            wanted,
            width,
            out: Out::new(number, sender, common),
            beside: beside.clone(),
            parts_told: None,
            orders: received,
        };
        Self {
            sensor,
            wanted,
            width,
            beside,
            orders,
            _task: Task::spawn(run(work)),
        }
    }

    pub(super) fn order(&self, order: Order) {
        self.orders.send_replace(order);
    }

    pub(super) fn more(&self, bytes: u32) {
        if let Order::Play { credit, .. } = &*self.orders.borrow() {
            credit.add(bytes);
        }
    }
}

async fn run(mut work: Work) {
    let mut shelf = archive::Place::default();
    loop {
        let order = work.orders.borrow_and_update().clone();
        let (req, done) = match order {
            Order::Rest => (0, Ok(())),
            Order::Live { req } => (req, live::play(&mut work, req).await),
            Order::Goto { req, at, frames } => (
                req,
                archive::goto(&mut work, &mut shelf, req, at, frames).await,
            ),
            Order::Play {
                req,
                from,
                way,
                frames,
                credit,
            } => {
                let asked = archive::Asked { req, from, frames };
                let done = match way {
                    Way::Forward => archive::forward(&mut work, &mut shelf, asked, &credit).await,
                    Way::Backward => archive::backward(&mut work, &mut shelf, asked, &credit).await,
                };
                (req, done)
            }
        };
        if let Err(Ended::Failed(why)) = done {
            bh_log::warn!("{}", why.error);
            let next = work.next_order();
            tokio::select! {
                _ = work.out.error(req, why) => {}
                () = next => {}
            }
        }
        if work.orders.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn credit_is_waited_for_and_may_be_overdrawn_once() {
        let credit = Arc::new(Credit::default());
        let is_free = |credit: &Arc<Credit>| {
            let credit = credit.clone();
            async move {
                tokio::select! {
                    biased;
                    () = credit.wait() => true,
                    () = std::future::ready(()) => false,
                }
            }
        };
        assert!(!is_free(&credit).await);
        credit.add(10);
        assert!(is_free(&credit).await);
        credit.spend(25);
        credit.add(15);
        assert!(!is_free(&credit).await);
        credit.add(1);
        assert!(is_free(&credit).await);
        for _ in 0..3 {
            credit.add(u32::MAX);
        }
        assert_eq!(credit.bytes.load(Ordering::Relaxed), MOST_CREDIT);
    }
}
