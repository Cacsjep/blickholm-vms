//! The frame every part of Blickholm VMS shares: what a driver hands over, what is recorded and
//! what a client gets, with its codec, its times and the 32 bytes that go before it on a media
//! connection. It may use `bh-model` and the standard library, and no I/O, async runtime or
//! clock.
//!
//! A frame is made once, checked while it is made, and then shared by reference, uncopied and
//! undecoded.

mod codec;
mod device;
mod error;
mod frame;
mod header;
mod stream;
mod time;

pub use codec::Codec;
pub use device::{Function, Transport};
pub use error::MediaError;
pub use frame::{Frame, MAX_FRAME_BYTES, MAX_UNITS, StartPoint, units};
pub use header::{Flags, FrameHeader, FrameKind, HEADER_BYTES};
pub use stream::{Format, MAX_PARAMETER_SET_BYTES, MAX_PARAMETER_SETS, PictureSize, StreamConfig};
pub use time::{MediaTime, UtcMicros};
