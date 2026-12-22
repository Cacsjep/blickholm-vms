//! What only some devices have. Each is a small trait, handed out by the device that has it.
//! A part is always named by its key in the description.

use std::sync::Arc;
use std::time::Duration;

use bh_media::{Frame, UtcMicros};

use super::call::{Answer, Call};
use super::session::Take;

pub trait Events: Send + Sync {
    /// Runs until it is dropped, or ends with the reason. The time limit of the call holds for
    /// each question to the device, not for the whole. Empty `kinds`: all of them.
    fn watch<'a>(
        &'a self,
        call: Call<'a>,
        kinds: &'a [EventKind],
        sink: &'a dyn EventSink,
    ) -> Answer<'a, ()>;
}

/// Returns at once. The receiver notes the time: the device's clock is not used.
pub trait EventSink: Send + Sync {
    fn event(&self, event: DeviceEvent);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceEvent {
    pub part: String,
    pub kind: EventKind,
    pub state: EventState,
    /// Not something that happened now, but how things stand at the beginning.
    pub present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EventKind {
    Motion,
    Input,
    Tampering,
    /// One without a name of ours, in the device's words.
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventState {
    Start,
    End,
}

/// `sensor` is the one that moves. The answers hold the position, if the device says it.
pub trait Ptz: Send + Sync {
    /// Moves until `stop`, at a speed from -1 to 1 on each axis.
    fn drive<'a>(
        &'a self,
        call: Call<'a>,
        sensor: &'a str,
        speed: PtzPosition,
    ) -> Answer<'a, Option<PtzPosition>>;

    fn stop<'a>(&'a self, call: Call<'a>, sensor: &'a str) -> Answer<'a, Option<PtzPosition>>;

    fn go_to<'a>(
        &'a self,
        call: Call<'a>,
        sensor: &'a str,
        position: PtzPosition,
    ) -> Answer<'a, Option<PtzPosition>>;

    fn presets<'a>(&'a self, call: Call<'a>, sensor: &'a str) -> Answer<'a, Vec<Preset>>;

    fn go_to_preset<'a>(
        &'a self,
        call: Call<'a>,
        sensor: &'a str,
        preset: &'a str,
    ) -> Answer<'a, Option<PtzPosition>>;

    fn home<'a>(&'a self, call: Call<'a>, sensor: &'a str) -> Answer<'a, Option<PtzPosition>>;
}

/// Pan and tilt from -1 to 1, zoom from 0 to 1. As a speed all three go from -1 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PtzPosition {
    pub pan: f32,
    pub tilt: f32,
    pub zoom: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub key: String,
    pub name: String,
}

pub trait Outputs: Send + Sync {
    fn set<'a>(&'a self, call: Call<'a>, output: &'a str, to: OutputChange) -> Answer<'a, ()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputChange {
    On,
    Off,
    /// On, and off again after this time.
    Pulse(Duration),
}

pub trait Talk: Send + Sync {
    /// Plays one packet of sound.
    fn play<'a>(&'a self, call: Call<'a>, speaker: &'a str, sound: Arc<Frame>) -> Answer<'a, ()>;
}

/// The clock of a device is read when a function needs it and is not stored.
pub trait Clock: Send + Sync {
    fn read<'a>(&'a self, call: Call<'a>) -> Answer<'a, ClockReading>;

    /// Only after a person agreed.
    fn set<'a>(&'a self, call: Call<'a>, to: UtcMicros) -> Answer<'a, ()>;
}

/// The two clocks at the same moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockReading {
    pub device: UtcMicros,
    pub server: UtcMicros,
}

impl ClockReading {
    /// How far the device is off, in either direction.
    pub fn difference(self) -> Duration {
        Duration::from_micros(self.device.get().abs_diff(self.server.get()))
    }
}

/// What the memory card of a device holds. All times are the device's.
pub trait Recordings: Send + Sync {
    fn spans<'a>(&'a self, call: Call<'a>, stream: &'a str, asked: Span) -> Answer<'a, Vec<Span>>;

    /// Ends when the span is through. The time limit of the call holds for each wait on the
    /// device, not for the whole.
    fn fetch<'a>(
        &'a self,
        call: Call<'a>,
        stream: &'a str,
        span: Span,
        sink: &'a dyn RecordingSink,
    ) -> Answer<'a, ()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub from: UtcMicros,
    pub to: UtcMicros,
}

pub trait RecordingSink: Send + Sync {
    /// Returns at once. After a refusal the fetch ends without an error; the receiver asks
    /// again from the last frame it took.
    fn frame(&self, recorded: UtcMicros, frame: Arc<Frame>) -> Take;
}
