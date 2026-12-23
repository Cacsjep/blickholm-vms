//! One thread for each storage. It owns the writers of all streams that go there, so a slow disk
//! holds up neither the network nor another disk.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bh_archive::{ArchiveError, GapReason, Marks, Need, Storage, StreamKey, Writer};
use bh_media::Frame;
use bh_model::error::ApiError;

use crate::hub::Hub;

/// Bytes waiting for one disk. Over it frames are left out; those of sound and metadata already
/// over the half, so they never take the place of video.
const MOST_WAITING: usize = 512 * 1024 * 1024;
const TICK: Duration = Duration::from_secs(1);
/// After an error the archive looks for the file that was left open, not more often than this.
const LOOK_AGAIN: Duration = Duration::from_secs(300);

/// The recording of one stream on one disk.
pub(crate) struct Recorder {
    /// Among the writers of the thread.
    number: u64,
    key: StreamKey,
    hub: Weak<Hub>,
    error: Mutex<Option<ApiError>>,
}

impl Recorder {
    pub fn new(key: StreamKey, hub: Weak<Hub>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            key,
            hub,
            error: Mutex::new(None),
        }
    }

    pub fn error(&self) -> Option<ApiError> {
        self.lock().clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<ApiError>> {
        self.error.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn told(&self, error: Option<ApiError>) {
        let mut known = self.lock();
        if let Some(error) = &error
            && known.as_ref().map(|known| &known.code) != Some(&error.code)
        {
            bh_log::error!("stream {}: {}", self.key.stream(), error.error);
        }
        *known = error;
    }
}

enum Job {
    Frame(Arc<Recorder>, Arc<Frame>, Marks),
    Pause(Arc<Recorder>, GapReason),
    Finish(Arc<Recorder>, GapReason),
    Stop,
}

pub(crate) struct Disk {
    /// Of the storage at the start, for the log.
    name: String,
    jobs: mpsc::Sender<Job>,
    waiting: Arc<AtomicUsize>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Disk {
    pub fn start(name: &str, archive: Arc<Storage>) -> Result<Self, std::io::Error> {
        let (jobs, received) = mpsc::channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let mut worker = Worker {
            archive,
            writers: HashMap::new(),
            waiting: waiting.clone(),
            look_at: None,
        };
        let thread = thread::Builder::new()
            .name("bh-disk".to_owned())
            .spawn(move || worker.run(&received))?;
        Ok(Self {
            name: name.to_owned(),
            jobs,
            waiting,
            thread: Mutex::new(Some(thread)),
        })
    }

    /// `false` when too much waits already.
    pub fn frame(&self, recorder: &Arc<Recorder>, frame: &Arc<Frame>, marks: Marks) -> bool {
        let bytes = frame.payload().len();
        let most = match recorder.key.part() {
            None => MOST_WAITING,
            Some(_) => MOST_WAITING / 2,
        };
        if self.waiting.load(Ordering::Relaxed).saturating_add(bytes) > most {
            return false;
        }
        self.waiting.fetch_add(bytes, Ordering::Relaxed);
        self.send(Job::Frame(recorder.clone(), frame.clone(), marks));
        true
    }

    pub fn pause(&self, recorder: &Arc<Recorder>, reason: GapReason) {
        self.send(Job::Pause(recorder.clone(), reason));
    }

    pub fn finish(&self, recorder: &Arc<Recorder>, reason: GapReason) {
        self.send(Job::Finish(recorder.clone(), reason));
    }

    fn send(&self, job: Job) {
        // The thread ends only after `stop`, when nothing is recorded any more.
        let _ = self.jobs.send(job);
    }

    /// Writes what waits, closes all files and ends the thread. It waits for the disk.
    pub fn stop(&self) {
        self.send(Job::Stop);
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if thread.is_some_and(|thread| thread.join().is_err()) {
            bh_log::error!("The thread of the storage {} failed.", self.name);
        }
    }
}

impl Drop for Disk {
    /// Without waiting: the thread finishes by itself.
    fn drop(&mut self) {
        self.send(Job::Stop);
    }
}

struct Worker {
    archive: Arc<Storage>,
    writers: HashMap<u64, (Arc<Recorder>, Writer)>,
    waiting: Arc<AtomicUsize>,
    /// When the archive is to look for files left open.
    look_at: Option<Instant>,
}

impl Worker {
    fn run(&mut self, jobs: &mpsc::Receiver<Job>) {
        let mut next = Instant::now() + TICK;
        loop {
            match jobs.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Job::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(job) => self.take(job),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= next {
                self.tick();
                next = Instant::now() + TICK;
            }
        }
        for (recorder, writer) in std::mem::take(&mut self.writers).into_values() {
            let done = writer.finish(GapReason::ServerStopped);
            self.after(&recorder, done.map(|()| Need::Nothing));
        }
    }

    fn take(&mut self, job: Job) {
        match job {
            Job::Frame(recorder, frame, marks) => {
                self.waiting
                    .fetch_sub(frame.payload().len(), Ordering::Relaxed);
                let (_, writer) = self.writers.entry(recorder.number).or_insert_with(|| {
                    let writer = self.archive.writer(recorder.key.clone());
                    (recorder.clone(), writer)
                });
                writer.mark(marks);
                let done = writer.write(&frame);
                if self.after(&recorder, done) == Need::StartPoint
                    && let Some(hub) = recorder.hub.upgrade()
                {
                    hub.want_key_frame();
                }
            }
            Job::Pause(recorder, reason) => {
                if let Some((_, writer)) = self.writers.get_mut(&recorder.number) {
                    let done = writer.pause(reason);
                    self.failed(&recorder, done);
                }
            }
            Job::Finish(recorder, reason) => {
                if let Some((_, writer)) = self.writers.remove(&recorder.number) {
                    let done = writer.finish(reason);
                    self.failed(&recorder, done);
                }
            }
            Job::Stop => {}
        }
    }

    fn tick(&mut self) {
        let mut failed = Vec::new();
        for (recorder, writer) in self.writers.values_mut() {
            if let Err(error) = writer.tick() {
                failed.push((recorder.clone(), error));
            }
        }
        for (recorder, error) in failed {
            self.failed(&recorder, Err(error));
        }
        if self.look_at.is_some_and(|at| Instant::now() >= at) {
            self.look_at = None;
            let archive = self.archive.clone();
            // It can take minutes, and recording goes on meanwhile.
            let looking = thread::Builder::new()
                .name("bh-repair".to_owned())
                .spawn(move || {
                    if let Err(error) = archive.load() {
                        bh_log::error!("{error}");
                    }
                });
            if let Err(error) = looking {
                bh_log::error!("The files left open are not repaired now: {error}.");
            }
        }
    }

    /// An error stays with the stream until a frame was taken again.
    fn after(&mut self, recorder: &Recorder, done: Result<Need, ArchiveError>) -> Need {
        match done {
            Ok(need) => {
                if need == Need::Nothing {
                    recorder.told(None);
                }
                need
            }
            Err(error) => {
                self.failed(recorder, Err(error));
                Need::Nothing
            }
        }
    }

    fn failed(&mut self, recorder: &Recorder, done: Result<(), ArchiveError>) {
        if let Err(error) = done {
            recorder.told(Some(error.api_error()));
            self.look_at.get_or_insert(Instant::now() + LOOK_AGAIN);
        }
    }
}
