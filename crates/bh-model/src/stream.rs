//! The streams of a sensor: what is wanted of each, what the device sends, and which one serves
//! which use. Sound and metadata are streams like video.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

use crate::choice::Choice;
use crate::error::ModelError;
use crate::id::{SensorId, StreamId};
use crate::name::DisplayName;
use crate::number::Pixels;
use crate::text::DriverKey;

/// The longer side a small stream needs to be large enough: what the detection of objects works
/// with, and sharp enough for a tile.
pub const SMALL_ENOUGH: u16 = 640;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stream {
    pub id: StreamId,
    pub sensor: SensorId,
    /// The driver's key for it.
    pub key: DriverKey,
    pub name: DisplayName,
    #[serde(default)]
    pub kind: StreamKind,
    pub profile: Profile,
    #[serde(default)]
    pub wish: StreamWish,
    /// Runs also while nobody needs it, for a camera that starts slowly.
    pub always_runs: bool,
    #[serde(default)]
    pub offer: StreamOffer,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    #[default]
    Video,
    Sound,
    Metadata,
}

/// Whose stream profile in the device it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// Made by us, so we may change it.
    Ours,
    /// It was there before. It is never changed.
    Camera,
}

/// Which of the two profiles we make for a sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamRole {
    Large,
    Small,
}

/// What a person wants of a video stream; the other kinds have no wishes. `None`: the driver
/// chooses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamWish {
    pub codec: Option<Codec>,
    pub size: Option<PictureSize>,
    /// Pictures a second.
    pub rate: Option<f32>,
    pub kilobits: Option<u32>,
    /// Pictures from one key frame to the next.
    pub gop: Option<u32>,
}

/// What the device says it sends. `None`: it does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamOffer {
    pub codec: Option<Codec>,
    pub size: Option<PictureSize>,
    pub rate: Option<f32>,
    pub gop: Option<u32>,
    /// Of sound, in hertz. It and the channels are left out where they are unknown, so what is
    /// stored of a video stream stays as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<u8>,
    /// Of our own profiles only, as the driver says it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<StreamRole>,
}

/// By the names `bh-media` gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    H265,
    Av1,
    Mjpeg,
    Aac,
    Opus,
    G711A,
    G711U,
    #[serde(rename = "onvif_metadata")]
    OnvifMetadata,
}

impl Codec {
    pub fn kind(self) -> StreamKind {
        match self {
            Self::H264 | Self::H265 | Self::Av1 | Self::Mjpeg => StreamKind::Video,
            Self::Aac | Self::Opus | Self::G711A | Self::G711U => StreamKind::Sound,
            Self::OnvifMetadata => StreamKind::Metadata,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureSize {
    pub width: Pixels,
    pub height: Pixels,
}

impl PictureSize {
    fn area(self) -> u32 {
        u32::from(self.width.get()) * u32::from(self.height.get())
    }

    fn is_large_enough(self) -> bool {
        self.width.max(self.height).get() >= SMALL_ENOUGH
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamUse {
    Recording,
    Live,
    LiveSmall,
    Analysis,
}

/// The video stream of a sensor that serves a use. `streams` are those of this sensor only, of
/// every kind. `None` when the chosen one is not among the video streams, or when none can be
/// chosen automatically.
pub fn serving<'a>(
    wanted: StreamUse,
    choice: &Choice<StreamId>,
    streams: &'a [Stream],
) -> Option<&'a Stream> {
    if let Choice::This(id) = choice {
        return of_kind(streams, StreamKind::Video).find(|stream| stream.id == *id);
    }
    match wanted {
        StreamUse::Recording | StreamUse::Live => large(streams),
        StreamUse::LiveSmall | StreamUse::Analysis => small(streams),
    }
}

impl Stream {
    /// Whether its wishes are ones a stream of its kind can have. How it is transported and
    /// whether it always runs is free for every kind.
    pub fn check_wish(&self) -> Result<(), ModelError> {
        let is_video = self.kind == StreamKind::Video;
        let wants_video = |codec: Codec| codec.kind() == StreamKind::Video;
        if self.wish == StreamWish::default()
            || (is_video && self.wish.codec.is_none_or(wants_video))
        {
            Ok(())
        } else {
            Err(ModelError::WishNotVideo)
        }
    }

    /// The driver says it. The size says nothing: a person may make our large one small.
    fn role(&self) -> Option<StreamRole> {
        if self.profile == Profile::Camera {
            return None;
        }
        // Only for a stream reported before drivers said the role: it was stored without one, and
        // a camera that is not reached would otherwise lose its choice of streams until it is
        // reported again. The name then still is the one its profile was made with.
        let by_name = || match self.name.as_str() {
            name if name.ends_with(" large") => Some(StreamRole::Large),
            name if name.ends_with(" small") => Some(StreamRole::Small),
            _ => None,
        };
        self.offer.role.or_else(by_name)
    }
}

/// Our large one, also when the camera has a larger one. Our small one only when there is
/// nothing else.
fn large(streams: &[Stream]) -> Option<&Stream> {
    let is_small = |stream: &&Stream| stream.role() == Some(StreamRole::Small);
    largest(ours(streams, StreamRole::Large))
        .or_else(|| largest(usable(streams).filter(|stream| !is_small(stream))))
        .or_else(|| largest(usable(streams)))
}

/// Our small one, else the smallest that is large enough. When none is known to be, the largest
/// is the best there is.
fn small(streams: &[Stream]) -> Option<&Stream> {
    let smallest_enough = || {
        usable(streams)
            .filter_map(|stream| Some((stream, stream.offer.size?)))
            .filter(|(_, size)| size.is_large_enough())
            .min_by_key(|(stream, size)| (size.area(), preference(stream)))
            .map(|(stream, _)| stream)
    };
    largest(ours(streams, StreamRole::Small))
        .or_else(smallest_enough)
        .or_else(|| largest(usable(streams)))
}

/// Among equally large ones the preferred one. A stream of unknown size counts as smaller than
/// any other.
fn largest<'a>(streams: impl Iterator<Item = &'a Stream>) -> Option<&'a Stream> {
    streams.min_by_key(|stream| {
        let area = stream.offer.size.map_or(0, PictureSize::area);
        (Reverse(area), preference(stream))
    })
}

fn ours(streams: &[Stream], role: StreamRole) -> impl Iterator<Item = &Stream> {
    usable(streams).filter(move |stream| stream.role() == Some(role))
}

fn of_kind(streams: &[Stream], kind: StreamKind) -> impl Iterator<Item = &Stream> {
    streams.iter().filter(move |stream| stream.kind == kind)
}

/// The one of its kind that is recorded beside the video: the first by the driver's key, which
/// stays the same whatever order the streams come in.
pub(crate) fn first_of(streams: &[Stream], kind: StreamKind) -> Option<&Stream> {
    of_kind(streams, kind).min_by(|a, b| a.key.as_str().cmp(b.key.as_str()))
}

/// What may be chosen automatically: video, but not JPEG, which we do not handle. A codec the
/// device does not name gets its chance.
fn usable(streams: &[Stream]) -> impl Iterator<Item = &Stream> {
    let is_handled = |stream: &&Stream| stream.offer.codec != Some(Codec::Mjpeg);
    of_kind(streams, StreamKind::Video).filter(is_handled)
}

/// The lower one is taken among streams of the same size, and the first of several equal ones:
/// every browser plays H.264.
fn preference(stream: &Stream) -> u8 {
    match stream.offer.codec {
        Some(Codec::H264) => 0,
        Some(Codec::H265) => 1,
        _ => 2,
    }
}

#[cfg(test)]
pub(crate) mod tests;
