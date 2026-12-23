//! The program itself, started by the link as a recording server does it.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bh_media::UtcMicros;
use bh_model::error::ApiError;
use bh_motion::{Seen, Settings};
use bh_worker_link::{Analysis, Sink, Workers};

#[derive(Default)]
struct Page(Mutex<Vec<ApiError>>);

impl Sink for Page {
    fn seen(&self, _: UtcMicros, _: Seen) {}

    fn cannot(&self, why: ApiError) {
        self.0.lock().unwrap().push(why);
    }
}

/// This program is started without a setting, so it depends on the computer whether it finds
/// libraries. In both cases it starts, answers and ends.
#[test]
fn it_starts_and_ends_with_the_server() {
    let workers = Workers::new(PathBuf::from(env!("CARGO_BIN_EXE_bh-worker")));
    let page = Arc::new(Page::default());
    let settings = Settings {
        sensitivity: 50,
        threshold: 50,
    };
    let eye = workers.open("large", settings, page.clone());
    let began = Instant::now();
    while page.0.lock().unwrap().is_empty() && began.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    for why in page.0.lock().unwrap().iter() {
        assert!(why.code.starts_with("decoder."), "{why:?}");
    }
    drop(eye);
    let began = Instant::now();
    workers.stop();
    assert!(began.elapsed() < Duration::from_secs(5));
}
