//! What this crate needs of the recording server: its cameras with their live video and their
//! open storages, and whom it belongs to.

use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bh_archive::Storage;
use bh_media::Frame;
use bh_model::device::Sensor;
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::{SensorId, StorageId, StreamId};
use bh_model::stream::Stream;
use bh_model::text::StoragePath;
use serde::Serialize;

pub trait Belonging: Send + Sync {
    /// Whether a caller with this certificate is the management server of this one.
    fn is_ours(&self, shown: &Fingerprint) -> bool;
}

/// None of its methods waits for a device or a disk.
pub trait Cameras: Send + Sync {
    /// `None`: this server does not have it.
    fn camera(&self, sensor: &SensorId) -> Option<Camera>;

    /// What its streams do now; `None` while it is not signed in to.
    fn running(&self, sensor: &SensorId) -> Option<Running>;

    /// Live video, for as long as the viewer is kept. `None` while there is none to join.
    fn view(&self, sensor: &SensorId, stream: &StreamId) -> Option<Box<dyn Viewer>>;

    /// What moves, for as long as the viewer is kept: motion is looked for meanwhile, also when no
    /// rule asks for it. `None` while the camera is not signed in to.
    fn watch_motion(&self, sensor: &SensorId) -> Option<Box<dyn MotionViewer>>;

    /// The open storages, the default one first.
    fn storages(&self) -> Vec<OpenStorage>;
}

pub type Upcoming<'a, T = Viewed> = Pin<Box<dyn Future<Output = Option<T>> + Send + 'a>>;

/// Dropping it ends the need for the stream.
pub trait Viewer: Send {
    /// The next frame, first a key frame. `None`: the stream was removed.
    fn next(&mut self) -> Upcoming<'_>;

    /// The last key frame from before this viewer came, when the stream did not run then.
    fn last_known(&self) -> Option<Arc<Frame>>;
}

/// Dropping it ends the need for motion.
pub trait MotionViewer: Send {
    /// What is new; what came while nobody asked is left out. `None`: the camera was removed.
    fn next(&mut self) -> Upcoming<'_, Moved>;
}

/// What moves at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub on: bool,
    /// 0 to 100.
    pub value: u8,
    /// The cells that changed, one bit each, as `bh-motion` has them. `None` while no pictures are
    /// looked at.
    pub cells: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct Viewed {
    pub frame: Arc<Frame>,
    /// Frames before it were left out.
    pub skipped_before: bool,
    /// It is from before the viewer joined and only needed to decode what follows.
    pub is_past: bool,
}

pub struct OpenStorage {
    pub id: StorageId,
    pub path: StoragePath,
    pub archive: Arc<Storage>,
}

#[derive(Debug, Clone)]
pub struct Camera {
    pub sensor: Sensor,
    pub streams: Vec<Stream>,
    pub line: Line,
}

/// How far its device is until the streams have a state of their own. Steps are the names of
/// the driver.
#[derive(Debug, Clone)]
pub enum Line {
    Off,
    Connecting {
        step: &'static str,
    },
    Failed {
        step: Option<&'static str>,
        why: ApiError,
        /// Microseconds since 1970; `None`: only after a change.
        again_at: Option<i64>,
    },
    Connected,
}

#[derive(Debug, Clone)]
pub struct Running {
    pub motion: Motion,
    /// Of the video.
    pub streams: Vec<RunningStream>,
    /// Sound and metadata, as far as they are recorded.
    pub parts: Vec<RunningStream>,
}

#[derive(Debug, Clone)]
pub struct RunningStream {
    pub stream: StreamId,
    pub phase: Phase,
    pub step: Option<&'static str>,
    /// Why it does not run, while it does not.
    pub error: Option<ApiError>,
    /// Until the next try.
    pub again_in: Option<Duration>,
    pub needed_by: Vec<Needed>,
    pub recording: Option<Recording>,
    /// How the frames travel, and why not as it was wanted.
    pub transport: Option<String>,
    pub transport_error: Option<ApiError>,
    pub frames: u64,
    pub bytes: u64,
    /// Packets that were lost on the way.
    pub lost: u64,
    /// Sound or metadata that was no use: broken, too large or too late.
    pub dropped: u64,
    /// Metadata that says nothing. It is not stored.
    pub empty: u64,
    /// How often the stream ended by a fault.
    pub ended: u32,
    /// Why this sound or metadata has no session now, so that the video can have it. It comes
    /// back by itself.
    pub given_up: Option<ApiError>,
}

#[derive(Debug, Clone)]
pub struct Recording {
    /// The name of the storage.
    pub storage: String,
    /// It is written now.
    pub is_on: bool,
    /// Why frames are not on the disk.
    pub error: Option<ApiError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Preparing,
    Ready,
    Starting,
    Running,
    Waiting,
    /// Waiting does not heal it, such as an unsupported codec.
    Unusable,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Motion {
    pub on: bool,
    /// The activity now, 0 to 100.
    pub value: u8,
    /// From this value on it is motion.
    pub threshold: u8,
    /// `None` while the camera is not signed in to.
    pub detected_by: Option<DetectedBy>,
    /// Why no pictures are looked at though somebody waits for motion.
    pub detected_why: Option<ApiError>,
}

/// Who finds the motion now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectedBy {
    Pictures,
    /// It is guessed from them, because no pictures are looked at.
    FrameSizes,
}

/// Who a stream runs for; a rule by its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Needed {
    Recording { rule: String },
    SecondsBefore { rule: String },
    Motion,
    Viewers { count: usize },
    Always,
}

/// The clock of this server, in microseconds since 1970. One before that counts as 1970.
pub fn now() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_micros()).unwrap_or(i64::MAX)
}
