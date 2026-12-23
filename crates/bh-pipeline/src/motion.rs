//! Motion of one camera: who finds it, its state now, and the events it makes.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bh_media::UtcMicros;
use bh_model::id::SensorId;
use tokio::sync::{Notify, broadcast, watch};

/// How little is enough for motion, from 1 to 100: with 100 the smallest stir counts, with 1 only
/// the greatest. Where pictures are looked at, it is how little a spot must change to count. Where
/// only the sizes of the frames are, there is motion from the value `100 - sensitivity` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sensitivity(u8);

impl Sensitivity {
    /// What a camera begins with.
    pub const USUAL: Self = Self(50);

    /// `None` when it is not from 1 to 100.
    pub fn new(number: u8) -> Option<Self> {
        (1..=100).contains(&number).then_some(Self(number))
    }

    pub fn get(self) -> u8 {
        self.0
    }

    /// The value from which on there is motion where only the sizes of the frames are known.
    pub fn threshold(self) -> u8 {
        100 - self.0.min(100)
    }
}

/// The value from which on there is motion, from 1 to 100, where pictures are looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Threshold(u8);

impl Threshold {
    /// What a camera begins with.
    pub const USUAL: Self = Self(50);

    /// `None` when it is not from 1 to 100.
    pub fn new(number: u8) -> Option<Self> {
        (1..=100).contains(&number).then_some(Self(number))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

/// Who finds the motion of a camera now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedBy {
    /// The worker, which decodes the stream and compares its pictures.
    Pictures,
    /// Nothing is decoded: it is guessed from the sizes of the frames, and the threshold has no
    /// effect.
    FrameSizes,
}

/// What a source of motion says at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Reading {
    pub is_on: bool,
    /// How much moves, from 0 to 100.
    pub value: u8,
}

/// The motion of a camera now. The value changes with every frame, for a page that draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Motion {
    pub is_on: bool,
    pub value: u8,
    /// Since when it is on or off; `None` before the first frame.
    pub since: Option<UtcMicros>,
}

/// Motion began or ended at a camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MotionEvent {
    pub sensor: SensorId,
    pub is_on: bool,
    /// By the clock of the recording server.
    pub at: UtcMicros,
    pub value: u8,
}

/// Shared by the streams of a camera, which mark their frames with it.
pub(crate) struct CameraMotion {
    sensor: SensorId,
    now: Mutex<Motion>,
    shown: watch::Sender<Motion>,
    events: broadcast::Sender<MotionEvent>,
    /// Wakes the camera's task, which decides what is recorded.
    changed: Arc<Notify>,
}

impl CameraMotion {
    pub fn new(
        sensor: SensorId,
        events: broadcast::Sender<MotionEvent>,
        changed: Arc<Notify>,
    ) -> Self {
        let now = Motion {
            is_on: false,
            value: 0,
            since: None,
        };
        Self {
            sensor,
            now: Mutex::new(now),
            shown: watch::Sender::new(now),
            events,
            changed,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Motion> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn now(&self) -> Motion {
        *self.lock()
    }

    /// Something changed that may change what is recorded.
    pub fn wake_camera(&self) {
        self.changed.notify_one();
    }

    pub fn watch(&self) -> watch::Receiver<Motion> {
        self.shown.subscribe()
    }

    pub fn read(&self, reading: Reading, at: UtcMicros) {
        let mut now = self.lock();
        let is_change = now.is_on != reading.is_on;
        *now = Motion {
            is_on: reading.is_on,
            value: reading.value,
            since: if is_change {
                Some(at)
            } else {
                now.since.or(Some(at))
            },
        };
        self.shown.send_replace(*now);
        if is_change {
            // Without a listener nobody misses it.
            let _ = self.events.send(MotionEvent {
                sensor: self.sensor.clone(),
                is_on: reading.is_on,
                at,
                value: reading.value,
            });
            self.wake_camera();
        }
    }
}
