//! Changes of what is configured, one after the other. A change reads a thing, decides and writes
//! it back whole, so two at the same time could undo each other: a server that reports a new
//! version would write "accepted" back over a refusal made in between.

use std::pin::{Pin, pin};

use bh_model::error::ApiError;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot, watch};

const LENGTH: usize = 64;

type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Where a request puts its change. Clones are the same queue.
#[derive(Clone)]
pub struct Queue {
    jobs: mpsc::Sender<Job>,
    /// Counts the changes that have ended.
    ended: watch::Sender<u64>,
}

/// A queue, and the work that does its changes until `stop`.
pub fn queue(
    stop: impl Future<Output = ()> + Send + 'static,
) -> (Queue, impl Future<Output = ()> + Send + 'static) {
    let (changes, jobs) = new();
    (changes, work(jobs, stop))
}

fn new() -> (Queue, mpsc::Receiver<Job>) {
    let (jobs, waiting) = mpsc::channel(LENGTH);
    let ended = watch::Sender::new(0);
    (Queue { jobs, ended }, waiting)
}

/// Does the jobs until `stop`. One that has begun is finished; its queries have time limits.
async fn work(mut jobs: mpsc::Receiver<Job>, stop: impl Future<Output = ()>) {
    let mut stop = pin!(stop);
    loop {
        let next = tokio::select! {
            biased;
            () = &mut stop => None,
            job = jobs.recv() => job,
        };
        match next {
            Some(job) => job.await,
            None => return,
        }
    }
}

impl Queue {
    /// Waits for the turn of `change` and for its end. A change that has begun is finished also
    /// when the caller goes away; one that has not is left out. The wait has a limit, because
    /// the queue is short and every query of a change has one.
    pub async fn run<T: Send + 'static>(
        &self,
        change: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, ApiError> {
        let (answer, answered) = oneshot::channel();
        let ended = self.ended.clone();
        let job: Job = Box::pin(async move {
            if !answer.is_closed() {
                let done = change.await;
                ended.send_modify(|count| *count = count.wrapping_add(1));
                // The caller may have gone away meanwhile.
                let _ = answer.send(done);
            }
        });
        self.jobs.try_send(job).map_err(|refused| match refused {
            TrySendError::Full(_) => busy(),
            TrySendError::Closed(_) => interrupted(),
        })?;
        answered.await.map_err(|_| interrupted())
    }

    /// Wakes whoever waits for the next change to end.
    pub(crate) fn watch(&self) -> watch::Receiver<u64> {
        self.ended.subscribe()
    }
}

fn busy() -> ApiError {
    ApiError::new(
        "change.busy",
        format!(
            "{LENGTH} changes already wait for the database, so this one was not made: try again \
             in a moment."
        ),
    )
    .with("waiting", LENGTH.to_string())
}

fn interrupted() -> ApiError {
    ApiError::new(
        "change.interrupted",
        "The change was not finished, because the management server is stopping or its work on \
         changes failed: try again when it runs, and look into its log if this happens again.",
    )
}

#[cfg(test)]
mod tests {
    use std::future::{pending, ready};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// No test waits for ever.
    async fn soon<T>(work: impl Future<Output = T>) -> T {
        let limit = std::time::Duration::from_secs(20);
        tokio::time::timeout(limit, work).await.unwrap()
    }

    #[tokio::test]
    async fn changes_do_not_overlap() {
        let (queue, jobs) = new();
        let worker = tokio::spawn(work(jobs, pending()));
        let stored = Arc::new(AtomicU32::new(0));
        let changes: Vec<_> = (0..20)
            .map(|_| {
                let (queue, stored) = (queue.clone(), Arc::clone(&stored));
                tokio::spawn(async move {
                    let change = async move {
                        let read = stored.load(Ordering::SeqCst);
                        tokio::task::yield_now().await;
                        stored.store(read + 1, Ordering::SeqCst);
                    };
                    queue.run(change).await
                })
            })
            .collect();
        for change in changes {
            soon(change).await.unwrap().unwrap();
        }
        assert_eq!(stored.load(Ordering::SeqCst), 20);
        worker.abort();
    }

    #[tokio::test]
    async fn after_the_stop_a_change_is_refused() {
        let (queue, jobs) = new();
        soon(work(jobs, ready(()))).await;
        let refusal = queue.run(ready(())).await.unwrap_err();
        assert_eq!(refusal.code, "change.interrupted");
    }

    #[tokio::test]
    async fn a_full_queue_refuses_and_changes_without_a_caller_are_left_out() {
        let (queue, jobs) = new();
        let done = Arc::new(AtomicU32::new(0));
        for _ in 0..LENGTH {
            let done = Arc::clone(&done);
            let waiting = queue.run(async move {
                done.fetch_add(1, Ordering::SeqCst);
            });
            // It is polled once, which puts the change into the queue; then its caller is gone.
            let answered = tokio::select! {
                biased;
                _ = waiting => true,
                () = ready(()) => false,
            };
            assert!(!answered);
        }
        let refusal = queue.run(ready(())).await.unwrap_err();
        assert_eq!(refusal.code, "change.busy");
        drop(queue);
        soon(work(jobs, pending())).await;
        assert_eq!(done.load(Ordering::SeqCst), 0);
    }
}
