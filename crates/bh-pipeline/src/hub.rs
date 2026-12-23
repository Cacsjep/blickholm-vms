//! The hub of one stream: takes the frames from the driver and shares them by reference with the
//! recording, the viewers and the source of motion. Nothing here waits, so no reader slows the
//! driver or another reader.

mod document;
mod take;

use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bh_archive::{GapReason, PartKind};
use bh_driver::{DriverError, Sink, StartFacts, Step, Transport};
use bh_media::Frame;
use bh_model::error::ApiError;
use bh_model::id::StreamId;
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::buffer::{Buffer, Held};
use crate::detector::Detector;
use crate::disk::Recorder;
use crate::motion::{CameraMotion, Reading, Sensitivity, Threshold};
use crate::recording::{Begin, Recording};
use crate::state::{Counts, NeededBy, Phase, RecordingState, StreamState};
use crate::viewer::{Seat, Viewer};
use take::HubSink;

/// A camera is asked for a key frame not more often than this.
const KEY_FRAME_EVERY: Duration = Duration::from_secs(2);
/// A viewer joins with the group that is running unless it is longer than this.
const LONGEST_JOIN: usize = 100;

pub(crate) struct Hub {
    id: StreamId,
    /// `None`: video.
    part: Option<PartKind>,
    motion: Arc<CameraMotion>,
    /// Wakes the task that holds the session.
    pub wake: Notify,
    inner: Mutex<Inner>,
}

/// How a stream does, for the others of its camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Glance {
    pub is_needed: bool,
    pub phase: Phase,
    /// It waits because the device gives no more sessions.
    pub is_full: bool,
}

struct Inner {
    /// Of the session whose frames count, while it was started.
    session: u64,
    is_open: bool,
    number: u64,
    buffer: Buffer,
    last_key: Option<Arc<Frame>>,
    seats: Vec<Seat>,
    next_seat: u64,
    /// Why it is needed, apart from viewers.
    needs: Vec<NeededBy>,
    /// A session is kept ready also while nobody needs it.
    is_kept: bool,
    recording: Option<Recording>,
    /// Of the analysis stream.
    detector: Option<Detector>,
    ended: Option<DriverError>,
    key_wanted: bool,
    key_asked: Option<Instant>,
    try_now: bool,
    phase: Phase,
    step: Option<Step>,
    error: Option<ApiError>,
    again_at: Option<Instant>,
    start: Option<StartFacts>,
    transport: Option<Transport>,
    transport_changed: Option<ApiError>,
    counts: Counts,
    /// The camera was removed: nothing begins any more.
    is_closed: bool,
}

