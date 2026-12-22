//! Streams in which decoding can begin at every frame: sound and metadata.

use std::num::NonZeroU32;
use std::sync::Arc;

use bh_media::{Codec, Format, Frame, MediaTime, StartPoint, StreamConfig, UtcMicros};

use crate::rtp::{Order, Packet, Ticks};
use crate::{Assemble, Tally, aac};

/// What becomes a frame.
pub(crate) struct Piece {
    pub timestamp: u32,
    pub arrival: UtcMicros,
    pub bytes: Vec<u8>,
}

/// How the packets of one format are taken apart and put together.
pub(crate) trait Unpack: Send {
    /// Puts what is whole into `out` and says how many frames had to be thrown away. `unsure`:
    /// packets are missing before this one, or it is the first.
    fn unpack(
        &mut self,
        packet: &Packet<'_>,
        arrival: UtcMicros,
        unsure: bool,
        out: &mut Vec<Piece>,
    ) -> u32;

    fn restart(&mut self);
}

/// Each packet is a frame: G.711 (RFC 3551), Opus (RFC 7587).
pub(crate) struct Whole;

impl Unpack for Whole {
    fn unpack(
        &mut self,
        packet: &Packet<'_>,
        arrival: UtcMicros,
        _: bool,
        out: &mut Vec<Piece>,
    ) -> u32 {
        if !packet.payload.is_empty() {
            out.push(Piece {
                timestamp: packet.timestamp,
                arrival,
                bytes: packet.payload.to_vec(),
            });
        }
        0
    }

    fn restart(&mut self) {}
}

pub(crate) struct Plain<U> {
    rate: NonZeroU32,
    config: Arc<StreamConfig>,
    unpack: U,
    source: Option<u32>,
    order: Order,
    ticks: Ticks,
    /// Nothing came since the start.
    fresh: bool,
    lost: u32,
    lost_ever: u64,
}

impl<U: Unpack> Plain<U> {
    pub fn new(rate: NonZeroU32, config: StreamConfig, unpack: U) -> Self {
        Self {
            rate,
            config: Arc::new(config),
            unpack,
            source: None,
            order: Order::default(),
            ticks: Ticks::default(),
            fresh: true,
            lost: 0,
            lost_ever: 0,
        }
    }

    fn frame(&mut self, piece: Piece) -> Option<Frame> {
        let time = MediaTime {
            ticks: self.ticks.at(piece.timestamp),
            rate: self.rate,
        };
        let config = Arc::clone(&self.config);
        let start = StartPoint::Clean;
        let made = Frame::new(config, start, time, piece.arrival, self.lost, piece.bytes);
        let frame = made.ok()?;
        self.lost = 0;
        Some(frame)
    }
}

impl<U: Unpack> Assemble for Plain<U> {
    fn packet(&mut self, packet: &Packet<'_>, arrival: UtcMicros) -> Vec<Frame> {
        if self.source.replace(packet.source) != Some(packet.source) {
            self.restart();
        }
        let Some(missing) = self.order.missing_before(packet.sequence) else {
            return Vec::new();
        };
        self.lost_ever = self.lost_ever.saturating_add(missing.into());
        let unsure = missing > 0 || self.fresh;
        self.fresh = false;
        let mut pieces = Vec::new();
        let thrown_away = self.unpack.unpack(packet, arrival, unsure, &mut pieces);
        self.lost = self
            .lost
            .saturating_add(missing)
            .saturating_add(thrown_away);
        pieces
            .into_iter()
            .filter_map(|piece| self.frame(piece))
            .collect()
    }

    fn restart(&mut self) {
        self.order = Order::default();
        self.ticks.break_off();
        self.unpack.restart();
        self.fresh = true;
        self.lost = 0;
    }

    /// Every frame is one.
    fn need_start(&mut self) {}

    fn tally(&self) -> Tally {
        Tally {
            lost: self.lost_ever,
            ..Tally::default()
        }
    }
}

/// How to decode a sound stream: by the rate and the channels of its description and, for AAC,
/// by its `config` (hexadecimal). `None` when that does not say it, or for another codec.
pub fn sound_config(
    codec: Codec,
    rate: Option<NonZeroU32>,
    channels: Option<u8>,
    config: Option<&str>,
) -> Option<StreamConfig> {
    let rate = rate.map(NonZeroU32::get);
    let (rate, channels, sets) = match codec {
        Codec::G711A | Codec::G711U => (rate.unwrap_or(8_000), channels.unwrap_or(1), vec![]),
        // The description always says 48000 and 2, whatever is inside.
        Codec::Opus => (48_000, channels.unwrap_or(2), vec![]),
        Codec::Aac => {
            let config = aac::from_hex(config?)?;
            let (rate, own_channels) = aac::rate_and_channels(&config)?;
            (rate, own_channels.or(channels)?, vec![config])
        }
        _ => return None,
    };
    StreamConfig::new(codec, Format::Sound { rate, channels }, sets).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::rtp;
    use crate::{HeaderBits, assembler, parse};

    fn sound() -> Box<dyn Assemble> {
        let rate = NonZeroU32::new(8_000);
        let config = sound_config(Codec::G711A, rate, None, None);
        assembler(Codec::G711A, rate.unwrap(), config, HeaderBits::default()).unwrap()
    }

    fn feed(to: &mut dyn Assemble, sequence: u16, timestamp: u32, payload: &[u8]) -> Vec<Frame> {
        let bytes = rtp(sequence, timestamp, false, payload);
        to.packet(&parse(&bytes).unwrap(), UtcMicros::new(5).unwrap())
    }

    #[test]
    fn each_packet_of_sound_is_a_frame() {
        let mut sound = sound();
        let first = feed(sound.as_mut(), 1, 160, &[1, 2]).remove(0);
        assert_eq!(first.payload(), [1, 2]);
        assert!(first.is_key_frame());
        let (rate, channels) = (8_000, 1);
        assert_eq!(first.config().format(), Format::Sound { rate, channels });
        assert!(feed(sound.as_mut(), 2, 320, &[]).is_empty());
        let later = feed(sound.as_mut(), 5, 800, &[3]).remove(0);
        assert_eq!(later.lost_before(), 2);
        assert_eq!(later.media_time().ticks - first.media_time().ticks, 640);
        assert_eq!(sound.tally().lost, 2);
        sound.restart();
        assert_eq!(
            feed(sound.as_mut(), 900, 1, &[3]).remove(0).lost_before(),
            0
        );
    }

    #[test]
    fn sound_that_nobody_can_decode_has_no_configuration() {
        let of = |codec, config| sound_config(codec, None, None, config);
        assert!(of(Codec::Opus, None).is_some());
        for (codec, config) in [
            (Codec::H264, None),
            (Codec::Aac, None),
            (Codec::Aac, Some("")),
            (Codec::Aac, Some("xy")),
            (Codec::Aac, Some("1")),
        ] {
            assert_eq!(of(codec, config), None, "{codec} {config:?}");
        }
        let rate = NonZeroU32::MIN;
        let bits = HeaderBits::default();
        assert!(assembler(Codec::Aac, rate, None, bits).is_none());
        assert!(assembler(Codec::Mjpeg, rate, None, bits).is_none());
    }
}
