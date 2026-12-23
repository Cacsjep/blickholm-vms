//! What a camera sends, made into frames: the RTP packets of H.264, H.265, sound and ONVIF
//! metadata, in their order and with their losses counted. Also what a camera says of its streams
//! ([`sdp`]) and the reports it gets about them ([`rtcp`]). Plain functions over bytes, each with
//! an upper end. It may use `bh-media` only, and no network, clock or async runtime.
//!
//! [`parse`] reads a packet, [`Reorder`] sorts what came over UDP, and what [`assembler`] gives
//! puts the packets of one stream together. [`config_of`] reads the parameter sets a camera
//! describes a stream with.

mod aac;
mod assemble;
pub mod base64;
mod bits;
mod h264;
mod h265;
mod metadata;
mod plain;
mod reception;
mod reorder;
pub mod rtcp;
mod rtp;
pub mod sdp;
mod sps;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod units;

use std::num::NonZeroU32;

use bh_media::{Codec, Frame, StreamConfig, UtcMicros};

pub use aac::HeaderBits;
pub use plain::sound_config;
pub use reception::{Numbers, Reception};
pub use reorder::Reorder;
pub use rtp::{Packet, parse};
pub use units::config_of;

/// What happened to a stream since its assembler exists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Packets that were missing.
    pub lost: u64,
    /// Whole pictures not given out because a key frame has to come first.
    pub left_out: u64,
    /// Since the last start frames came, but nobody could say how to decode them.
    pub unreadable: bool,
}

/// Makes whole frames of the packets of one stream.
pub trait Assemble: Send {
    /// The frames that are whole with this packet. `arrival` is the time of the packet.
    fn packet(&mut self, packet: &Packet<'_>, arrival: UtcMicros) -> Vec<Frame>;

    /// The stream begins anew, after a pause or because the camera counts anew.
    fn restart(&mut self);

    /// The next frame given out is one decoding can begin at.
    fn need_start(&mut self);

    fn tally(&self) -> Tally;
}

/// `rate` is that of the stream's own time, `config` what the camera described. `None` for a
/// codec we do not take, and for sound of which the camera did not say how to decode it.
pub fn assembler(
    codec: Codec,
    rate: NonZeroU32,
    config: Option<StreamConfig>,
    header_bits: HeaderBits,
) -> Option<Box<dyn Assemble>> {
    Some(match codec {
        Codec::H264 | Codec::H265 => Box::new(assemble::Assembler::new(codec, rate, config)),
        Codec::G711A | Codec::G711U | Codec::Opus => {
            Box::new(plain::Plain::new(rate, config?, plain::Whole))
        }
        Codec::Aac => Box::new(plain::Plain::new(rate, config?, aac::Aac::new(header_bits))),
        Codec::OnvifMetadata => Box::new(plain::Plain::new(
            rate,
            config?,
            metadata::Metadata::default(),
        )),
        Codec::Av1 | Codec::Mjpeg => return None,
    })
}
