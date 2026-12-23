//! Why FFmpeg could not be loaded, and why a picture could not be decoded.

use std::fmt;

use bh_media::{Codec, MediaError};
use bh_model::error::ApiError;

use crate::layout::MAX_SIDE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// Nobody can say which folder is meant.
    NoFolder {
        reason: String,
    },
    NotFound {
        wanted: String,
        place: String,
        found: String,
    },
    /// The file is there, but the system refuses it.
    NotLoadable {
        file: String,
        reason: String,
    },
    WrongVersion {
        file: String,
        wanted: u32,
        found: String,
    },
    MissingFunction {
        file: String,
        name: String,
    },
}

impl LoadError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoFolder { .. } => "decoder.no_folder",
            Self::NotFound { .. } => "decoder.library_not_found",
            Self::NotLoadable { .. } => "decoder.library_not_loadable",
            Self::WrongVersion { .. } => "decoder.library_wrong_version",
            Self::MissingFunction { .. } => "decoder.library_function_missing",
        }
    }

    /// Code, values and sentence together, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        let answer = ApiError::new(self.code(), self.to_string());
        match self {
            Self::NoFolder { reason } => answer.with("reason", reason),
            Self::NotFound {
                wanted,
                place,
                found,
            } => answer
                .with("wanted", wanted)
                .with("place", place)
                .with("found", found),
            Self::NotLoadable { file, reason } => answer.with("file", file).with("reason", reason),
            Self::WrongVersion {
                file,
                wanted,
                found,
            } => answer
                .with("file", file)
                .with("wanted", wanted.to_string())
                .with("found", found),
            Self::MissingFunction { file, name } => answer.with("file", file).with("name", name),
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFolder { reason } => write!(
                f,
                "The folder of the FFmpeg libraries is not known: {reason}."
            ),
            Self::NotFound {
                wanted,
                place,
                found,
            } => write!(
                f,
                "Video cannot be decoded because a library of FFmpeg is missing: looked for \
                 {wanted} in {place}, found {found}. FFmpeg 6 or 7 is needed."
            ),
            Self::NotLoadable { file, reason } => write!(
                f,
                "Video cannot be decoded because the system does not load {file}: {reason}. The \
                 file may be damaged, made for another processor, or need a library that is \
                 missing."
            ),
            Self::WrongVersion {
                file,
                wanted,
                found,
            } => write!(
                f,
                "Video cannot be decoded because {file} is not what its name says: it must have \
                 version {wanted}, but has {found}."
            ),
            Self::MissingFunction { file, name } => write!(
                f,
                "Video cannot be decoded because {file} is incomplete: it has no function {name}."
            ),
        }
    }
}

impl std::error::Error for LoadError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    UnsupportedCodec(Codec),
    /// This build of FFmpeg was made without the decoder.
    NoDecoder(Codec),
    /// The caller asked for a picture without width.
    NoWidth,
    NoMemory,
    Setup {
        codec: Codec,
        reason: String,
    },
    /// The parameter sets or the frame do not have the form of `bh-media`.
    Media(MediaError),
    /// FFmpeg cannot read the stream. The decoder goes on with the next key frame.
    Broken {
        reason: String,
    },
    PictureSize {
        width: i32,
        height: i32,
    },
    PixelFormat {
        name: String,
    },
    /// The decoded picture does not lie in memory as it says.
    Layout,
    Scale,
}

