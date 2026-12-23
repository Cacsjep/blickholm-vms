//! Sound and metadata of a camera: recorded beside its video, each through a session and a hub of
//! its own. The video comes first: a part is opened after it and given up for it.

use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

use bh_archive::{GapReason, PartKind, StreamKey};
use bh_model::error::ApiError;
use bh_model::id::StreamId;
use bh_model::rule::{Cameras, Record, Rule, wanted};
use bh_model::stream::StreamKind;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::camera::lock;
use crate::disk::Recorder;
use crate::hub::Hub;
use crate::motion::{CameraMotion, Motion};
use crate::parts::gate::Gate;
use crate::recording::Begin;
use crate::runner::{Line, run};
use crate::setup::{CameraSetup, PartSetup};
use crate::state::{NeededBy, PartState, Phase};
use crate::storages::{Place, Storages};
use crate::wants::{Kept, begins_at, earlier, joined, rules_before, seconds_before};

mod gate;

struct Part {
    kind: PartKind,
    setup: PartSetup,
    hub: Arc<Hub>,
    kept: Mutex<Option<Kept>>,
    task: JoinHandle<()>,
}

pub(crate) struct Parts {
    list: Mutex<Vec<Arc<Part>>>,
    gate: Mutex<Gate>,
    motion: Arc<CameraMotion>,
    memory: Arc<AtomicUsize>,
}

/// What the camera knows when it decides.
pub(crate) struct Moment<'a> {
    pub setup: &'a CameraSetup,
    pub videos: &'a [Arc<Hub>],
    pub storages: &'a Storages,
    pub motion: Motion,
    pub now: Instant,
    /// Where video is written now.
    pub place: Option<Place>,
}

impl Parts {
    pub fn new(motion: Arc<CameraMotion>, memory: Arc<AtomicUsize>) -> Self {
        Self {
            list: Mutex::new(Vec::new()),
            gate: Mutex::default(),
            motion,
            memory,
        }
    }

    /// Ends those that are gone and adds the new ones, which wait until they are let in. It is
    /// called inside the runtime.
    pub fn change(&self, setup: &CameraSetup) {
        let mut list = lock(&self.list);
        list.retain(|part| {
            let stays = setup.parts.contains(&part.setup);
            if !stays {
                part.close(GapReason::Disabled);
            }
            stays
        });
        for new in &setup.parts {
            let kind = match new.kind {
                StreamKind::Video => continue,
                StreamKind::Sound => PartKind::Sound,
                StreamKind::Metadata => PartKind::Metadata,
            };
            if list.iter().any(|part| part.setup == *new) {
                continue;
            }
            let hub = Hub::new(
                new.id.clone(),
                Some(kind),
                self.motion.clone(),
                self.memory.clone(),
            );
            let hub = Arc::new(hub);
            let line = Line {
                device: setup.device.clone(),
                at: setup.at.clone(),
                key: new.key.clone(),
                transports: setup.transports.clone(),
            };
            list.push(Arc::new(Part {
                kind,
                setup: new.clone(),
                task: tokio::spawn(run(hub.clone(), line)),
                hub,
                kept: Mutex::new(None),
            }));
        }
    }

    pub fn hub(&self, stream: &StreamId) -> Option<Arc<Hub>> {
        lock(&self.list)
            .iter()
            .find(|part| part.setup.id == *stream)
            .map(|part| part.hub.clone())
    }

    pub fn try_now(&self) {
        lock(&self.gate).unbar();
        for part in lock(&self.list).iter() {
            part.hub.try_now();
        }
    }

    pub fn close(&self, reason: GapReason) {
        for part in lock(&self.list).drain(..) {
            part.close(reason);
        }
    }

    pub fn state(&self) -> Vec<PartState> {
        let is_barred = lock(&self.gate).is_barred();
        lock(&self.list)
            .iter()
            .map(|part| PartState {
                kind: part.setup.kind,
                stream: part.hub.state(),
                given_up: is_barred.then(|| given_up(part.kind)),
            })
            .collect()
    }

