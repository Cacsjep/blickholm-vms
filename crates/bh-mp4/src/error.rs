//! Why bytes are not a segment of ours, or why frames cannot become one.

use std::fmt;

use bh_media::{Codec, MediaError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mp4Error {
    /// The bytes end inside something.
    Cut,
    /// The named part says something that cannot be.
    Broken(&'static str),
    /// The bytes hold no recording of ours, or one of a later form.
    NotOurs,
    UnsupportedCodec(Codec),
    BadParameterSets(&'static str),
    BadSound {
        rate: u32,
        channels: u8,
    },
    TooLarge,
    Empty,
    BadTime,
    Media(MediaError),
}

impl fmt::Display for Mp4Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cut => f.write_str("The recording ends in the middle of a part."),
            Self::Broken(part) => write!(f, "The recording is damaged in its part {part:?}."),
            Self::NotOurs => f.write_str("This is no recording this version can read."),
            Self::UnsupportedCodec(codec) => {
                write!(
                    f,
                    "Recording {codec} is not possible yet, only H.264 and H.265 with sound as \
                     G.711, AAC or Opus."
                )
            }
            Self::BadParameterSets(why) => write!(
                f,
                "The camera's description of its stream cannot be stored: {why}."
            ),
            Self::BadSound { rate, channels } => write!(
                f,
                "Sound with {rate} samples a second and {channels} channels cannot be stored: set \
                 fewer in the camera."
            ),
            Self::TooLarge => f.write_str("A part of the recording is over its largest size."),
            Self::Empty => f.write_str("A part of a recording needs at least one picture."),
            Self::BadTime => f.write_str("The times of the pictures lie too far apart."),
            Self::Media(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Mp4Error {}

impl From<MediaError> for Mp4Error {
    fn from(error: MediaError) -> Self {
        Self::Media(error)
    }
}
