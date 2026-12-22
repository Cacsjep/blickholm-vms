//! One camera: its streams, and what its rules make of them.

use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bh_archive::{GapReason, StreamKey};
use bh_driver::{At, Device, Transport};
use bh_model::id::{SensorId, ServerId, StorageId, StreamId};
use bh_model::rule::{BeforeFrom, RecordedStream, Rule, Wanted, While, Writing, wanted};
use bh_model::stream::Codec;
use tokio::sync::{Notify, broadcast};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::activity::Activity;
use crate::disk::Recorder;
use crate::hub::Hub;
use crate::motion::{CameraMotion, MotionEvent, Sensitivity};
use crate::recording::Begin;
use crate::runner::{Line, run};
use crate::state::{CameraState, NeededBy};
use crate::storages::Storages;

/// A stream of a camera, as the database has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamSetup {
    pub id: StreamId,
    /// The driver's key for it.
    pub key: String,
    /// Runs also while nobody needs it.
    pub always_runs: bool,
    /// What the device says it sends. When it changes, a stream that was unusable is tried again.
    pub codec: Option<Codec>,
}

/// Which streams serve which use, as `bh_model::stream::serving` finds them. One stream can serve
/// all. A stream without a use is not kept ready: its session is made when somebody needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uses {
    /// What a rule means by the large and by the small stream.
    pub large: StreamId,
    pub small: StreamId,
    /// What viewers are given.
    pub live: StreamId,
    pub live_small: StreamId,
    /// Where motion is looked for.
    pub analysis: StreamId,
}

/// Everything the pipeline needs to know of a camera.
#[derive(Clone)]
pub struct CameraSetup {
    /// The server in whose archive it is.
    pub server: ServerId,
    pub sensor: SensorId,
    /// Connected and signed in to. Another one, as after a new sign-in, starts the streams anew.
    pub device: Arc<dyn Device>,
    pub at: At,
    /// In the order they are tried.
    pub transports: Vec<Transport>,
    pub streams: Vec<StreamSetup>,
    pub uses: Uses,
    /// Of this server, also those for other cameras.
    pub rules: Arc<[Rule]>,
    pub storage: StorageId,
    pub sensitivity: Sensitivity,
}

impl CameraSetup {
    fn has_use(&self, stream: &StreamId) -> bool {
        let uses = &self.uses;
        // Rules have no choice for the large stream, but only some of them record the small one.
        let records_small = || {
            self.rules.iter().any(|rule| {
                rule.record.stream == RecordedStream::Small && rule.reaches(&self.sensor)
            })
        };
        [&uses.large, &uses.live, &uses.live_small, &uses.analysis].contains(&stream)
            || (uses.small == *stream && records_small())
    }

    /// Whether the sessions can stay as they are with the other set-up.
    fn has_same_streams(&self, other: &Self) -> bool {
        self.server == other.server
            && Arc::ptr_eq(&self.device, &other.device)
            && self.at == other.at
            && self.transports == other.transports
            && self.streams.len() == other.streams.len()
            && self.streams.iter().zip(&other.streams).all(|(a, b)| {
                // The codec comes with the frames, too.
                (&a.id, &a.key, a.always_runs) == (&b.id, &b.key, b.always_runs)
            })
            && self.uses.analysis == other.uses.analysis
    }
}

