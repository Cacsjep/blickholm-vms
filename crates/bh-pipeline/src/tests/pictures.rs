//! Motion that a worker finds.

use std::sync::Mutex;

use bh_media::Frame;
use bh_model::error::ApiError;
use bh_motion::{Cells, Seen, Settings};
use bh_worker_link::{Analysis, Eye, Sink};

use super::*;
use crate::DetectedBy;

/// A worker that takes large frames for motion, and sees everything at once.
#[derive(Default)]
struct Worker {
    /// The streams that are looked at, and with what settings.
    open: Arc<Mutex<Vec<(String, Settings)>>>,
    is_broken: Arc<Mutex<bool>>,
}

struct Looking {
    name: String,
    settings: Mutex<Settings>,
    sink: Arc<dyn Sink>,
    open: Arc<Mutex<Vec<(String, Settings)>>>,
    is_broken: Arc<Mutex<bool>>,
}

impl Analysis for Worker {
    fn open(&self, name: &str, settings: Settings, sink: Arc<dyn Sink>) -> Box<dyn Eye> {
        self.open.lock().unwrap().push((name.into(), settings));
        Box::new(Looking {
            name: name.into(),
            settings: Mutex::new(settings),
            sink,
            open: self.open.clone(),
            is_broken: self.is_broken.clone(),
        })
    }

    fn stop(&self) {}
}

impl Eye for Looking {
    fn frame(&self, frame: &Arc<Frame>) {
        if *self.is_broken.lock().unwrap() {
            let why = ApiError::new("motion.worker_ended", "It ended.");
            return self.sink.cannot(why);
        }
        // A key frame is always large and says nothing.
        if frame.is_key_frame() {
            return;
        }
        let value = if frame.payload().len() > 1_000 { 40 } else { 0 };
        let seen = Seen {
            value,
            is_motion: value >= self.settings.lock().unwrap().threshold,
            cells: Cells::NONE,
        };
        self.sink.seen(frame.arrival(), seen);
    }

    fn set(&self, settings: Settings) {
        *self.settings.lock().unwrap() = settings;
    }

    fn lost(&self) {}
}

impl Drop for Looking {
    fn drop(&mut self) {
        self.open
            .lock()
            .unwrap()
            .retain(|(name, _)| *name != self.name);
    }
}

impl Scene {
    fn state(&self) -> crate::CameraState {
        self.pipeline.state(&sensor()).unwrap()
    }
}

#[tokio::test(start_paused = true)]
async fn motion_in_the_pictures_records_as_the_threshold_says() {
    let worker = Worker::default();
    let is_broken = worker.is_broken.clone();
    let scene = Scene::with(vec![shipped()], Pipeline::with_analysis(Arc::new(worker))).await;
    assert_eq!(scene.state().detected_by, DetectedBy::FrameSizes);
    scene.camera.play(100, 300).await;
    let state = scene.state();
    assert_eq!(
        (state.detected_by, state.threshold),
        (DetectedBy::Pictures, 50)
    );
    assert!(state.cells.is_some() && state.detected_why.is_none());
    // The value is 40, which the sizes of the frames alone would take for motion.
    scene.camera.play(100, 6_000).await;
    let state = scene.state();
    assert_eq!((state.motion.value, state.motion.is_on), (40, false));
    assert!(state.streams[0].recording.is_none());

    let mut setup = scene.setup(vec![shipped()]);
    setup.threshold = Threshold::new(40).unwrap();
    scene.pipeline.put_camera(setup);
    scene.camera.play(20, 6_000).await;
    let state = scene.state();
    assert!(state.motion.is_on && state.streams[0].recording.clone().unwrap().is_on);
    assert_eq!((state.threshold, scene.starts()), (40, 1));

    *is_broken.lock().unwrap() = true;
    scene.camera.play(10, 300).await;
    let state = scene.state();
    assert_eq!(
        (state.detected_by, state.threshold),
        (DetectedBy::FrameSizes, 50)
    );
    assert_eq!(state.detected_why.unwrap().code, "motion.worker_ended");
    assert!(state.cells.is_none());
}

#[tokio::test(start_paused = true)]
async fn nothing_is_decoded_while_nobody_waits_for_motion() {
    let worker = Worker::default();
    let open = worker.open.clone();
    let names = || -> Vec<String> {
        let open = open.lock().unwrap();
        open.iter().map(|(name, _)| name.clone()).collect()
    };
    let scene = Scene::with(vec![always()], Pipeline::with_analysis(Arc::new(worker))).await;
    scene.camera.play(10, 300).await;
    assert!(scene.camera.is_running("large") && names().is_empty());
    let watch = scene.pipeline.watch_motion(&sensor()).unwrap();
    sleep(Duration::from_millis(1)).await;
    assert_eq!(names(), ["large"]);
    drop(watch);
    sleep(Duration::from_millis(1)).await;
    assert!(names().is_empty());
}
