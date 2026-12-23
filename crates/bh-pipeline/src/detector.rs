//! Finds the motion of a camera in its analysis stream. The pictures are looked at by a worker, a
//! program of its own; while it cannot, the sizes of the frames have to do. Both hand over the
//! same reading, so nothing behind this knows which of them it was.

use std::sync::{Arc, Mutex};

use bh_media::{Frame, UtcMicros};
use bh_model::error::ApiError;
use bh_motion::{Cells, Seen, Settings};
use bh_worker_link::{Analysis, Eye, Sink};

use crate::activity::Activity;
use crate::camera::lock;
use crate::motion::{CameraMotion, DetectedBy, Reading, Sensitivity, Threshold};

/// Motion lasts so long after the last picture that showed it. What moves stands still at times.
const HOLD: i64 = 2_000_000;
/// The worker says something of each stream several times a second. After so long without a word
/// it does not keep up: longer than from one key frame to the next.
const LATE: i64 = 10_000_000;

pub(crate) struct Detector {
    activity: Activity,
    sight: Arc<Sight>,
    /// `None` in a server without workers.
    analysis: Option<Arc<dyn Analysis>>,
    /// The driver's key of the stream.
    name: String,
    settings: Settings,
    /// The worker looks at it, because somebody waits for motion.
    eye: Option<Box<dyn Eye>>,
}

impl Detector {
    pub fn new(
        name: &str,
        sensitivity: Sensitivity,
        threshold: Threshold,
        sight: Arc<Sight>,
        analysis: Option<Arc<dyn Analysis>>,
    ) -> Self {
        Self {
            activity: Activity::new(sensitivity),
            sight,
            analysis,
            name: name.to_owned(),
            settings: settings(sensitivity, threshold),
            eye: None,
        }
    }

    pub fn set(&mut self, sensitivity: Sensitivity, threshold: Threshold) {
        self.activity.set_sensitivity(sensitivity);
        self.settings = settings(sensitivity, threshold);
        if let Some(eye) = &self.eye {
            eye.set(self.settings);
        }
    }

    /// Whether anybody waits for motion. Decoding costs too much to do it for nobody.
    pub fn set_wanted(&mut self, is_wanted: bool) {
        if !is_wanted {
            if self.eye.take().is_some() {
                self.sight.closed();
            }
        } else if self.eye.is_none()
            && let Some(analysis) = &self.analysis
        {
            let sight = self.sight.clone();
            self.eye = Some(analysis.open(&self.name, self.settings, sight));
        }
    }

    /// Returns at once. `None`: the worker finds the motion, and says it when it has seen it.
    pub fn frame(&mut self, frame: &Arc<Frame>) -> Option<Reading> {
        // It always learns, so that it can take over in any moment.
        let reading = self.activity.frame(frame);
        let mut decides = false;
        if let Some(eye) = &self.eye {
            decides = self.sight.expects(frame.arrival());
            eye.frame(frame);
        }
        (!decides).then_some(reading)
    }

    /// The stream ended or was paused: what comes next does not follow.
    pub fn lost(&mut self) {
        self.activity.lost();
        self.sight.closed();
        if let Some(eye) = &self.eye {
            eye.lost();
        }
    }
}

fn settings(sensitivity: Sensitivity, threshold: Threshold) -> Settings {
    Settings {
        sensitivity: sensitivity.get(),
        threshold: threshold.get(),
    }
}

/// What the worker sees of a camera. It speaks from a thread of its own.
pub(crate) struct Sight {
    motion: Arc<CameraMotion>,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// The first frame since the stream runs. What is said of older ones comes too late.
    first: Option<i64>,
    /// The picture that was seen last; while there is one, the worker decides.
    seen: Option<i64>,
    cells: Option<Cells>,
    motion_until: i64,
    why: Option<ApiError>,
}

/// For the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Look {
    pub by: DetectedBy,
    pub why: Option<ApiError>,
    pub cells: Option<Cells>,
}

impl Sight {
    pub fn new(motion: Arc<CameraMotion>) -> Self {
        Self {
            motion,
            inner: Mutex::default(),
        }
    }

    pub fn look(&self) -> Look {
        let inner = lock(&self.inner);
        Look {
            by: match inner.seen {
                Some(_) => DetectedBy::Pictures,
                None => DetectedBy::FrameSizes,
            },
            why: inner.why.clone(),
            cells: inner.cells,
        }
    }

    /// A frame goes to the worker. Whether the worker decides about motion.
    fn expects(&self, at: UtcMicros) -> bool {
        let mut inner = lock(&self.inner);
        let first = *inner.first.get_or_insert(at.get());
        let last = inner.seen.unwrap_or(first);
        if inner.why.is_none() && at.get().saturating_sub(last) > LATE {
            inner.cannot(too_slow());
        }
        inner.seen.is_some()
    }

    fn closed(&self) {
        let mut inner = lock(&self.inner);
        let why = inner.why.take();
        // Why it cannot is still true when the stream runs again.
        *inner = Inner {
            why,
            ..Inner::default()
        };
    }
}

impl Inner {
    fn cannot(&mut self, why: ApiError) {
        self.seen = None;
        self.cells = None;
        self.motion_until = 0;
        self.why = Some(why);
    }
}

