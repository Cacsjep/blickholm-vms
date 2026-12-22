//! What a decoder has to know before the first frame of a stream.

use std::fmt;

use crate::codec::Codec;
use crate::error::MediaError;
use crate::header::FrameKind;

pub const MAX_PARAMETER_SETS: usize = 64;
/// All parameter sets of a stream together.
pub const MAX_PARAMETER_SET_BYTES: usize = 64 * 1024;

const MAX_SIDE: u32 = 16_384;
const MAX_SOUND_RATE: u32 = 192_000;
const MAX_CHANNELS: u8 = 8;

/// Width and height in pixels, each from 1 to 16384.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PictureSize {
    width: u32,
    height: u32,
}

impl PictureSize {
    pub fn new(width: u32, height: u32) -> Result<Self, MediaError> {
        let side = 1..=MAX_SIDE;
        if side.contains(&width) && side.contains(&height) {
            Ok(Self { width, height })
        } else {
            Err(MediaError::BadPictureSize { width, height })
        }
    }

    pub fn width(self) -> u32 {
        self.width
    }

    pub fn height(self) -> u32 {
        self.height
    }
}

impl fmt::Display for PictureSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} x {}", self.width, self.height)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Picture(PictureSize),
    /// Samples a second and channels.
    Sound {
        rate: u32,
        channels: u8,
    },
    /// Metadata: there is nothing to say about it.
    Data,
}

impl Format {
    fn kind(self) -> FrameKind {
        match self {
            Self::Picture(_) => FrameKind::Video,
            Self::Sound { .. } => FrameKind::Sound,
            Self::Data => FrameKind::Metadata,
        }
    }
}

/// The set-up of a stream's decoder. Two are equal when their content is: a camera that sends
/// its parameter sets again has not changed them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamConfig {
    codec: Codec,
    format: Format,
    parameter_sets: Vec<Vec<u8>>,
}

impl StreamConfig {
    /// `parameter_sets` in the order a decoder wants them: VPS, SPS and PPS without start code
    /// or length for H.264 and H.265, the sequence header for AV1, the AudioSpecificConfig for
    /// AAC, none for the others.
    pub fn new(
        codec: Codec,
        format: Format,
        parameter_sets: Vec<Vec<u8>>,
    ) -> Result<Self, MediaError> {
        if codec.kind() != format.kind() {
            return Err(MediaError::WrongFormat);
        }
        if let Format::Sound { rate, channels } = format
            && !((1..=MAX_SOUND_RATE).contains(&rate) && (1..=MAX_CHANNELS).contains(&channels))
        {
            return Err(MediaError::BadSoundFormat { rate, channels });
        }
        let bytes: usize = parameter_sets.iter().map(Vec::len).sum();
        if parameter_sets.len() > MAX_PARAMETER_SETS
            || bytes > MAX_PARAMETER_SET_BYTES
            || parameter_sets.iter().any(Vec::is_empty)
        {
            return Err(MediaError::BadParameterSets);
        }
        Ok(Self {
            codec,
            format,
            parameter_sets,
        })
    }

    pub fn codec(&self) -> Codec {
        self.codec
    }

    pub fn format(&self) -> Format {
        self.format
    }

    pub fn parameter_sets(&self) -> &[Vec<u8>] {
        &self.parameter_sets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Format {
        Format::Picture(PictureSize::new(640, 360).unwrap())
    }

    #[test]
    fn a_size_has_two_sides_within_the_limit() {
        assert_eq!(
            PictureSize::new(3840, 2160).unwrap().to_string(),
            "3840 x 2160"
        );
        for (width, height) in [(0, 1), (1, 0), (16_385, 1), (1, u32::MAX)] {
            assert!(PictureSize::new(width, height).is_err());
        }
    }

    #[test]
    fn codec_and_format_belong_together() {
        let sound = |rate, channels| Format::Sound { rate, channels };
        assert!(StreamConfig::new(Codec::H264, picture(), vec![vec![1]]).is_ok());
        assert!(StreamConfig::new(Codec::G711A, sound(8_000, 1), vec![]).is_ok());
        assert!(StreamConfig::new(Codec::OnvifMetadata, Format::Data, vec![]).is_ok());
        for (codec, format) in [
            (Codec::Aac, picture()),
            (Codec::H265, sound(8_000, 1)),
            (Codec::OnvifMetadata, sound(8_000, 1)),
            (Codec::OnvifMetadata, picture()),
            (Codec::Aac, Format::Data),
            (Codec::Aac, sound(0, 1)),
            (Codec::Aac, sound(48_000, 0)),
            (Codec::Aac, sound(u32::MAX, 2)),
        ] {
            assert!(StreamConfig::new(codec, format, vec![]).is_err());
        }
    }

    #[test]
    fn parameter_sets_have_an_upper_end() {
        for sets in [
            vec![vec![]],
            vec![vec![1]; MAX_PARAMETER_SETS + 1],
            vec![vec![1; MAX_PARAMETER_SET_BYTES], vec![1]],
        ] {
            assert_eq!(
                StreamConfig::new(Codec::H264, picture(), sets),
                Err(MediaError::BadParameterSets)
            );
        }
    }
}
