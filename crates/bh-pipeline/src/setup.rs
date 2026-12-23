//! What the recording server says of a camera.

use std::sync::Arc;

use bh_driver::{At, Device, Transport};
use bh_model::id::{SensorId, ServerId, StorageId, StreamId};
use bh_model::rule::{RecordedStream, Rule};
use bh_model::stream::{Codec, StreamKind};

use crate::motion::{Sensitivity, Threshold};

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

/// Sound or metadata that is recorded beside the video, in a session of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartSetup {
    pub id: StreamId,
    /// The driver's key for it.
    pub key: String,
    /// One that says video is passed over.
    pub kind: StreamKind,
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
    /// Those a rule for this camera wants, as `bh_model::rule::beside` finds them. They come and go
    /// while the video runs on.
    pub parts: Vec<PartSetup>,
    /// Of this server, also those for other cameras.
    pub rules: Arc<[Rule]>,
    pub storage: StorageId,
    pub sensitivity: Sensitivity,
    pub threshold: Threshold,
}

impl CameraSetup {
    pub(crate) fn has_use(&self, stream: &StreamId) -> bool {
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

    /// Whether the sessions of the video can stay as they are with the other set-up.
    pub(crate) fn has_same_streams(&self, other: &Self) -> bool {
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

impl Uses {
    pub(crate) fn named(&self, stream: RecordedStream) -> &StreamId {
        match stream {
            RecordedStream::Large => &self.large,
            RecordedStream::Small => &self.small,
        }
    }
}
