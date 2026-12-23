//! The link between a recording server and its worker, the program that decodes: what they say to
//! each other over the pipes, and the server's side of it. It may use `bh-media`, `bh-motion`,
//! `bh-model` and `bh-log`, and knows no decoder.
//!
//! [`Workers`] starts the program, starts it again when it dies, and gives each stream to one of
//! them. Nothing here holds up who calls it: frames that a worker has no time for are left out.
//! The program itself is `bh-worker`, which reads [`Heard`] and writes [`Told`].

mod launch;
mod pace;
mod queue;
#[cfg(test)]
mod testing;
mod trouble;
mod wire;
mod worker;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bh_media::{Frame, UtcMicros};
use bh_model::error::ApiError;
use bh_motion::{Seen, Settings};

use crate::launch::program;
use crate::worker::Worker;

pub use wire::{Heard, Told};

/// Workers of a server. Each has one thread that decodes, so more of them use more cores.
const WORKERS: usize = 1;

/// Looks at the pictures of streams. The pipeline knows only this, so its tests need no program.
pub trait Analysis: Send + Sync {
    /// `name` is what a person knows the stream by. It ends when the answer is dropped.
    fn open(&self, name: &str, settings: Settings, sink: Arc<dyn Sink>) -> Box<dyn Eye>;

    /// Ends the programs, and waits for that.
    fn stop(&self);
}

/// One stream that is looked at. Its methods return at once.
pub trait Eye: Send {
    fn frame(&self, frame: &Arc<Frame>);

    fn set(&self, settings: Settings);

    /// The stream was interrupted.
    fn lost(&self);
}

/// Is called from a thread of the link.
pub trait Sink: Send + Sync {
    /// What the picture shows that arrived at this time.
    fn seen(&self, at: UtcMicros, seen: Seen);

    /// Nothing is seen for now, and why. The next [`Sink::seen`] takes it back.
    fn cannot(&self, why: ApiError);
}

pub struct Workers {
    all: Vec<Arc<Worker>>,
    next: Arc<AtomicU32>,
}

impl Workers {
    /// With this program, which is started once the first stream comes.
    pub fn new(path: PathBuf) -> Self {
        Self {
            all: (0..WORKERS)
                .map(|_| {
                    let name = path.display().to_string();
                    Arc::new(Worker::new(name, program(path.clone())))
                })
                .collect(),
            next: Arc::default(),
        }
    }
}

impl Analysis for Workers {
    fn open(&self, name: &str, settings: Settings, sink: Arc<dyn Sink>) -> Box<dyn Eye> {
        let stream = self.next.fetch_add(1, Ordering::Relaxed);
        let worker = self.all.iter().min_by_key(|worker| worker.streams());
        if let Some(worker) = worker {
            worker.open(stream, name, settings, sink);
        }
        Box::new(Watched {
            worker: worker.cloned(),
            stream,
        })
    }

    fn stop(&self) {
        for worker in &self.all {
            worker.stop();
        }
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Watched {
    worker: Option<Arc<Worker>>,
    stream: u32,
}

impl Eye for Watched {
    fn frame(&self, frame: &Arc<Frame>) {
        if let Some(worker) = &self.worker {
            worker.queue.put(self.stream, frame);
        }
    }

    fn set(&self, settings: Settings) {
        if let Some(worker) = &self.worker {
            worker.queue.set(self.stream, settings);
        }
    }

    fn lost(&self) {
        if let Some(worker) = &self.worker {
            worker.queue.lost(self.stream);
        }
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            worker.close(self.stream);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
