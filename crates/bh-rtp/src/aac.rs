//! AAC in RTP (RFC 3640): each packet begins with the lengths of its frames, or holds a piece of
//! one that is too long for a packet.

use bh_media::UtcMicros;

use crate::bits::Bits;
use crate::plain::{Piece, Unpack};
use crate::rtp::Packet;

/// Samples in a frame, and so the ticks from one to the next.
const SAMPLES: u32 = 1_024;
const MAX_FRAME: usize = 64 * 1024;
const MAX_FRAMES: usize = 64;
const MAX_CONFIG: usize = 64;
const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

/// How many bits each part of a frame's header has: `sizelength`, `indexlength` and
/// `indexdeltalength` in the description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderBits {
    pub size: u32,
    pub index: u32,
    pub delta: u32,
}

/// Those of the usual mode, `AAC-hbr`.
impl Default for HeaderBits {
    fn default() -> Self {
        Self {
            size: 13,
            index: 3,
            delta: 3,
        }
    }
}

/// Two digits a byte. `None` for anything else, also for nothing.
pub(crate) fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> = text
        .trim()
        .chars()
        .map(|c| c.to_digit(16).and_then(|digit| u8::try_from(digit).ok()))
        .collect();
    let digits = digits.filter(|digits| {
        !digits.is_empty() && digits.len().is_multiple_of(2) && digits.len() <= 2 * MAX_CONFIG
    })?;
    let bytes = digits.chunks(2);
    Some(
        bytes
            .map(|pair| pair.iter().fold(0, |byte, digit| (byte << 4) | digit))
            .collect(),
    )
}

/// From an AudioSpecificConfig (ISO 14496-3, 1.6.2.1). Channels in an order of their own are
/// `None`.
pub(crate) fn rate_and_channels(config: &[u8]) -> Option<(u32, Option<u8>)> {
    let mut bits = Bits::new(config);
    if bits.number(5)? == 31 {
        bits.skip(6)?;
    }
    let rate = match bits.number(4)? {
        15 => bits.number(24)?,
        index => *RATES.get(usize::try_from(index).ok()?)?,
    };
    let channels = match bits.number(4)? {
        0 => None,
        7 => Some(8),
        channels => Some(u8::try_from(channels).ok()?),
    };
    Some((rate, channels))
}

pub(crate) struct Aac {
    bits: HeaderBits,
    /// A frame whose pieces are still coming, and how long it will be.
    open: Option<(Piece, usize)>,
}

impl Aac {
    pub fn new(bits: HeaderBits) -> Self {
        Self { bits, open: None }
    }

    /// The lengths of the frames in a packet, and their bytes.
    fn sizes<'a>(&self, payload: &'a [u8]) -> Option<(Vec<usize>, &'a [u8])> {
        let (length, rest) = payload.split_first_chunk::<2>()?;
        let length = u32::from(u16::from_be_bytes(*length));
        let (headers, data) = rest.split_at_checked(length.div_ceil(8).try_into().ok()?)?;
        let mut bits = Bits::new(headers);
        let (mut sizes, mut read) = (Vec::new(), 0_u32);
        while read < length {
            let index = if sizes.is_empty() {
                self.bits.index
            } else {
                self.bits.delta
            };
            // More than 32 bits a part is no header of any camera.
            if self.bits.size > 32 || index > 32 || sizes.len() == MAX_FRAMES {
                return None;
            }
            let size = usize::try_from(bits.number(self.bits.size)?).ok()?;
            bits.number(index)?;
            read += self.bits.size + index;
            if size == 0 || size > MAX_FRAME {
                return None;
            }
            sizes.push(size);
        }
        (!sizes.is_empty()).then_some((sizes, data))
    }

    /// One more piece. Says how many frames were thrown away.
    fn piece(&mut self, new: Piece, size: usize, out: &mut Vec<Piece>) -> u32 {
        let Some((mut piece, whole)) = self.open.take() else {
            self.open = Some((new, size));
            return 0;
        };
        if piece.timestamp != new.timestamp || whole != size {
            self.open = Some((new, size));
            return 1;
        }
        piece.bytes.extend(new.bytes);
        if piece.bytes.len() > whole {
            return 1;
        }
        if piece.bytes.len() == whole {
            out.push(piece);
        } else {
            self.open = Some((piece, whole));
        }
        0
    }
}

