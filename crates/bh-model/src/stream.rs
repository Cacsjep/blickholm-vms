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
/// when there is no stream, or when the chosen one is not among them.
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

/// The first of several equal ones. A stream of unknown size counts as smaller than any other.
fn largest(streams: &[Stream]) -> Option<&Stream> {
    streams
        .iter()
        .min_by_key(|stream| Reverse(stream.offer.size.map_or(0, PictureSize::area)))
}

/// When none is known to be large enough, the largest is the best there is.
fn smallest_enough(streams: &[Stream]) -> Option<&Stream> {
    streams
        .iter()
        .filter_map(|stream| Some((stream, stream.offer.size?)))
        .filter(|(_, size)| size.is_large_enough())
        .min_by_key(|(_, size)| size.area())
        .map(|(stream, _)| stream)
        .or_else(|| largest(streams))
}

#[cfg(test)]
pub(crate) mod tests;