impl DecodeError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedCodec(_) => "decode.codec_unsupported",
            Self::NoDecoder(_) => "decode.decoder_missing",
            Self::NoWidth => "decode.width_invalid",
            Self::NoMemory => "decode.no_memory",
            Self::Setup { .. } => "decode.setup_failed",
            Self::Media(_) => "decode.frame_invalid",
            Self::Broken { .. } => "decode.stream_broken",
            Self::PictureSize { .. } => "decode.picture_size",
            Self::PixelFormat { .. } => "decode.pixel_format",
            Self::Layout => "decode.picture_layout",
            Self::Scale => "decode.scale_failed",
        }
    }

    /// Code, values and sentence together, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        let answer = ApiError::new(self.code(), self.to_string());
        match self {
            Self::UnsupportedCodec(codec) | Self::NoDecoder(codec) => {
                answer.with("codec", codec.name())
            }
            Self::Setup { codec, reason } => {
                answer.with("codec", codec.name()).with("reason", reason)
            }
            Self::Media(error) => answer.with("reason", error.to_string()),
            Self::Broken { reason } => answer.with("reason", reason),
            Self::PictureSize { width, height } => answer
                .with("width", width.to_string())
                .with("height", height.to_string())
                .with("most", MAX_SIDE.to_string()),
            Self::PixelFormat { name } => answer.with("format", name),
            Self::NoWidth | Self::NoMemory | Self::Layout | Self::Scale => answer,
        }
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedCodec(codec) => write!(
                f,
                "{codec} cannot be decoded here: only H.264 and H.265 can."
            ),
            Self::NoDecoder(codec) => write!(
                f,
                "{codec} cannot be decoded: the FFmpeg libraries of this server were made without \
                 a decoder for it."
            ),
            Self::NoWidth => f.write_str("The width of the wanted picture must be at least 1."),
            Self::NoMemory => f.write_str("There is not enough memory to decode the stream."),
            Self::Setup { codec, reason } => {
                write!(f, "The decoder for {codec} could not be set up: {reason}.")
            }
            Self::Media(error) => error.fmt(f),
            Self::Broken { reason } => write!(
                f,
                "The stream could not be decoded: {reason}. Decoding goes on with the next key \
                 frame."
            ),
            Self::PictureSize { width, height } => write!(
                f,
                "A picture of {width} x {height} is not decoded: each side must be from 1 to \
                 {MAX_SIDE}."
            ),
            Self::PixelFormat { name } => write!(
                f,
                "Pictures in the pixel format {name} are not supported: set the camera to 8 bit \
                 4:2:0."
            ),
            Self::Layout => {
                f.write_str("The decoder gave a picture whose lines are shorter than its width.")
            }
            Self::Scale => f.write_str("The decoded picture could not be made smaller."),
        }
    }
}

impl std::error::Error for DecodeError {}

impl From<MediaError> for DecodeError {
    fn from(error: MediaError) -> Self {
        Self::Media(error)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use bh_model::error::is_code;

    use super::*;

    fn every_answer() -> Vec<ApiError> {
        let text = || "x".to_owned();
        let load = [
            LoadError::NoFolder { reason: text() },
            LoadError::NotFound {
                wanted: text(),
                place: text(),
                found: text(),
            },
            LoadError::NotLoadable {
                file: text(),
                reason: text(),
            },
            LoadError::WrongVersion {
                file: text(),
                wanted: 61,
                found: text(),
            },
            LoadError::MissingFunction {
                file: text(),
                name: text(),
            },
        ];
        let decode = [
            DecodeError::UnsupportedCodec(Codec::Av1),
            DecodeError::NoDecoder(Codec::H265),
            DecodeError::NoWidth,
            DecodeError::NoMemory,
            DecodeError::Setup {
                codec: Codec::H264,
                reason: text(),
            },
            DecodeError::Media(MediaError::BrokenUnits),
            DecodeError::Broken { reason: text() },
            DecodeError::PictureSize {
                width: 0,
                height: -1,
            },
            DecodeError::PixelFormat { name: text() },
            DecodeError::Layout,
            DecodeError::Scale,
        ];
        let load = load.iter().map(LoadError::api_error);
        load.chain(decode.iter().map(DecodeError::api_error))
            .collect()
    }

    #[test]
    fn every_error_is_a_sentence_with_a_code_of_its_own() {
        let answers = every_answer();
        for answer in &answers {
            assert!(is_code(&answer.code), "{}", answer.code);
            assert!(answer.error.ends_with('.'), "{}", answer.error);
            assert!(!answer.error.contains("  "), "{}", answer.error);
        }
        let codes: BTreeSet<&str> = answers.iter().map(|answer| answer.code.as_str()).collect();
        assert_eq!(codes.len(), answers.len());
    }

    #[test]
    fn a_missing_library_says_what_where_and_what_was_there() {
        let error = LoadError::NotFound {
            wanted: "avcodec-61.dll or avcodec-60.dll".to_owned(),
            place: "D:\\ffmpeg".to_owned(),
            found: "avcodec-58.dll".to_owned(),
        };
        assert_eq!(
            error.to_string(),
            "Video cannot be decoded because a library of FFmpeg is missing: looked for \
             avcodec-61.dll or avcodec-60.dll in D:\\ffmpeg, found avcodec-58.dll. FFmpeg 6 or 7 \
             is needed."
        );
        assert_eq!(error.api_error().values["found"], "avcodec-58.dll");
    }
}