impl Sink for Sight {
    fn seen(&self, at: UtcMicros, seen: Seen) {
        // Held until the reading is handed over: a stream that ends has the last word.
        let mut inner = lock(&self.inner);
        let time = at.get();
        if inner.first.is_none_or(|first| time < first) {
            return;
        }
        if seen.is_motion {
            inner.motion_until = time.saturating_add(HOLD);
        }
        inner.seen = Some(time);
        inner.why = None;
        inner.cells = Some(seen.cells);
        let reading = Reading {
            is_on: time < inner.motion_until,
            value: seen.value,
        };
        self.motion.read(reading, at);
    }

    fn cannot(&self, why: ApiError) {
        lock(&self.inner).cannot(why);
    }
}

fn too_slow() -> ApiError {
    ApiError::new(
        "motion.worker_too_slow",
        "The program that looks at the pictures does not keep up with this camera, because the \
         computer has too much to do or the stream for the analysis is too large: choose a \
         smaller stream for it, or give this server fewer cameras.",
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use bh_model::id::SensorId;
    use tokio::sync::{Notify, broadcast};

    use super::*;
    use crate::testing::{frame, shown};

    /// An eye that only counts, and leaves the seeing to the test.
    #[derive(Default)]
    struct Counted(Arc<AtomicU32>);

    impl Eye for Counted {
        fn frame(&self, _: &Arc<Frame>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }

        fn set(&self, _: Settings) {}

        fn lost(&self) {}
    }

    impl Analysis for Counted {
        fn open(&self, _: &str, _: Settings, _: Arc<dyn Sink>) -> Box<dyn Eye> {
            Box::new(Self(self.0.clone()))
        }

        fn stop(&self) {}
    }

    fn picture(value: u8, is_motion: bool) -> Seen {
        Seen {
            value,
            is_motion,
            cells: Cells([value; bh_motion::CELL_BYTES]),
        }
    }

    struct Scene {
        detector: Detector,
        sight: Arc<Sight>,
        motion: Arc<CameraMotion>,
        looked_at: Arc<AtomicU32>,
    }

    fn scene() -> Scene {
        let sensor = SensorId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap();
        let motion = CameraMotion::new(sensor, broadcast::Sender::new(4), Arc::new(Notify::new()));
        let motion = Arc::new(motion);
        let sight = Arc::new(Sight::new(motion.clone()));
        let counted = Counted::default();
        let looked_at = counted.0.clone();
        let detector = Detector::new(
            "large",
            Sensitivity::USUAL,
            Threshold::USUAL,
            sight.clone(),
            Some(Arc::new(counted)),
        );
        Scene {
            detector,
            sight,
            motion,
            looked_at,
        }
    }

    #[test]
    fn the_worker_decides_from_its_first_picture_on_until_it_cannot() {
        let mut scene = scene();
        assert!(scene.detector.frame(&frame(0, 300)).is_some());
        assert_eq!(scene.looked_at.load(Ordering::Relaxed), 0);
        scene.detector.set_wanted(true);
        assert!(scene.detector.frame(&frame(1, 300)).is_some());
        assert_eq!(scene.looked_at.load(Ordering::Relaxed), 1);

        scene.sight.seen(shown(1), picture(70, true));
        assert!(scene.detector.frame(&frame(2, 300)).is_none());
        let look = scene.sight.look();
        assert_eq!((look.by, look.why), (DetectedBy::Pictures, None));
        assert_eq!(look.cells, Some(picture(70, true).cells));
        let now = scene.motion.now();
        assert_eq!(
            (now.is_on, now.value, now.since),
            (true, 70, Some(shown(1)))
        );
        // It lasts two seconds longer than what is seen.
        scene.sight.seen(shown(50), picture(3, false));
        assert!(scene.motion.now().is_on);
        scene.sight.seen(shown(51), picture(3, false));
        assert!(!scene.motion.now().is_on);

        scene.sight.cannot(ApiError::new("motion.no_worker", "No."));
        assert!(scene.detector.frame(&frame(52, 300)).is_some());
        let look = scene.sight.look();
        assert_eq!((look.by, look.cells), (DetectedBy::FrameSizes, None));
        assert_eq!(look.why.unwrap().code, "motion.no_worker");
    }

    #[test]
    fn what_is_said_after_the_end_of_the_stream_is_too_late() {
        let mut scene = scene();
        scene.detector.set_wanted(true);
        scene.detector.frame(&frame(0, 300));
        scene.detector.lost();
        scene.sight.seen(shown(0), picture(70, true));
        scene.detector.frame(&frame(10, 300));
        scene.sight.seen(shown(9), picture(70, true));
        assert!(!scene.motion.now().is_on);
        assert_eq!(scene.sight.look().by, DetectedBy::FrameSizes);
        scene.sight.seen(shown(10), picture(70, true));
        assert!(scene.motion.now().is_on);
    }

    #[test]
    fn a_worker_without_a_word_does_not_decide_for_ever() {
        let mut scene = scene();
        scene.detector.set_wanted(true);
        scene.detector.frame(&frame(0, 300));
        scene.sight.seen(shown(0), picture(70, true));
        assert!(scene.detector.frame(&frame(250, 300)).is_none());
        assert!(scene.detector.frame(&frame(251, 300)).is_some());
        assert_eq!(
            scene.sight.look().why.unwrap().code,
            "motion.worker_too_slow"
        );
        scene.sight.seen(shown(251), picture(0, false));
        assert!(scene.detector.frame(&frame(252, 300)).is_none());
        assert!(scene.sight.look().why.is_none());
    }
}
