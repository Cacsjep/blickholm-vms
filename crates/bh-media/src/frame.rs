//! One whole picture, packet of sound or document of metadata, as a driver hands it over.

use std::sync::Arc;

use crate::codec::Codec;
use crate::error::MediaError;
use crate::header::FrameKind;
use crate::stream::StreamConfig;
use crate::time::{MediaTime, UtcMicros};

/// More than any camera sends in one picture; what announces more is broken or hostile.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_UNITS: usize = 4096;

/// Whether decoding can begin at a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartPoint {
    /// Needs the frames before it. An H.264 I-frame that is no IDR is one of these.
    No,
    /// H.264 IDR, H.265 IDR and BLA, AV1 key frame, every MJPEG picture, every packet of sound,
    /// every document.
    Clean,
    /// H.265 CRA: pictures that follow it, but are shown just before it, need the GOP before.
    Open,
}

/// Frames come in the order of decoding. A receiver holds them as `Arc<Frame>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    config: Arc<StreamConfig>,
    start: StartPoint,
    media_time: MediaTime,
    arrival: UtcMicros,
    lost_before: u32,
    payload: Vec<u8>,
}

impl Frame {
    /// `config` is the set-up this frame is decoded with, the same `Arc` until it changes, so a
    /// receiver that missed frames still has the right one. `arrival` is the recording
    /// server's clock. `lost_before` counts the packets lost since the frame before.
    pub fn new(
        config: Arc<StreamConfig>,
        start: StartPoint,
        media_time: MediaTime,
        arrival: UtcMicros,
        lost_before: u32,
        payload: Vec<u8>,
    ) -> Result<Self, MediaError> {
        if payload.is_empty() {
            return Err(MediaError::Empty);
        }
        if payload.len() > MAX_FRAME_BYTES {
            return Err(MediaError::TooLarge {
                bytes: payload.len(),
            });
        }
        if config.codec().has_units() {
            units(&payload)?;
        }
        Ok(Self {
            config,
            start,
            media_time,
            arrival,
            lost_before,
            payload,
        })
    }

    pub fn config(&self) -> &Arc<StreamConfig> {
        &self.config
    }

    pub fn codec(&self) -> Codec {
        self.config.codec()
    }

    pub fn kind(&self) -> FrameKind {
        self.codec().kind()
    }

    pub fn start(&self) -> StartPoint {
        self.start
    }

    pub fn is_key_frame(&self) -> bool {
        self.start != StartPoint::No
    }

    pub fn media_time(&self) -> MediaTime {
        self.media_time
    }

    pub fn arrival(&self) -> UtcMicros {
        self.arrival
    }

    pub fn lost_before(&self) -> u32 {
        self.lost_before
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// The units of an H.264 or H.265 frame. Each has its length before it, 4 bytes big-endian, the
/// form MP4 and browsers take.
pub fn units(payload: &[u8]) -> Result<Vec<&[u8]>, MediaError> {
    let mut found = Vec::new();
    let mut rest = payload;
    while !rest.is_empty() {
        if found.len() == MAX_UNITS {
            return Err(MediaError::TooManyUnits);
        }
        let (length, behind) = rest.split_first_chunk().ok_or(MediaError::BrokenUnits)?;
        let length =
            usize::try_from(u32::from_be_bytes(*length)).map_err(|_| MediaError::BrokenUnits)?;
        let (unit, behind) = behind
            .split_at_checked(length)
            .filter(|(unit, _)| !unit.is_empty())
            .ok_or(MediaError::BrokenUnits)?;
        found.push(unit);
        rest = behind;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::*;
    use crate::stream::{Format, PictureSize};

    fn frame(codec: Codec, payload: Vec<u8>) -> Result<Frame, MediaError> {
        let format = Format::Picture(PictureSize::new(640, 360)?);
        Frame::new(
            Arc::new(StreamConfig::new(codec, format, vec![])?),
            StartPoint::Clean,
            MediaTime {
                ticks: 0,
                rate: NonZeroU32::MIN,
            },
            UtcMicros::new(0)?,
            0,
            payload,
        )
    }

    #[test]
    fn units_are_found_by_their_lengths() {
        let payload = [0, 0, 0, 2, 7, 8, 0, 0, 0, 1, 9];
        assert_eq!(units(&payload).unwrap(), [&[7, 8][..], &[9][..]]);
        assert!(frame(Codec::H264, payload.to_vec()).unwrap().is_key_frame());
    }

    #[test]
    fn broken_units_are_refused() {
        for payload in [
            &[0, 0, 0][..],
            &[0, 0, 0, 0],
            &[0, 0, 0, 2, 7],
            &[255, 255, 255, 255, 7],
            // A start code instead of a length.
            &[0, 0, 0, 1, 0x67, 1, 2, 3],
        ] {
            assert_eq!(
                frame(Codec::H265, payload.to_vec()),
                Err(MediaError::BrokenUnits)
            );
        }
        let many = [0, 0, 0, 1, 9].repeat(MAX_UNITS + 1);
        assert_eq!(units(&many), Err(MediaError::TooManyUnits));
    }

    #[test]
    fn a_frame_has_bytes_within_the_limit() {
        assert!(frame(Codec::Mjpeg, vec![1]).is_ok());
        assert_eq!(frame(Codec::Mjpeg, vec![]), Err(MediaError::Empty));
        let bytes = MAX_FRAME_BYTES + 1;
        assert_eq!(
            frame(Codec::Mjpeg, vec![0; bytes]),
            Err(MediaError::TooLarge { bytes })
        );
    }
}
