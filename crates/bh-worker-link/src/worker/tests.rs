use std::io::{PipeReader, PipeWriter};
use std::sync::atomic::AtomicU32;

use bh_media::UtcMicros;
use bh_motion::{Cells, Seen};

use super::*;
use crate::testing::{config, of_config};
use crate::wire;

const SETTINGS: Settings = Settings {
    sensitivity: 50,
    threshold: 50,
};
/// The first byte of a slice that this worker dies of.
const DEADLY: u8 = 0x25;
const GOOD: u8 = 0x65;

/// Played by a thread that ends with its pipes.
struct Played;

impl Process for Played {
    fn ended(&mut self) -> Option<String> {
        Some("exit code: 9".to_owned())
    }

    fn kill(&mut self) {}
}

fn played(play: fn(PipeReader, PipeWriter), starts: Arc<AtomicU32>) -> Launch {
    Box::new(move || {
        starts.fetch_add(1, Ordering::Relaxed);
        let (orders, input) = std::io::pipe()?;
        let (output, told) = std::io::pipe()?;
        thread::spawn(move || play(orders, told));
        Ok(Launched {
            input: Box::new(input),
            output: Box::new(output),
            process: Box::new(Played),
        })
    })
}

/// Sees the sensitivity it was told in every picture.
fn good_worker(mut orders: PipeReader, mut told: PipeWriter) {
    let mut say = |what: Told| what.write(&mut told).unwrap();
    say(Told::Hello(Ok(())));
    let (mut space, mut value) = (Vec::new(), 0);
    while let Ok(Some((stream, order))) = wire::Heard::read(&mut orders, &mut space) {
        match order {
            wire::Heard::Settings(settings) => value = settings.sensitivity,
            wire::Heard::Frame { at, payload, .. } => {
                say(Told::Busy(stream));
                if payload[4] == DEADLY {
                    return;
                }
                let seen = Seen {
                    value,
                    is_motion: false,
                    cells: Cells::NONE,
                };
                say(Told::Seen(stream, at, seen));
                say(Told::Done(stream));
            }
            _ => {}
        }
    }
}

fn worker_without_libraries(_: PipeReader, mut told: PipeWriter) {
    let why = ApiError::new("decoder.library_not_found", "No.");
    Told::Hello(Err(why)).write(&mut told).unwrap();
}

#[derive(Default)]
struct Page {
    seen: Mutex<Vec<(UtcMicros, u8)>>,
    cannot: Mutex<Vec<ApiError>>,
}

impl Page {
    fn seen(&self) -> usize {
        lock(&self.seen).len()
    }

    fn codes(&self) -> Vec<String> {
        lock(&self.cannot)
            .iter()
            .map(|why| why.code.clone())
            .collect()
    }
}

impl Sink for Page {
    fn seen(&self, at: UtcMicros, seen: Seen) {
        lock(&self.seen).push((at, seen.value));
    }

    fn cannot(&self, why: ApiError) {
        lock(&self.cannot).push(why);
    }
}

/// Plays key frames to the streams, each with the first byte of its slices, until it is so.
fn play(worker: &Worker, streams: &[u8], is_so: impl Fn() -> bool) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let began = Instant::now();
    while !is_so() {
        assert!(began.elapsed() < Duration::from_secs(20), "it never came");
        let number = NEXT.fetch_add(5, Ordering::Relaxed);
        for (stream, header) in (0..).zip(streams) {
            let frame = of_config(config(1), number, true, *header);
            worker.queue.put(stream, &frame);
        }
        thread::sleep(Duration::from_millis(1));
    }
}

fn worker(launch: Launch, streams: u32) -> (Arc<Worker>, Vec<Arc<Page>>) {
    let worker = Arc::new(Worker::new("bh-worker".into(), launch));
    let pages: Vec<Arc<Page>> = (0..streams).map(|_| Arc::default()).collect();
    for (stream, page) in (0..).zip(&pages) {
        worker.open(stream, &format!("stream {stream}"), SETTINGS, page.clone());
    }
    (worker, pages)
}

#[test]
fn what_a_worker_sees_reaches_whoever_asked() {
    let starts = Arc::new(AtomicU32::new(0));
    let (worker, pages) = worker(played(good_worker, starts.clone()), 2);
    play(&worker, &[GOOD, GOOD], || {
        pages.iter().all(|page| page.seen() > 3)
    });
    assert_eq!(lock(&pages[1].seen)[0].1, 50);
    let settings = Settings {
        sensitivity: 80,
        ..SETTINGS
    };
    worker.queue.set(1, settings);
    let last = |page: &Page| lock(&page.seen).last().unwrap().1;
    play(&worker, &[GOOD, GOOD], || last(&pages[1]) == 80);
    assert_eq!(last(&pages[0]), 50);
    worker.close(1);
    let before = pages[0].seen();
    play(&worker, &[GOOD, GOOD], || pages[0].seen() > before + 3);
    worker.stop();
    assert_eq!(starts.load(Ordering::Relaxed), 1);
    assert!(pages[0].codes().is_empty());
}

#[test]
fn a_stream_that_ends_the_worker_twice_is_set_aside() {
    let starts = Arc::new(AtomicU32::new(0));
    let (worker, pages) = worker(played(good_worker, starts.clone()), 2);
    let aside = || pages[1].codes().contains(&"motion.stream_aside".to_owned());
    play(&worker, &[GOOD, DEADLY], aside);
    let before = pages[0].seen();
    play(&worker, &[GOOD, DEADLY], || pages[0].seen() > before + 3);
    worker.stop();
    // Twice by that stream, and the third goes on.
    assert_eq!(starts.load(Ordering::Relaxed), 3);
    assert_eq!(pages[0].codes(), ["motion.worker_ended"; 2]);
    assert_eq!(pages[1].codes().len(), 3);
    let cannot = lock(&pages[1].cannot);
    assert_eq!(cannot.last().unwrap().values["stream"], "stream 1");
    assert_eq!(cannot[0].values["reason"], "exit code: 9");
}

#[test]
fn without_libraries_it_says_so_and_does_not_hurry() {
    let starts = Arc::new(AtomicU32::new(0));
    let (worker, pages) = worker(played(worker_without_libraries, starts.clone()), 1);
    play(&worker, &[GOOD], || !pages[0].codes().is_empty());
    assert_eq!(pages[0].codes(), ["decoder.library_not_found"]);
    // Whoever comes later hears it at once.
    let late = Arc::new(Page::default());
    worker.open(7, "late", SETTINGS, late.clone());
    assert_eq!(late.codes(), ["decoder.library_not_found"]);
    worker.stop();
    assert_eq!(starts.load(Ordering::Relaxed), 1);
}

#[test]
fn a_program_that_is_not_there_is_named() {
    let missing = std::env::temp_dir().join("bh-no-such-worker");
    let launch = crate::launch::program(missing.clone());
    let worker = Arc::new(Worker::new(missing.display().to_string(), launch));
    let page = Arc::new(Page::default());
    worker.open(0, "large", SETTINGS, page.clone());
    play(&worker, &[GOOD], || !page.codes().is_empty());
    worker.stop();
    let cannot = lock(&page.cannot);
    assert_eq!(cannot[0].code, "motion.no_worker");
    assert!(cannot[0].values["path"].ends_with("bh-no-such-worker"));
}
