//! A task with an owner.

use tokio::task::JoinHandle;

/// Dropping it ends the task.
pub struct Task(JoinHandle<()>);

impl Task {
    /// Is called inside the runtime.
    pub fn spawn(work: impl Future<Output = ()> + Send + 'static) -> Self {
        Self(tokio::spawn(work))
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}
