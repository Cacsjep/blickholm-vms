//! What the page shows of a camera and its streams.

use std::time::Duration;

use bh_driver::{StartFacts, Transport};
use bh_media::UtcMicros;
use bh_model::error::ApiError;
use bh_model::id::{RuleId, SensorId, StreamId};
use bh_model::stream::StreamKind;
use bh_motion::Cells;

use crate::motion::{DetectedBy, Motion, Sensitivity};

/// How far a stream is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nobody needs it, and no session is kept: no use points to it, or the device allows none.
    Idle,
    /// Signing in and setting up.
    Preparing,
    /// Set up and kept alive, nothing is sent.
    Ready,
    /// Asked for, no frame yet.
    Starting,
    Running,
    /// It failed and is tried again.
    Waiting,
    /// It failed in a way that waiting does not heal, such as an unsupported codec. It is tried
    /// again only after a change of its set-up or when a person asks.
    Unusable,
}

/// Who a stream runs for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NeededBy {
    /// It is recorded because of this rule.
    Recording(RuleId),
    /// This rule wants the seconds before.
    SecondsBefore(RuleId),
    /// Motion is looked for in it.
    Motion,
    Viewers(usize),
    /// A person set it to run always.
    Always,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingState {
    /// The name of the storage.
    pub storage: String,
    /// It is written now; else it is kept ready to go on.
    pub is_on: bool,
    /// Why frames are not on the disk.
    pub error: Option<ApiError>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub frames: u64,
    pub bytes: u64,
    /// Packets that were lost on the way.
    pub lost: u64,
    /// Sound or metadata that was no use: broken, too large or too late.
    pub dropped: u64,
    /// Documents without content, which a camera sends to keep the connection. They are not kept.
    pub empty: u64,
    /// How often the stream ended by a fault.
    pub ended: u32,
    pub last_frame: Option<UtcMicros>,
    /// Between the last two start points.
    pub key_distance_micros: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamState {
    pub stream: StreamId,
    pub phase: Phase,
    /// The step of the driver, by its name.
    pub step: Option<&'static str>,
    /// Why it does not run, while it does not.
    pub error: Option<ApiError>,
    /// Until the next try, while it is waiting.
    pub again_in: Option<Duration>,
    pub needed_by: Vec<NeededBy>,
    pub start: Option<StartFacts>,
    /// How the frames travel, since the last start.
    pub transport: Option<Transport>,
    /// Why that is not the way that was wanted, such as UDP that does not arrive.
    pub transport_changed: Option<ApiError>,
    pub counts: Counts,
    pub recording: Option<RecordingState>,
    /// The memory did not hold all the seconds before that a rule wants.
    pub before_is_short: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraState {
    pub sensor: SensorId,
    pub motion: Motion,
    pub sensitivity: Sensitivity,
    /// The value from which on it is motion, for whoever decides now: the threshold of the camera
    /// for pictures, else what follows from the sensitivity.
    pub threshold: u8,
    pub detected_by: DetectedBy,
    /// Why no pictures are looked at, as a notice: motion is still found by the sizes of the
    /// frames, without the threshold. `None` also while nobody waits for motion and in the moment
    /// before the first picture.
    pub detected_why: Option<ApiError>,
    /// What changed in the newest picture that was compared, while pictures are looked at.
    pub cells: Option<Cells>,
    /// A rule names a storage that this server does not have; the camera's own is used.
    pub missing_storage: Option<String>,
    /// Of the video.
    pub streams: Vec<StreamState>,
    /// Sound and metadata, as far as a rule wants them.
    pub parts: Vec<PartState>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartState {
    pub kind: StreamKind,
    pub stream: StreamState,
    /// It has no session, so that the video of the camera can have it. It comes back by itself.
    pub given_up: Option<ApiError>,
}