pub(crate) struct Camera {
    setup: Mutex<CameraSetup>,
    pub hubs: Vec<Arc<Hub>>,
    pub motion: Arc<CameraMotion>,
    /// Wakes the task that decides.
    changed: Arc<Notify>,
    storages: Arc<Storages>,
    /// For each hub: what is written, and until when it goes on after the reason ended.
    kept: Mutex<Vec<Option<Kept>>>,
    /// Pages that look at the value of motion.
    watchers: Mutex<usize>,
    missing_storage: Mutex<Option<String>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

struct Kept {
    writing: Writing,
    until: Option<Instant>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Camera {
    /// Begins with its streams. It is called inside the runtime.
    pub fn start(
        setup: CameraSetup,
        storages: Arc<Storages>,
        memory: &Arc<AtomicUsize>,
        events: broadcast::Sender<MotionEvent>,
    ) -> Arc<Self> {
        let changed = Arc::new(Notify::new());
        let motion = Arc::new(CameraMotion::new(
            setup.sensor.clone(),
            events,
            changed.clone(),
        ));
        let hubs: Vec<Arc<Hub>> = setup
            .streams
            .iter()
            .map(|stream| {
                let hub = Hub::new(stream.id.clone(), motion.clone(), memory.clone());
                if stream.id == setup.uses.analysis {
                    hub.set_source(Some(Box::new(Activity::new(setup.sensitivity))));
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
        let camera = Arc::new(Self {
            kept: Mutex::new(hubs.iter().map(|_| None).collect()),
            setup: Mutex::new(setup),
            hubs,
            motion,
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

    /// Takes another set-up over. `false`: its streams differ, so the camera has to begin anew.
    pub fn change(&self, setup: &CameraSetup) -> bool {
        let mut known = lock(&self.setup);
        if !known.has_same_streams(setup) {
            return false;
        }
        if known.sensitivity != setup.sensitivity {
            for hub in &self.hubs {
                hub.set_sensitivity(setup.sensitivity);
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
        *known = setup.clone();
        drop(known);
        self.changed.notify_one();
        true
    }

    /// Decides anew, as after a change of the storages.
    pub fn look_again(&self) {
        self.changed.notify_one();
    }

    pub fn hub(&self, stream: &StreamId) -> Option<&Arc<Hub>> {
        self.hubs.iter().find(|hub| hub.id() == stream)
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
    }

    pub fn state(&self) -> CameraState {
        let (sensor, sensitivity) = {
            let setup = lock(&self.setup);
            (setup.sensor.clone(), setup.sensitivity)
        };
        CameraState {
            sensor,
            motion: self.motion.now(),
            sensitivity,
            missing_storage: lock(&self.missing_storage).clone(),
            streams: self.hubs.iter().map(|hub| hub.state()).collect(),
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
                needs.extend(rules_before(&setup, &stream.id).map(NeededBy::SecondsBefore));
            }

            let is_recorded = want.is_some();
            *kept = match (want.and_then(|want| want.now), kept.take()) {
                (Some(writing), _) => Some(Kept {
                    writing,
                    until: None,
                }),
                (None, Some(known)) => {
                    let after = Duration::from_secs(u64::from(known.writing.after.get()));
                    let until = known.until.unwrap_or(now + after);
                    (is_recorded && until > now).then_some(Kept {
                        until: Some(until),
                        ..known
                    })
                }
                (None, None) => None,
            };
            if let Some(kept) = kept {
                next = [next, kept.until].into_iter().flatten().min();
                needs.extend(kept.writing.rules.iter().cloned().map(NeededBy::Recording));
            }
            hub.set_needs(needs, before, setup.has_use(&stream.id));
            match kept {
                Some(kept) => {
                    let named = self.storages.find(&kept.writing, &setup.storage);
                    missing = missing.or(named.missing);
                    // From the seconds before the motion, or from now for a rule that always lasts.
                    let since = if motion.is_on { motion.since } else { None };
                    let from = since.map_or(i64::MAX, |since| {
                        since.get().saturating_sub(i64::from(before) * 1_000_000)
                    });
                    if let Some(place) = named.place {
                        let begin = Begin {
                            disk: place.disk,
                            storage: place.name,
                            days: place.days,
                            from,
                        };
                        hub.record(begin, || recorder(hub, &setup));
                    } else {
                        hub.stop_recording(GapReason::DiskFailed);
                    }
                }
                None if is_recorded => hub.rest(),
                None => hub.stop_recording(GapReason::Disabled),
            }
        }
        *lock(&self.missing_storage) = missing;
        next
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

fn recorder(hub: &Arc<Hub>, setup: &CameraSetup) -> Recorder {
    let key = StreamKey::of(&setup.server, &setup.sensor, hub.id());
    Recorder::new(key, Arc::downgrade(hub))
}

impl Uses {
    fn named(&self, stream: RecordedStream) -> &StreamId {
        match stream {
            RecordedStream::Large => &self.large,
            RecordedStream::Small => &self.small,
        }
    }
}

/// None when the rule saves the bandwidth: then this stream begins with the motion.
fn seconds_before(want: &Wanted) -> u8 {
    match want.before_from {
        BeforeFrom::SameStream => want.before.get(),
        BeforeFrom::Small => 0,
    }
}

fn rules_before<'a>(
    setup: &'a CameraSetup,
    stream: &'a StreamId,
) -> impl Iterator<Item = bh_model::id::RuleId> + 'a {
    setup
        .rules
        .iter()
        .filter(move |rule| {
            rule.lasts == While::Motion
                && rule.record.before.get() > 0
                && rule.reaches(&setup.sensor)
                && setup.uses.named(rule.record.stream) == stream
        })
        .map(|rule| rule.id.clone())
}

/// What two entries want of one stream, when the camera has only one for the large and the small.
fn joined(a: Wanted, b: Wanted) -> Wanted {
    let is_same = a.before_from == BeforeFrom::SameStream || b.before_from == a.before_from;
    Wanted {
        stream: a.stream,
        before: a.before.max(b.before),
        before_from: if is_same {
            a.before_from
        } else {
            b.before_from
        },
        now: match (a.now, b.now) {
            (Some(a), Some(b)) => Some(Writing {
                after: a.after.max(b.after),
                storage: if a.storage.is_some() && a.days >= b.days {
                    a.storage
                } else {
                    b.storage.or(a.storage)
                },
                days: a.days.max(b.days),
                or_storage_days: a.or_storage_days || b.or_storage_days,
                sound: a.sound || b.sound,
                metadata: a.metadata || b.metadata,
                rules: a.rules.into_iter().chain(b.rules).collect(),
            }),
            (a, b) => a.or(b),
        },
    }
}
