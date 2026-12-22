//! How a service learns that it has to stop.

use std::sync::Arc;

use tokio::sync::watch;

/// Told to every part of a service that has to end with it. Clones are the same stop, any number
/// of tasks can wait for it, and one that starts to wait after the stop came returns at once.
#[derive(Clone, Debug)]
pub struct Stop {
    /// `true` from the first request on; it never goes back.
    requested: Arc<watch::Sender<bool>>,
}

impl Stop {
    /// A stop that has not come. A service gets its own from [`run`](crate::run); this one is for
    /// the tests of other crates.
    pub fn new() -> Stop {
        Stop {
            requested: Arc::new(watch::Sender::new(false)),
        }
    }

    /// Completes when the service was told to stop: by the service manager, Ctrl+C, SIGTERM, or
    /// [`Stop::request`].
    pub async fn wait(&self) {
        let mut seen = self.requested.subscribe();
        // The only error is a sender that is gone, and `self` holds it.
        let _ = seen.wait_for(|requested| *requested).await;
    }

    /// Whether the stop has come.
    pub fn is_requested(&self) -> bool {
        *self.requested.borrow()
    }

    /// The service asks itself to stop. To be started again, it then returns an error, or calls
    /// [`exit_for_restart`](crate::exit_for_restart) when its work is finished.
    pub fn request(&self) {
        // Unlike `send`, this keeps the value also when nobody waits yet.
        self.requested.send_replace(true);
    }
}

impl Default for Stop {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::Stop;

    const SOON: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn a_stop_before_the_wait_is_not_lost() {
        let stop = Stop::new();
        assert!(!stop.is_requested());
        stop.request();
        assert!(stop.is_requested());
        timeout(SOON, stop.wait()).await.expect("came earlier");
        timeout(SOON, stop.wait()).await.expect("and stays");
    }

    #[tokio::test]
    async fn a_request_wakes_every_clone_that_waits() {
        let stop = Stop::new();
        let waiting: Vec<_> = (0..3)
            .map(|_| {
                let stop = stop.clone();
                tokio::spawn(async move { stop.wait().await })
            })
            .collect();
        // The test runtime has one thread: this lets the three tasks reach their wait.
        tokio::task::yield_now().await;
        assert!(waiting.iter().all(|task| !task.is_finished()));
        stop.clone().request();
        for task in waiting {
            timeout(SOON, task).await.expect("woken").expect("no panic");
        }
        assert!(stop.is_requested());
    }

    #[tokio::test]
    async fn without_a_request_nobody_is_woken() {
        let stop = Stop::new();
        let waited = timeout(Duration::from_millis(20), stop.wait()).await;
        assert!(waited.is_err());
    }
}