impl Hub {
    pub fn new(
        id: StreamId,
        part: Option<PartKind>,
        motion: Arc<CameraMotion>,
        memory: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            id,
            part,
            motion,
            wake: Notify::new(),
            inner: Mutex::new(Inner {
                session: 0,
                is_open: false,
                number: 0,
                buffer: Buffer::new(memory),
                last_key: None,
                seats: Vec::new(),
                next_seat: 0,
                needs: Vec::new(),
                is_kept: false,
                recording: None,
                detector: None,
                ended: None,
                key_wanted: false,
                key_asked: None,
                try_now: false,
                phase: Phase::Idle,
                step: None,
                error: None,
                again_at: None,
                start: None,
                transport: None,
                transport_changed: None,
                counts: Counts::default(),
                is_closed: false,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn id(&self) -> &StreamId {
        &self.id
    }

    // For the camera, which knows the rules.

    pub fn set_detector(&self, detector: Detector) {
        self.lock().detector = Some(detector);
    }

    pub fn set_motion(&self, sensitivity: Sensitivity, threshold: Threshold) {
        if let Some(detector) = &mut self.lock().detector {
            detector.set(sensitivity, threshold);
        }
    }

    /// What it is needed for, how many seconds of the past have to be at hand, and whether it is
    /// kept ready without a need.
    pub fn set_needs(&self, needs: Vec<NeededBy>, before: u8, is_kept: bool) {
        let mut inner = self.lock();
        inner.buffer.set_before(before);
        if let Some(detector) = &mut inner.detector {
            detector.set_wanted(needs.contains(&NeededBy::Motion));
        }
        if inner.needs != needs || inner.is_kept != is_kept {
            inner.needs = needs;
            inner.is_kept = is_kept;
            self.wake.notify_one();
        }
    }

    /// Begins or goes on. What is in memory from the wanted moment on comes first, without what is
    /// on the disk already. `recorder` is for a
    /// storage that is new to the stream.
    pub fn record(&self, begin: Begin, recorder: impl FnOnce() -> Recorder) {
        let mut inner = self.lock();
        if inner.is_closed {
            return;
        }
        let Inner {
            buffer,
            recording,
            number,
            ..
        } = &mut *inner;
        let is_same = recording
            .as_ref()
            .is_some_and(|known| Arc::ptr_eq(&known.disk, &begin.place.disk));
        let mut is_moved = false;
        if !is_same && let Some(known) = recording.take() {
            is_moved = known.is_on;
            known.disk.finish(&known.recorder, GapReason::Disabled);
        }
        let recording = recording.get_or_insert_with(|| Recording {
            recorder: Arc::new(recorder()),
            disk: begin.place.disk,
            storage: String::new(),
            days: None,
            is_on: false,
            next: 0,
            is_paused: true,
            skips: false,
        });
        recording.storage = begin.place.name;
        recording.days = begin.place.days;
        if recording.is_on {
            return;
        }
        recording.is_on = true;
        // Another disk begins with the picture of now, not with the past the old one has.
        let from = if is_moved { i64::MAX } else { begin.from };
        let Some(mut first) = buffer.start_at(from) else {
            return;
        };
        if self.part.is_some() {
            // The document before can be minutes old, and nothing is needed to decode the next.
            let is_wanted = |held: &&Held| held.frame.arrival().get() >= from;
            first = buffer
                .from(first)
                .find(is_wanted)
                .map_or(*number, |held| held.number);
        }
        if first > recording.next {
            recording.pause(GapReason::NoMotion);
        }
        for held in buffer.from(first.max(recording.next)) {
            recording.give(held);
        }
    }

    /// Stops writing. The writer hears of a gap only when it is certain: motion that comes back
    /// soon goes on without one.
    pub fn rest(&self) {
        if let Some(recording) = &mut self.lock().recording {
            recording.is_on = false;
        }
    }

    /// No rule records this stream any more.
    pub fn stop_recording(&self, reason: GapReason) {
        if let Some(recording) = self.lock().recording.take() {
            recording.disk.finish(&recording.recorder, reason);
        }
    }

    // For viewers.

    pub fn join(self: &Arc<Self>) -> Viewer {
        let mut inner = self.lock();
        let number = inner.next_seat;
        inner.next_seat = number.saturating_add(1);
        let (mut seat, frames) = Seat::new(number);
        let group = inner.buffer.group().count();
        if (1..=LONGEST_JOIN).contains(&group) {
            for held in inner.buffer.group() {
                seat.give(&held.frame, true);
            }
        } else if group > 0 {
            inner.want_key_frame();
        }
        if !inner.is_closed {
            inner.seats.push(seat);
        }
        let last_known = (group == 0).then(|| inner.last_key.clone()).flatten();
        self.wake.notify_one();
        Viewer {
            frames,
            hub: self.clone(),
            number,
            last_known,
        }
    }

    pub fn leave(&self, number: u64) {
        self.lock().seats.retain(|seat| seat.number != number);
        self.wake.notify_one();
    }

    pub fn last_known(&self) -> Option<Arc<Frame>> {
        self.lock().last_key.clone()
    }

    pub fn want_key_frame(&self) {
        if self.lock().want_key_frame() {
            self.wake.notify_one();
        }
    }

    // For the task that holds the session.

    /// A new session: only its frames count from now on.
    pub fn sink(self: &Arc<Self>) -> Arc<dyn Sink> {
        let mut inner = self.lock();
        inner.session = inner.session.saturating_add(1);
        inner.ended = None;
        Arc::new(HubSink {
            hub: self.clone(),
            session: inner.session,
        })
    }

    pub fn is_needed(&self) -> bool {
        let inner = self.lock();
        // Viewers alone do not open a part: its session is for what a rule wants.
        let has_viewers = !inner.seats.is_empty() && (self.part.is_none() || inner.is_kept);
        !inner.needs.is_empty() || has_viewers
    }

    /// Without the seconds in which somebody may come back: a part that no rule wants any more, or
    /// whose session the video needs.
    pub fn leaves_at_once(&self) -> bool {
        self.part.is_some() && !self.is_kept()
    }

    /// For what is decided about sound and metadata.
    pub fn glance(&self) -> Glance {
        let is_needed = self.is_needed();
        let inner = self.lock();
        let is_full = |error: &ApiError| error.code == "driver.device.sessions_full";
        Glance {
            is_needed,
            phase: inner.phase,
            is_full: inner.phase == Phase::Waiting && inner.error.as_ref().is_some_and(is_full),
        }
    }

    pub fn is_kept(&self) -> bool {
        self.lock().is_kept
    }

    pub fn take_ended(&self) -> Option<DriverError> {
        self.lock().ended.take()
    }

    pub fn take_key_wanted(&self) -> bool {
        std::mem::take(&mut self.lock().key_wanted)
    }

    pub fn set_phase(&self, phase: Phase) {
        let mut inner = self.lock();
        inner.phase = phase;
        inner.step = None;
        if phase != Phase::Waiting {
            inner.again_at = None;
        }
        inner.is_open |= phase == Phase::Starting;
        if matches!(phase, Phase::Ready | Phase::Running) {
            inner.error = None;
        }
        drop(inner);
        self.motion.wake_camera();
    }

    pub fn set_start(&self, start: StartFacts) {
        self.lock().start = Some(start);
    }

    pub fn set_transport(&self, transport: Transport, changed: Option<ApiError>) {
        let mut inner = self.lock();
        inner.transport = Some(transport);
        inner.transport_changed = changed;
    }

    /// The stream was paused or ended: what comes next does not follow.
    pub fn interrupted(&self, reason: GapReason) {
        let mut inner = self.lock();
        // Frames that are still on their way are too late.
        inner.is_open = false;
        inner.buffer.clear();
        for seat in &mut inner.seats {
            seat.interrupted();
        }
        if let Some(recording) = &mut inner.recording {
            // What already rests misses frames for want of motion, not because of this.
            let reason = if recording.is_on {
                reason
            } else {
                GapReason::NoMotion
            };
            recording.pause(reason);
        }
        let at = inner.counts.last_frame;
        if let Some(detector) = &mut inner.detector {
            detector.lost();
            if let Some(at) = at {
                self.motion.read(Reading::default(), at);
            }
        }
    }

    pub fn failed(&self, error: ApiError, again_in: Option<Duration>) {
        let mut inner = self.lock();
        inner.phase = if again_in.is_some() {
            Phase::Waiting
        } else {
            Phase::Unusable
        };
        // Asked before this failure.
        inner.try_now = false;
        inner.error = Some(error);
        inner.again_at = again_in.map(|again_in| Instant::now() + again_in);
        inner.counts.ended = inner.counts.ended.saturating_add(1);
        drop(inner);
        self.motion.wake_camera();
    }

    pub fn try_now(&self) {
        self.lock().try_now = true;
        self.wake.notify_one();
    }

    pub fn take_try_now(&self) -> bool {
        std::mem::take(&mut self.lock().try_now)
    }

    /// The end: viewers are sent away and the file is closed.
    pub fn close(&self, reason: GapReason) {
        self.lock().is_closed = true;
        self.stop_recording(reason);
        self.interrupted(GapReason::StreamLost);
        self.lock().seats.clear();
    }

    pub fn state(&self) -> StreamState {
        let inner = self.lock();
        let mut needed_by = inner.needs.clone();
        if !inner.seats.is_empty() {
            needed_by.push(NeededBy::Viewers(inner.seats.len()));
        }
        StreamState {
            stream: self.id.clone(),
            phase: inner.phase,
            step: inner.step.map(Step::name),
            error: inner.error.clone(),
            again_in: inner
                .again_at
                .map(|at| at.saturating_duration_since(Instant::now())),
            needed_by,
            start: inner.start,
            transport: inner.transport,
            transport_changed: inner.transport_changed.clone(),
            counts: inner.counts,
            recording: inner.recording.as_ref().map(|recording| RecordingState {
                storage: recording.storage.clone(),
                is_on: recording.is_on,
                error: recording.recorder.error(),
            }),
            before_is_short: inner.buffer.is_short(),
        }
    }
}

impl Inner {
    /// Whether it is asked for now.
    fn want_key_frame(&mut self) -> bool {
        let now = Instant::now();
        let is_soon = self
            .key_asked
            .is_some_and(|at| now.saturating_duration_since(at) < KEY_FRAME_EVERY);
        if !is_soon {
            self.key_asked = Some(now);
            self.key_wanted = true;
        }
        !is_soon
    }
}
