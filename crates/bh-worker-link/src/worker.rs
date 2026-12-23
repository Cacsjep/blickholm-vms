//! One worker program: its thread here starts it, listens to it, ends it when it hangs, and starts
//! it again after a pause.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bh_model::error::ApiError;
use bh_motion::Settings;

use crate::launch::{Launch, Launched, Process};
use crate::queue::Queue;
use crate::trouble::Trouble;
use crate::wire::Told;
use crate::{Sink, lock};

/// How often it is looked after.
const LOOK: Duration = Duration::from_millis(if cfg!(test) { 5 } else { 200 });
/// The pauses are counted in this; tests do not wait for them.
const SECOND: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 1_000 });
/// Loading the libraries, or decoding one picture, never takes so long.
const SILENT: Duration = Duration::from_secs(10);
/// After running for so long the pauses begin small again.
const PROVEN: Duration = Duration::from_secs(60);
/// Twice in this time, and a stream is set aside.
const KILLS_IN: Duration = Duration::from_secs(600);

pub(crate) struct Worker {
    pub queue: Queue,
    /// Where the program lies.
    path: String,
    streams: Mutex<BTreeMap<u32, Stream>>,
    trouble: Mutex<Option<Trouble>>,
    is_ended: AtomicBool,
    /// Until the first stream comes.
    launch: Mutex<Option<Launch>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

struct Stream {
    name: String,
    sink: Arc<dyn Sink>,
    /// When it ended the worker last.
    killed: Option<Instant>,
    /// It is not decoded, so what goes wrong with the worker is not its trouble.
    is_aside: bool,
}

/// What was heard of a worker that runs.
#[derive(Default)]
struct Heard {
    hello: Option<Result<(), ApiError>>,
    /// The stream it works on, and since when.
    busy: Option<(u32, Instant)>,
}

impl Worker {
    pub fn new(path: String, launch: Launch) -> Self {
        Self {
            queue: Queue::default(),
            path,
            streams: Mutex::default(),
            trouble: Mutex::default(),
            is_ended: AtomicBool::new(false),
            launch: Mutex::new(Some(launch)),
            thread: Mutex::default(),
        }
    }

    pub fn streams(&self) -> usize {
        lock(&self.streams).len()
    }

    pub fn open(
        self: &Arc<Self>,
        stream: u32,
        name: &str,
        settings: Settings,
        sink: Arc<dyn Sink>,
    ) {
        let new = Stream {
            name: name.to_owned(),
            sink: sink.clone(),
            killed: None,
            is_aside: false,
        };
        lock(&self.streams).insert(stream, new);
        self.queue.open(stream, settings);
        let trouble = lock(&self.trouble).clone();
        if let Some(trouble) = trouble {
            sink.cannot(trouble.api_error());
        }
        let Some(launch) = lock(&self.launch).take() else {
            return;
        };
        let this = self.clone();
        let thread = thread::Builder::new()
            .name("bh-worker-link".to_owned())
            .spawn(move || this.keep(&launch));
        match thread {
            Ok(thread) => *lock(&self.thread) = Some(thread),
            Err(error) => self.failed(self.no_worker(&error)),
        }
    }

    pub fn close(&self, stream: u32) {
        lock(&self.streams).remove(&stream);
        self.queue.close(stream);
    }

    pub fn stop(&self) {
        self.is_ended.store(true, Ordering::Relaxed);
        lock(&self.launch).take();
        let thread = lock(&self.thread).take();
        if let Some(thread) = thread {
            thread.thread().unpark();
            if thread.join().is_err() {
                bh_log::error!("The thread that looks after {} failed.", self.path);
            }
        }
    }

    fn is_ended(&self) -> bool {
        self.is_ended.load(Ordering::Relaxed)
    }

    fn no_worker(&self, error: &std::io::Error) -> Trouble {
        Trouble::NoWorker {
            path: self.path.clone(),
            reason: error.to_string(),
        }
    }

    fn keep(&self, launch: &Launch) {
        let mut failures = 0_u32;
        while !self.is_ended() {
            let began = Instant::now();
            self.queue.restart();
            let mut heard = Heard::default();
            let trouble = match launch() {
                Ok(launched) => self.serve(launched, &mut heard),
                Err(error) => self.no_worker(&error),
            };
            if self.is_ended() {
                return;
            }
            if began.elapsed() >= PROVEN {
                failures = 0;
            }
            let pause = trouble.pause(failures);
            failures = failures.saturating_add(1);
            self.failed(trouble);
            if let Some((stream, _)) = heard.busy {
                self.blame(stream);
            }
            let until = Instant::now() + SECOND * pause;
            while !self.is_ended() && Instant::now() < until {
                thread::park_timeout(until.saturating_duration_since(Instant::now()));
            }
        }
    }

    /// Until the worker ends or is ended. It says why.
    fn serve(&self, launched: Launched, heard: &mut Heard) -> Trouble {
        let Launched {
            input,
            output,
            mut process,
        } = launched;
        let shared = Mutex::new(Heard::default());
        let is_over = AtomicBool::new(false);
        let trouble = thread::scope(|scope| {
            let speaks = thread::Builder::new()
                .name("bh-worker-in".to_owned())
                .spawn_scoped(scope, || self.speak(input, &shared, &is_over));
            let listens = thread::Builder::new()
                .name("bh-worker-out".to_owned())
                .spawn_scoped(scope, || self.listen(output, &shared, &is_over));
            let found = match (speaks, listens) {
                (Ok(_), Ok(_)) => self.look_after(&mut *process, &shared, &is_over),
                (Err(error), _) | (_, Err(error)) => self.no_worker(&error),
            };
            // Both threads end with their pipes, which end with the process.
            is_over.store(true, Ordering::Release);
            process.kill();
            found
        });
        *heard = std::mem::take(&mut *lock(&shared));
        trouble
    }

