//! Why bytes or values are not a frame. Whoever talks to the other side turns it into an error
//! of its own, with a code.

use std::fmt;

use crate::frame::{MAX_FRAME_BYTES, MAX_UNITS};
use crate::header::HEADER_BYTES;
use crate::stream::{MAX_PARAMETER_SET_BYTES, MAX_PARAMETER_SETS};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaError {
    HeaderTooShort { got: usize },
    UnknownKind { given: u8 },
    UnknownFlags { given: u8 },
    TooLarge { bytes: usize },
    WrongLength { announced: usize, got: usize },
    BadTime,
    UnknownCodec { given: String },
    Empty,
    BrokenUnits,
    TooManyUnits,
    BadPictureSize { width: u32, height: u32 },
    BadSoundFormat { rate: u32, channels: u8 },
    BadParameterSets,
    WrongFormat,
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HeaderTooShort { got } => {
                write!(f, "A frame header has {HEADER_BYTES} bytes, not {got}.")
            }
            Self::UnknownKind { given } => write!(f, "There is no kind of frame {given}."),
            Self::UnknownFlags { given } => {
                write!(f, "The frame has flags we do not know: {given:#010b}.")
            }
            Self::TooLarge { bytes } => write!(
                f,
                "The frame has {bytes} bytes: at most {MAX_FRAME_BYTES} are allowed."
            ),
            Self::WrongLength { announced, got } => write!(
                f,
                "The frame announces {announced} bytes, but {got} bytes came."
            ),
            Self::BadTime => f.write_str("The time is not between the years 1970 and 9999."),
            Self::UnknownCodec { given } => write!(f, "There is no codec {given:?}."),
            Self::Empty => f.write_str("The frame has no bytes."),
            Self::BrokenUnits => {
                f.write_str("The lengths of the units in the frame do not match its bytes.")
            }
            Self::TooManyUnits => write!(f, "The frame has more than {MAX_UNITS} units."),
            Self::BadPictureSize { width, height } => {
                write!(f, "{width} x {height} is not a size of a picture.")
            }
            Self::BadSoundFormat { rate, channels } => write!(
                f,
                "{channels} channels at {rate} samples a second is not a sound format."
            ),
            Self::BadParameterSets => write!(
                f,
                "The parameter sets are not valid: at most {MAX_PARAMETER_SETS}, none empty, \
                 together at most {MAX_PARAMETER_SET_BYTES} bytes."
            ),
            Self::WrongFormat => {
                f.write_str(
                "A video codec needs the size of its picture, a sound codec its rate, metadata neither.",
            )
            }
        }
    }
}

impl std::error::Error for MediaError {}
