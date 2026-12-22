//! The streams of a sensor: what is wanted of each, what the device sends, and which one serves
//! which use.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

use crate::choice::Choice;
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
    pub profile: Profile,
    #[serde(default)]
    pub wish: StreamWish,
    /// Runs also while nobody needs it, for a camera that starts slowly.
    pub always_runs: bool,
    #[serde(default)]
    pub offer: StreamOffer,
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

/// What a person wants. `None`: the driver chooses.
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
}

/// The codecs of pictures, by the names `bh-media` gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    H265,
    Av1,
    Mjpeg,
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

/// The stream of a sensor that serves a use. `streams` are those of this sensor only. `None`
/// when the chosen one is not among them, or when none can be chosen automatically.
pub fn serving<'a>(
    wanted: StreamUse,
    choice: &Choice<StreamId>,
    streams: &'a [Stream],
) -> Option<&'a Stream> {
    if let Choice::This(id) = choice {
        return streams.iter().find(|stream| stream.id == *id);
    }
    match wanted {
        StreamUse::Recording | StreamUse::Live => largest(streams),
        StreamUse::LiveSmall | StreamUse::Analysis => smallest_enough(streams),
    }
}

/// Among equally large ones the preferred one. A stream of unknown size counts as smaller than
/// any other.
fn largest(streams: &[Stream]) -> Option<&Stream> {
    usable(streams).min_by_key(|stream| {
        let area = stream.offer.size.map_or(0, PictureSize::area);
        (Reverse(area), preference(stream))
    })
}

/// When none is known to be large enough, the largest is the best there is.
fn smallest_enough(streams: &[Stream]) -> Option<&Stream> {
    usable(streams)
        .filter_map(|stream| Some((stream, stream.offer.size?)))
        .filter(|(_, size)| size.is_large_enough())
        .min_by_key(|(stream, size)| (size.area(), preference(stream)))
        .map(|(stream, _)| stream)
        .or_else(|| largest(streams))
}

/// What may be chosen automatically: not JPEG, which we do not handle. A codec the device does
/// not name gets its chance.
fn usable(streams: &[Stream]) -> impl Iterator<Item = &Stream> {
    streams
        .iter()
        .filter(|stream| stream.offer.codec != Some(Codec::Mjpeg))
}

/// The lower one is taken among streams of the same size, and the first of several equal ones:
/// ours before the camera's, because we may change it, then H.264, which every browser plays.
fn preference(stream: &Stream) -> (u8, u8) {
    let profile = match stream.profile {
        Profile::Ours => 0,
        Profile::Camera => 1,
    };
    let codec = match stream.offer.codec {
        Some(Codec::H264) => 0,
        Some(Codec::H265) => 1,
        Some(Codec::Av1 | Codec::Mjpeg) | None => 2,
    };
    (profile, codec)
}

#[cfg(test)]
pub(crate) mod tests;