    fn look_after(
        &self,
        process: &mut dyn Process,
        shared: &Mutex<Heard>,
        is_over: &AtomicBool,
    ) -> Trouble {
        let began = Instant::now();
        loop {
            thread::park_timeout(LOOK);
            let is_closed = is_over.load(Ordering::Acquire);
            let (hello, busy) = {
                let heard = lock(shared);
                (heard.hello.clone(), heard.busy)
            };
            let has_begun = hello.is_some();
            if let Some(Err(why)) = hello {
                return Trouble::NoLibraries(why);
            }
            if is_closed {
                // All it said was heard, and it ends any moment.
                thread::sleep(LOOK);
                let reason = process.ended();
                let reason = reason.unwrap_or_else(|| "it closed its pipes".to_owned());
                return Trouble::Ended { reason };
            }
            let waits_since = match (has_begun, busy) {
                (false, _) => Some(began),
                (_, Some((_, since))) => Some(since),
                (_, None) => None,
            };
            if waits_since.is_some_and(|since| since.elapsed() >= SILENT) || self.is_ended() {
                return Trouble::Silent;
            }
        }
    }

    /// Writes what the queue has to the worker.
    fn speak(&self, mut input: Box<dyn Write + Send>, shared: &Mutex<Heard>, is_over: &AtomicBool) {
        while !is_over.load(Ordering::Acquire) {
            // Without libraries it reads nothing.
            if !matches!(lock(shared).hello, Some(Ok(()))) {
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            let Some((stream, orders)) = self.queue.next(LOOK) else {
                continue;
            };
            let done = orders
                .iter()
                .try_for_each(|order| order.write(stream, &mut *input))
                .and_then(|()| input.flush());
            if done.is_err() {
                return;
            }
        }
    }

    fn listen(
        &self,
        mut output: Box<dyn Read + Send>,
        shared: &Mutex<Heard>,
        is_over: &AtomicBool,
    ) {
        let mut space = Vec::new();
        loop {
            match Told::read(&mut *output, &mut space) {
                Ok(Some(told)) => self.heard(told, shared),
                Ok(None) => break,
                Err(error) => {
                    bh_log::warn!("{}: {error}", self.path);
                    break;
                }
            }
        }
        is_over.store(true, Ordering::Release);
    }

    fn heard(&self, told: Told, shared: &Mutex<Heard>) {
        match told {
            Told::Hello(can) => {
                if can.is_ok() {
                    *lock(&self.trouble) = None;
                    bh_log::info!("{} runs.", self.path);
                }
                lock(shared).hello = Some(can);
            }
            Told::Busy(stream) => lock(shared).busy = Some((stream, Instant::now())),
            Told::Done(_) => lock(shared).busy = None,
            Told::Seen(stream, at, seen) => {
                if let Some((_, sink)) = self.stream(stream) {
                    sink.seen(at, seen);
                }
            }
            Told::Refused(stream, why) => {
                if let Some((name, sink)) = self.stream(stream) {
                    bh_log::warn!("stream {name}: {}", why.error);
                    let trouble = Trouble::Refused { stream: name, why };
                    sink.cannot(trouble.api_error());
                }
            }
        }
    }

    /// A stream that something was said about, so it is decoded.
    fn stream(&self, stream: u32) -> Option<(String, Arc<dyn Sink>)> {
        let mut streams = lock(&self.streams);
        let found = streams.get_mut(&stream)?;
        found.is_aside = false;
        Some((found.name.clone(), found.sink.clone()))
    }

    /// No stream is looked at any more.
    fn failed(&self, trouble: Trouble) {
        let why = trouble.api_error();
        let is_known = lock(&self.trouble).replace(trouble.clone()) == Some(trouble);
        if !is_known {
            bh_log::warn!("{}", why.error);
        }
        let sinks: Vec<Arc<dyn Sink>> = {
            let streams = lock(&self.streams);
            let others = streams.values().filter(|stream| !stream.is_aside);
            others.map(|stream| stream.sink.clone()).collect()
        };
        for sink in sinks {
            sink.cannot(why.clone());
        }
    }

    /// The worker ended while it worked on this stream.
    fn blame(&self, stream: u32) {
        let now = Instant::now();
        let found = {
            let mut streams = lock(&self.streams);
            let Some(found) = streams.get_mut(&stream) else {
                return;
            };
            let before = found.killed.replace(now);
            before
                .filter(|before| now.saturating_duration_since(*before) < KILLS_IN)
                .map(|_| {
                    found.is_aside = true;
                    (found.name.clone(), found.sink.clone())
                })
        };
        if let Some((name, sink)) = found {
            self.queue.set_aside(stream);
            let trouble = Trouble::Aside { stream: name };
            bh_log::error!("{trouble}");
            sink.cannot(trouble.api_error());
        }
    }
}

#[cfg(test)]
mod tests;