    /// Compares what the rules want with what is done. Returns when to look again.
    pub fn decide(&self, moment: &Moment<'_>) -> Option<Instant> {
        let list = lock(&self.list).clone();
        let videos: Vec<_> = moment.videos.iter().map(|hub| hub.glance()).collect();
        let are_closed = !list.iter().any(|part| part.has_session());
        let (is_open, is_barred, tries, mut next) = {
            let mut gate = lock(&self.gate);
            let tries = gate.step(moment.now, &videos, are_closed);
            (gate.is_open(), gate.is_barred(), tries, gate.next())
        };
        if tries {
            let full = moment.videos.iter().zip(&videos);
            for (hub, _) in full.filter(|(_, video)| video.is_full) {
                hub.try_now();
            }
        }
        for part in &list {
            next = earlier(next, part.decide(moment, is_open, is_barred));
        }
        next
    }
}

impl Part {
    fn close(&self, reason: GapReason) {
        self.task.abort();
        self.hub.close(reason);
    }

    fn has_session(&self) -> bool {
        matches!(
            self.hub.glance().phase,
            Phase::Preparing | Phase::Ready | Phase::Starting | Phase::Running
        )
    }

    fn decide(&self, moment: &Moment<'_>, is_open: bool, is_barred: bool) -> Option<Instant> {
        let Moment { setup, motion, .. } = moment;
        let rules: Vec<Rule> = setup
            .rules
            .iter()
            .filter(|rule| wants(self.kind, &rule.record) && rule.reaches(&setup.sensor))
            .map(for_this_camera)
            .collect();
        // It belongs to the large and to the small stream alike.
        let want = wanted(&rules, &setup.sensor, motion.is_on)
            .into_iter()
            .reduce(joined);
        let mut kept = lock(&self.kept);
        *kept = Kept::next(kept.take(), want.as_ref(), moment.now);
        let next = kept.as_ref().and_then(|kept| kept.until);
        let Some(want) = want.filter(|_| is_open) else {
            self.hub.set_needs(Vec::new(), 0, false);
            self.hub.stop_recording(if is_barred {
                GapReason::StreamLost
            } else {
                GapReason::Disabled
            });
            return next;
        };
        let before = seconds_before(&want);
        let mut needs = Vec::new();
        if before > 0 {
            needs.extend(rules_before(rules.iter()).map(NeededBy::SecondsBefore));
        }
        if let Some(kept) = &*kept {
            needs.extend(kept.writing.rules.iter().cloned().map(NeededBy::Recording));
        }
        self.hub.set_needs(needs, before, true);
        let Some(kept) = &*kept else {
            self.hub.rest();
            return next;
        };
        // Beside the video, so that both are kept and deleted together.
        let own = || moment.storages.find(&kept.writing, &setup.storage).place;
        if let Some(place) = moment.place.clone().or_else(own) {
            let begin = Begin {
                place,
                from: begins_at(*motion, before),
            };
            self.hub.record(begin, || {
                let key =
                    StreamKey::of_part(&setup.server, &setup.sensor, self.hub.id(), self.kind);
                Recorder::new(key, Arc::downgrade(&self.hub))
            });
        } else {
            self.hub.stop_recording(GapReason::DiskFailed);
        }
        next
    }
}

fn wants(kind: PartKind, record: &Record) -> bool {
    match kind {
        PartKind::Sound => record.sound,
        PartKind::Metadata => record.metadata,
    }
}

/// The rule without its lists of cameras, which can be long. It reaches this one.
fn for_this_camera(rule: &Rule) -> Rule {
    Rule {
        id: rule.id.clone(),
        name: rule.name.clone(),
        is_on: true,
        cameras: Cameras::Any,
        but_not: Vec::new(),
        lasts: rule.lasts,
        record: rule.record.clone(),
    }
}

fn given_up(kind: PartKind) -> ApiError {
    let kind = kind.as_str();
    let sentence = format!(
        "The {kind} of the camera is not recorded for some minutes, because the camera has no more \
         sessions and the video comes first: close other programs that show this camera, or allow \
         more sessions in it."
    );
    ApiError::new("pipeline.part_given_up", sentence).with("kind", kind)
}
