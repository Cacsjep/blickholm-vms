//! One stream, from its frames to small grey pictures.

use std::fmt;
use std::mem::swap;
use std::sync::Arc;

use bh_media::Codec;

use crate::error::DecodeError;
use crate::ffi::Loaded;
use crate::handle::{Context, Packet, Picture, Scaler, Shape};
use crate::layout::{Depth, smaller};
use crate::units;

/// More pictures than a decoder of these codecs can hold back.
const MAX_WAITING: usize = 32;

/// The brightness of a picture, one byte a pixel. Line `n` begins at `n * stride`, and `data` ends
/// with the last pixel, so the last line may be shorter than `stride`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grey<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub stride: usize,
}

/// Decodes one stream, on the thread that calls it. It may move to another thread, but only one
/// uses it at a time.
pub struct Decoder {
    context: Context,
    packet: Packet,
    /// The newest picture.
    picture: Picture,
    /// Where the next one goes, so that asking in vain does not cost the newest.
    spare: Picture,
    scaler: Option<Scaler>,
    loaded: Arc<Loaded>,
    widest: u32,
    /// Nothing can be decoded before the next key frame.
    needs_key: bool,
}

impl fmt::Debug for Decoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Decoder")
            .field("widest", &self.widest)
            .field("needs_key", &self.needs_key)
            .finish_non_exhaustive()
    }
}

impl Decoder {
    pub(crate) fn new(
        loaded: &Arc<Loaded>,
        codec: Codec,
        config: &[Vec<u8>],
        widest: u32,
    ) -> Result<Self, DecodeError> {
        if widest == 0 {
            return Err(DecodeError::NoWidth);
        }
        Ok(Self {
            context: Context::open(loaded, codec, &units::joined(config)?)?,
            packet: Packet::new(loaded)?,
            picture: Picture::new(loaded)?,
            spare: Picture::new(loaded)?,
            scaler: None,
            loaded: Arc::clone(loaded),
            widest,
            needs_key: true,
        })
    }

    /// Takes the next frame, as `Frame::payload` and `Frame::is_key_frame` give it, and gives the
    /// newest picture that is ready. `None`: the decoder needs more frames, or the first key frame
    /// has not come. A stream with pictures that are shown later than sent comes out that much
    /// later. After an error frames are passed over until the next key frame.
    pub fn feed(&mut self, frame: &[u8], is_key: bool) -> Result<Option<Grey<'_>>, DecodeError> {
        if self.needs_key {
            if !is_key {
                return Ok(None);
            }
            self.context.flush();
            self.needs_key = false;
        }
        match self.decode(frame, is_key) {
            Ok(true) => self.grey().map(Some),
            Ok(false) => Ok(None),
            Err(error) => {
                self.needs_key = true;
                Err(error)
            }
        }
    }

    /// Whether a new picture is there.
    fn decode(&mut self, frame: &[u8], is_key: bool) -> Result<bool, DecodeError> {
        self.packet.fill(frame, is_key)?;
        let mut taken = self.context.send(&self.packet);
        if let Ok(false) = taken {
            // Pictures wait inside, left there by an error. They are older than this frame.
            self.newest()?;
            taken = self.context.send(&self.packet);
        }
        self.packet.clear();
        if !taken? {
            return Err(DecodeError::Broken {
                reason: "the decoder takes no more frames".to_owned(),
            });
        }
        self.newest()
    }

    /// Takes every picture that is ready and keeps the last.
    fn newest(&mut self) -> Result<bool, DecodeError> {
        let mut found = false;
        for _ in 0..MAX_WAITING {
            if !self.context.receive(&mut self.spare)? {
                break;
            }
            swap(&mut self.picture, &mut self.spare);
            found = true;
        }
        Ok(found)
    }

    fn grey(&mut self) -> Result<Grey<'_>, DecodeError> {
        let (plane, depth, data) = self.picture.brightness()?;
        let (width, height) = smaller(plane.width, plane.height, self.widest);
        if depth == Depth::Eight && width == plane.width {
            return Ok(Grey {
                data,
                width,
                height,
                stride: plane.stride,
            });
        }
        let shape = Shape {
            from: (plane.width, plane.height),
            depth,
            to: (width, height),
        };
        // A camera can change its size in the middle of a stream.
        let scaler = match self.scaler.take().filter(|scaler| scaler.shape() == shape) {
            Some(scaler) => scaler,
            None => Scaler::new(&self.loaded, shape)?,
        };
        self.scaler.insert(scaler).scale(data, plane.stride)
    }
}
