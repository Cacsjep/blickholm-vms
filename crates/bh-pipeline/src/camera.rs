//! One camera: its streams, and what its rules make of them.

use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bh_archive::{GapReason, StreamKey};
use bh_model::id::StreamId;
use bh_model::rule::{While, wanted};
use bh_worker_link::Analysis;
use tokio::sync::{Notify, broadcast};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::detector::{Detector, Sight};
use crate::disk::Recorder;
use crate::hub::Hub;
use crate::motion::{CameraMotion, DetectedBy, MotionEvent};
use crate::parts::{Moment, Parts};
use crate::recording::Begin;
use crate::runner::{Line, run};
use crate::setup::CameraSetup;
use crate::state::{CameraState, NeededBy};
use crate::storages::{Place, Storages};
use crate::wants::{Kept, begins_at, earlier, joined, rules_before, seconds_before};

pub(crate) struct Camera {
    setup: Mutex<CameraSetup>,
    /// Of the video.
    hubs: Vec<Arc<Hub>>,
    /// Sound and metadata.
    parts: Parts,
    pub motion: Arc<CameraMotion>,
    /// What the worker sees of it.
    sight: Arc<Sight>,
    /// Wakes the task that decides.
    changed: Arc<Notify>,
    storages: Arc<Storages>,
    /// For each hub.
    kept: Mutex<Vec<Option<Kept>>>,
    /// Pages that look at the value of motion.
    watchers: Mutex<usize>,
    missing_storage: Mutex<Option<String>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Camera {
    /// Begins with its streams. It is called inside the runtime.
    pub fn start(
        setup: CameraSetup,
        storages: Arc<Storages>,
        memory: &Arc<AtomicUsize>,
        events: broadcast::Sender<MotionEvent>,
        analysis: Option<&Arc<dyn Analysis>>,
    ) -> Arc<Self> {
        let changed = Arc::new(Notify::new());
        let motion = Arc::new(CameraMotion::new(
            setup.sensor.clone(),
            events,
            changed.clone(),
        ));
        let sight = Arc::new(Sight::new(motion.clone()));
        let hubs: Vec<Arc<Hub>> = setup
            .streams
            .iter()
            .map(|stream| {
                let hub = Hub::new(stream.id.clone(), None, motion.clone(), memory.clone());
                if stream.id == setup.uses.analysis {
                    hub.set_detector(Detector::new(
                        &stream.key,
                        setup.sensitivity,
                        setup.threshold,
                        sight.clone(),
                        analysis.cloned(),
                    ));
                }
                Arc::new(hub)
            })
            .collect();
        let lines: Vec<Line> = setup
            .streams
            .iter()
            .map(|stream| Line {
                device: setup.device.clone(),
                at: setup.at.clone(),
                key: stream.key.clone(),
                transports: setup.transports.clone(),
            })
            .collect();
        let parts = Parts::new(motion.clone(), memory.clone());
        parts.change(&setup);
        let camera = Arc::new(Self {
            kept: Mutex::new(hubs.iter().map(|_| None).collect()),
            setup: Mutex::new(setup),
            hubs,
            parts,
            motion,
            sight,
            changed,
            storages,
            watchers: Mutex::new(0),
            missing_storage: Mutex::new(None),
            tasks: Mutex::new(Vec::new()),
        });
        // The needs are known before the first session is made.
        camera.decide();
        let mut tasks: Vec<JoinHandle<()>> = camera
            .hubs
            .iter()
            .zip(lines)
            .map(|(hub, line)| tokio::spawn(run(hub.clone(), line)))
            .collect();
        tasks.push(tokio::spawn(decide_on_change(camera.clone())));
        *lock(&camera.tasks) = tasks;
        camera
    }

    /// Takes another set-up over. `false`: its video differs, so the camera has to begin anew.
    pub fn change(&self, setup: &CameraSetup) -> bool {
        let mut known = lock(&self.setup);
        if !known.has_same_streams(setup) {
            return false;
        }
        if (known.sensitivity, known.threshold) != (setup.sensitivity, setup.threshold) {
            for hub in &self.hubs {
                hub.set_motion(setup.sensitivity, setup.threshold);
            }
        }
        for (hub, (before, now)) in self
            .hubs
            .iter()
            .zip(known.streams.iter().zip(&setup.streams))
        {
            if before.codec != now.codec {
                hub.try_now();
            }
        }
        self.parts.change(setup);
        *known = setup.clone();
        drop(known);
        self.changed.notify_one();
        true
    }

    /// Decides anew, as after a change of the storages.
    pub fn look_again(&self) {
        self.changed.notify_one();
    }

    pub fn hub(&self, stream: &StreamId) -> Option<Arc<Hub>> {
        let video = self.hubs.iter().find(|hub| hub.id() == stream).cloned();
        video.or_else(|| self.parts.hub(stream))
    }

    /// A person asks: what waits after a failure or was given up is tried now.
    pub fn try_now(&self) {
        for hub in &self.hubs {
            hub.try_now();
        }
        self.parts.try_now();
        self.changed.notify_one();
    }

    pub fn watch(&self, is_more: bool) {
        let mut watchers = lock(&self.watchers);
        *watchers = if is_more {
            watchers.saturating_add(1)
        } else {
            watchers.saturating_sub(1)
        };
        drop(watchers);
        self.changed.notify_one();
    }

    /// Ends the sessions, sends viewers away and closes the files.
    pub fn stop(&self, reason: GapReason) {
        for task in lock(&self.tasks).drain(..) {
            task.abort();
        }
        for hub in &self.hubs {
            hub.close(reason);
        }
        self.parts.close(reason);
    }

    pub fn state(&self) -> CameraState {
        let (sensor, sensitivity, threshold) = {
            let setup = lock(&self.setup);
            (setup.sensor.clone(), setup.sensitivity, setup.threshold)
        };
        let look = self.sight.look();
        CameraState {
            sensor,
            motion: self.motion.now(),
            sensitivity,
            threshold: match look.by {
                DetectedBy::Pictures => threshold.get(),
                DetectedBy::FrameSizes => sensitivity.threshold(),
            },
            detected_by: look.by,
            detected_why: look.why,
            cells: look.cells,
            missing_storage: lock(&self.missing_storage).clone(),
            streams: self.hubs.iter().map(|hub| hub.state()).collect(),
            parts: self.parts.state(),
        }
    }

    /// Compares what the rules want with what is done. Returns when it has to look again although
    /// nothing changed: at the end of the seconds after.
    fn decide(&self) -> Option<Instant> {
        let setup = lock(&self.setup).clone();
        let motion = self.motion.now();
        let now = Instant::now();
        let wants = wanted(&setup.rules, &setup.sensor, motion.is_on);
        let watched = *lock(&self.watchers) > 0;
        let waits_for_motion = setup
            .rules
            .iter()
            .any(|rule| rule.lasts == While::Motion && rule.reaches(&setup.sensor));
        let mut kept = lock(&self.kept);
        let mut missing = None;
        let mut next: Option<Instant> = None;
        let mut written: Vec<(&StreamId, Place)> = Vec::new();
        for ((hub, stream), kept) in self.hubs.iter().zip(&setup.streams).zip(kept.iter_mut()) {
            let of_hub = wants
                .iter()
                .filter(|want| *setup.uses.named(want.stream) == stream.id);
            let want = of_hub.cloned().reduce(joined);
            let before = want.as_ref().map_or(0, seconds_before);
            let mut needs = Vec::new();
            if stream.always_runs {
                needs.push(NeededBy::Always);
            }
            if stream.id == setup.uses.analysis && (waits_for_motion || watched) {
                needs.push(NeededBy::Motion);
            }
            if before > 0 {
                let rules = setup.rules.iter().filter(|rule| {
                    rule.reaches(&setup.sensor)
                        && *setup.uses.named(rule.record.stream) == stream.id
                });
                needs.extend(rules_before(rules).map(NeededBy::SecondsBefore));
            }

            *kept = Kept::next(kept.take(), want.as_ref(), now);
            if let Some(kept) = kept {
                next = earlier(next, kept.until);
                needs.extend(kept.writing.rules.iter().cloned().map(NeededBy::Recording));
            }
            hub.set_needs(needs, before, setup.has_use(&stream.id));
            match kept {
                Some(kept) => {
                    let named = self.storages.find(&kept.writing, &setup.storage);
                    missing = missing.or(named.missing);
                    if let Some(place) = named.place {
                        written.push((&stream.id, place.clone()));
                        let begin = Begin {
                            place,
                            from: begins_at(motion, before),
                        };
                        hub.record(begin, || {
                            let key = StreamKey::of(&setup.server, &setup.sensor, hub.id());
                            Recorder::new(key, Arc::downgrade(hub))
                        });
                    } else {
                        hub.stop_recording(GapReason::DiskFailed);
                    }
                }
                None if want.is_some() => hub.rest(),
                None => hub.stop_recording(GapReason::Disabled),
            }
        }
        *lock(&self.missing_storage) = missing;
        drop(kept);
        // The large one first.
        let place = [&setup.uses.large, &setup.uses.small]
            .into_iter()
            .find_map(|id| written.iter().find(|(stream, _)| *stream == id))
            .map(|(_, place)| place.clone());
        let moment = Moment {
            setup: &setup,
            videos: &self.hubs,
            storages: &self.storages,
            motion,
            now,
            place,
        };
        earlier(next, self.parts.decide(&moment))
    }
}

async fn decide_on_change(camera: Arc<Camera>) {
    loop {
        match camera.decide() {
            Some(next) => tokio::select! {
                () = camera.changed.notified() => {}
                () = sleep_until(next) => {}
            },
            None => camera.changed.notified().await,
        }
    }
}
