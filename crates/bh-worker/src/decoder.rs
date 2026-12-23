//! `bh-decode` as the worker needs it.

use std::path::PathBuf;

use bh_decode::{Decoder, Library};
use bh_media::StreamConfig;
use bh_model::error::ApiError;
use bh_motion::Grey;

use crate::streams::Pictures;

/// Names the folder with the libraries. Without it they are looked for where `bh-decode` says.
const FOLDER: &str = "BH_FFMPEG_DIR";
/// Ten pixels for each cell of the grid of `bh-motion`.
const WIDEST: u32 = 640;

pub fn library() -> Result<Library, ApiError> {
    let folder = std::env::var_os(FOLDER)
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from);
    bh_decode::load(folder.as_deref()).map_err(|error| error.api_error())
}

pub fn open<'a>(
    library: &'a Library,
    config: &StreamConfig,
) -> Result<Box<dyn Pictures + 'a>, ApiError> {
    let decoder = library
        .decoder(config.codec(), config.parameter_sets(), WIDEST)
        .map_err(|error| error.api_error())?;
    Ok(Box::new(Decoding(decoder)))
}

struct Decoding(Decoder);

impl Pictures for Decoding {
    fn feed(&mut self, payload: &[u8], is_key: bool) -> Result<Option<Grey<'_>>, ApiError> {
        let picture = self
            .0
            .feed(payload, is_key)
            .map_err(|error| error.api_error())?;
        Ok(picture.map(|picture| Grey {
            data: picture.data,
            width: side(picture.width),
            height: side(picture.height),
            stride: picture.stride,
        }))
    }
}

/// A side too long for this computer is no picture for the detector, which then sees nothing.
fn side(pixels: u32) -> usize {
    usize::try_from(pixels).unwrap_or(0)
}
