//! The codecs we take from a device, store and hand out as they are. The XML documents of ONVIF
//! are one of them: they travel, are stored and are handed out like the others.

use std::fmt;

use crate::error::MediaError;
use crate::header::FrameKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Codec {
    H264,
    H265,
    Av1,
    Mjpeg,
    Aac,
    Opus,
    G711A,
    G711U,
    /// Each frame is one document `tt:MetadataStream`.
    OnvifMetadata,
}

impl Codec {
    pub const ALL: [Self; 9] = [
        Self::H264,
        Self::H265,
        Self::Av1,
        Self::Mjpeg,
        Self::Aac,
        Self::Opus,
        Self::G711A,
        Self::G711U,
        Self::OnvifMetadata,
    ];

    /// The name in messages and in the index. It never changes.
    pub fn name(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::H265 => "h265",
            Self::Av1 => "av1",
            Self::Mjpeg => "mjpeg",
            Self::Aac => "aac",
            Self::Opus => "opus",
            Self::G711A => "g711a",
            Self::G711U => "g711u",
            Self::OnvifMetadata => "onvif_metadata",
        }
    }

    pub fn from_name(name: &str) -> Result<Self, MediaError> {
        Self::ALL
            .into_iter()
            .find(|codec| codec.name() == name)
            .ok_or_else(|| MediaError::UnknownCodec {
                given: name.chars().take(100).collect(),
            })
    }

    pub fn is_video(self) -> bool {
        self.kind() == FrameKind::Video
    }

    /// What its frames are called in the header before each.
    pub fn kind(self) -> FrameKind {
        match self {
            Self::H264 | Self::H265 | Self::Av1 | Self::Mjpeg => FrameKind::Video,
            Self::Aac | Self::Opus | Self::G711A | Self::G711U => FrameKind::Sound,
            Self::OnvifMetadata => FrameKind::Metadata,
        }
    }

    /// Whether a frame is a row of units with their length before each (see [`crate::units`]).
    pub fn has_units(self) -> bool {
        matches!(self, Self::H264 | Self::H265)
    }
}

/// The name a person reads.
impl fmt::Display for Codec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::H264 => "H.264",
            Self::H265 => "H.265",
            Self::Av1 => "AV1",
            Self::Mjpeg => "MJPEG",
            Self::Aac => "AAC",
            Self::Opus => "Opus",
            Self::G711A => "G.711 A-law",
            Self::G711U => "G.711 u-law",
            Self::OnvifMetadata => "ONVIF metadata",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_codec_is_found_by_its_name() {
        for codec in Codec::ALL {
            assert_eq!(Codec::from_name(codec.name()), Ok(codec));
        }
    }

    #[test]
    fn a_codec_has_one_kind_of_frame() {
        assert_eq!(Codec::H265.kind(), FrameKind::Video);
        assert_eq!(Codec::G711A.kind(), FrameKind::Sound);
        assert_eq!(Codec::OnvifMetadata.kind(), FrameKind::Metadata);
        assert!(!Codec::OnvifMetadata.is_video() && !Codec::OnvifMetadata.has_units());
    }

    #[test]
    fn an_unknown_codec_is_refused() {
        for name in ["", "H264", "vp9", "h264 "] {
            assert!(Codec::from_name(name).is_err(), "{name}");
        }
        let Err(MediaError::UnknownCodec { given }) = Codec::from_name(&"x".repeat(5000)) else {
            panic!("taken");
        };
        assert_eq!(given.len(), 100);
    }
}
