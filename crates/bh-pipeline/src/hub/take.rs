//! What the driver gives: each frame goes to the recording, the viewers and the memory.

use std::sync::Arc;

use bh_archive::{GapReason, PartKind};
use bh_driver::{DriverError, Report, Sink, Step, StepState, Take};
use bh_media::{Frame, FrameKind};

use super::document::is_empty;
use super::{Hub, Inner};
use crate::buffer::Held;

/// The largest packet of sound: a second of 16 bits at 32,000 a second, far more than one has.
const MOST_SOUND: usize = 64 * 1024;
/// The largest document.
const MOST_METADATA: usize = 1024 * 1024;
/// A packet this far behind the one before is of a new beginning and not a late one.
const LATE: u64 = 1_000_000;

impl Hub {
    pub(super) fn take(&self, session: u64, frame: &Arc<Frame>) -> Take {
        let mut inner = self.lock();
        if inner.session != session || !inner.is_open || inner.is_closed {
            return Take::Refused;
        }
        // Another session has other times, and its first frame finds the memory empty.
        let last = inner.buffer.first().and(inner.last_key.as_deref());
        if let Some(part) = self.part
            && !fits(part, frame, last)
        {
            inner.counts.dropped = inner.counts.dropped.saturating_add(1);
            return Take::Taken;
        }
        if self.part == Some(PartKind::Metadata) && is_empty(frame.payload()) {
            // It shows that the stream lives, and nothing else.
            inner.count(frame);
            inner.counts.empty = inner.counts.empty.saturating_add(1);
            return Take::Taken;
        }
        // The detector comes first, so that the frame that makes motion is marked with it. What a
        // worker sees marks the frames that come while it looks.
        if let Some(detector) = &mut inner.detector
            && let Some(reading) = detector.frame(frame)
        {
            self.motion.read(reading, frame.arrival());
        }
        // The marks of motion are those of the video.
        let motion = self.part.is_none().then(|| self.motion.now());
        inner.count(frame);
        let held = Held {
            number: inner.number,
            frame: frame.clone(),
            motion: motion.is_some_and(|motion| motion.is_on),
            level: motion.map_or(0, |motion| motion.value),
        };
        inner.number = inner.number.saturating_add(1);
        let Inner {
            buffer,
            recording,
            seats,
            last_key,
            ..
        } = &mut *inner;
        if let Some(recording) = recording
            && recording.is_on
        {
            recording.give(&held);
        }
        for seat in seats {
            seat.give(frame, false);
        }
        if frame.is_key_frame() {
            *last_key = Some(frame.clone());
        }
        buffer.push(held);
        if let Some(recording) = recording
            && !recording.is_on
            && buffer.first().is_none_or(|first| first > recording.next)
        {
            recording.pause(GapReason::NoMotion);
        }
        Take::Taken
    }
}

impl Inner {
    fn count(&mut self, frame: &Frame) {
        let counts = &mut self.counts;
        counts.frames = counts.frames.saturating_add(1);
        let bytes = u64::try_from(frame.payload().len()).unwrap_or(u64::MAX);
        counts.bytes = counts.bytes.saturating_add(bytes);
        counts.lost = counts.lost.saturating_add(u64::from(frame.lost_before()));
        counts.last_frame = Some(frame.arrival());
        if frame.is_key_frame()
            && let Some(last) = &self.last_key
        {
            let distance = frame
                .media_time()
                .micros()
                .checked_sub(last.media_time().micros());
            counts.key_distance_micros = distance.or(counts.key_distance_micros);
        }
    }
}

/// Whether a frame of sound or metadata is of use. What is not is left out: it must not end the
/// session or the file.
fn fits(part: PartKind, frame: &Frame, last: Option<&Frame>) -> bool {
    let (kind, most) = match part {
        PartKind::Sound => (FrameKind::Sound, MOST_SOUND),
        PartKind::Metadata => (FrameKind::Metadata, MOST_METADATA),
    };
    // The time of a document means nothing, only that of sound does.
    let is_late = part == PartKind::Sound
        && last.is_some_and(|last| {
            let behind = last
                .media_time()
                .micros()
                .checked_sub(frame.media_time().micros());
            behind.is_some_and(|behind| behind < LATE)
        });
    let is_whole = frame.config().codec().kind() == kind
        && frame.is_key_frame()
        && (1..=most).contains(&frame.payload().len());
    is_whole && !is_late
}

/// Where a session gives its frames.
pub(super) struct HubSink {
    pub hub: Arc<Hub>,
    pub session: u64,
}

impl Sink for HubSink {
    fn frame(&self, frame: Arc<Frame>) -> Take {
        self.hub.take(self.session, &frame)
    }

    fn ended(&self, reason: DriverError) {
        let mut inner = self.hub.lock();
        if inner.session == self.session {
            inner.ended = Some(reason);
            self.hub.wake.notify_one();
        }
    }
}

impl Report for Hub {
    fn step(&self, step: Step, state: StepState) {
        if let StepState::Running = state {
            self.lock().step = Some(step);
        }
    }
}