impl Unpack for Aac {
    fn unpack(
        &mut self,
        packet: &Packet<'_>,
        arrival: UtcMicros,
        unsure: bool,
        out: &mut Vec<Piece>,
    ) -> u32 {
        let mut thrown_away = 0;
        if unsure && self.open.take().is_some() {
            thrown_away += 1;
        }
        if packet.payload.is_empty() {
            return thrown_away;
        }
        let Some((sizes, mut data)) = self.sizes(packet.payload) else {
            return thrown_away + 1;
        };
        let new = |timestamp, bytes: &[u8]| Piece {
            timestamp,
            arrival,
            bytes: bytes.to_vec(),
        };
        if let [size] = sizes.as_slice()
            && *size > data.len()
        {
            return thrown_away + self.piece(new(packet.timestamp, data), *size, out);
        }
        if self.open.take().is_some() {
            thrown_away += 1;
        }
        let mut timestamp = packet.timestamp;
        for size in sizes {
            let Some((frame, behind)) = data.split_at_checked(size) else {
                return thrown_away + 1;
            };
            out.push(new(timestamp, frame));
            data = behind;
            timestamp = timestamp.wrapping_add(SAMPLES);
        }
        thrown_away
    }

    fn restart(&mut self) {
        self.open = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Payload type and source do not matter here.
    fn unpack(aac: &mut Aac, timestamp: u32, unsure: bool, payload: &[u8]) -> (Vec<Piece>, u32) {
        let packet = Packet {
            marker: true,
            payload_type: 96,
            sequence: 0,
            timestamp,
            source: 7,
            payload,
        };
        let mut out = Vec::new();
        let arrival = UtcMicros::new(1).unwrap();
        let thrown_away = aac.unpack(&packet, arrival, unsure, &mut out);
        (out, thrown_away)
    }

    fn aac() -> Aac {
        Aac::new(HeaderBits::default())
    }

    #[test]
    fn a_configuration_names_rate_and_channels() {
        // AAC-LC, 16 kHz, mono; the same with 44.1 kHz stereo.
        let read = |hex| rate_and_channels(&from_hex(hex).unwrap());
        assert_eq!(read("1408"), Some((16_000, Some(1))));
        assert_eq!(read("1210"), Some((44_100, Some(2))));
        assert_eq!(read("14"), None);
        // An index that has no rate.
        assert_eq!(read("1688"), None);
    }

    #[test]
    fn several_frames_in_a_packet() {
        // 32 bits of headers: 2 and 1 bytes.
        let payload = [0, 32, 0, 2 << 3, 0, 1 << 3, 7, 8, 9];
        let (frames, thrown_away) = unpack(&mut aac(), 100, false, &payload);
        let frames: Vec<_> = frames.into_iter().map(|f| (f.timestamp, f.bytes)).collect();
        assert_eq!(frames, [(100, vec![7, 8]), (1_124, vec![9])]);
        assert_eq!(thrown_away, 0);
    }

    #[test]
    fn a_frame_in_pieces() {
        let piece = |byte| [0, 16, 0, 3 << 3, byte];
        let mut aac = aac();
        for byte in [1, 2] {
            assert!(unpack(&mut aac, 5, false, &piece(byte)).0.is_empty());
        }
        let (whole, _) = unpack(&mut aac, 5, false, &piece(3));
        assert_eq!(whole[0].bytes, [1, 2, 3]);
        // One is missing in the middle of the next.
        unpack(&mut aac, 6, false, &piece(1));
        let (none, thrown_away) = unpack(&mut aac, 6, true, &piece(3));
        assert_eq!((none.len(), thrown_away), (0, 1));
        let (none, thrown_away) = unpack(&mut aac, 7, false, &piece(1));
        assert_eq!((none.len(), thrown_away), (0, 1));
    }

    #[test]
    fn broken_packets_are_thrown_away() {
        for payload in [
            &[0][..],
            &[0, 0, 1],
            &[0, 16, 0],
            &[255, 255, 0, 8, 1],
            // A frame of no bytes, and two of which the second is cut.
            &[0, 16, 0, 0, 1],
            &[0, 32, 0, 8, 0, 16, 1, 1],
        ] {
            assert_eq!(unpack(&mut aac(), 0, false, payload).1, 1, "{payload:?}");
        }
        let odd = HeaderBits {
            size: 0,
            index: 0,
            delta: 0,
        };
        assert_eq!(unpack(&mut Aac::new(odd), 0, false, &[0, 16, 0, 8, 1]).1, 1);
    }
}
