//! What the tests build: parameter sets, packets. The crates above use it in their tests through
//! the feature `testing`; the only program that does is the simulated camera, `bh-sim-device`.

/// 1280 x 720, as a common encoder writes it.
pub const H265_SPS: [u8; 24] = [
    0x42, 0x01, 0x01, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03,
    0x00, 0x5d, 0xa0, 0x02, 0x80, 0x80, 0x2d, 0x16,
];
pub const H264_PPS: [u8; 4] = [0x68, 0xce, 0x3c, 0x80];

/// Writes a unit bit by bit.
pub struct Writer {
    header: Vec<u8>,
    bits: Vec<bool>,
}

impl Writer {
    pub fn new(header: &[u8]) -> Self {
        Self {
            header: header.to_vec(),
            bits: Vec::new(),
        }
    }

    pub fn bits(&mut self, value: u32, count: u32) -> &mut Self {
        for at in (0..count).rev() {
            self.bits.push((value >> at) & 1 == 1);
        }
        self
    }

    pub fn zeros(&mut self, count: usize) -> &mut Self {
        self.bits.extend(vec![false; count]);
        self
    }

    /// Zeros up to the next whole byte.
    pub fn align(&mut self) -> &mut Self {
        let whole = self.bits.len().next_multiple_of(8);
        self.bits.resize(whole, false);
        self
    }

    pub fn ue(&mut self, value: u32) -> &mut Self {
        let digits = 32 - (value + 1).leading_zeros();
        self.bits(0, digits - 1).bits(value + 1, digits)
    }

    /// The whole unit, closed and with the bytes that keep start codes out.
    pub fn unit(&self) -> Vec<u8> {
        let mut bits = self.bits.clone();
        bits.push(true);
        let mut unit = self.header.clone();
        let mut zeros = 0;
        for chunk in bits.chunks(8) {
            let byte = (0..8).fold(0, |byte, at| {
                (byte << 1) | u8::from(chunk.get(at).copied().unwrap_or(false))
            });
            if zeros >= 2 && byte <= 3 {
                unit.push(3);
                zeros = 0;
            }
            zeros = if byte == 0 { zeros + 1 } else { 0 };
            unit.push(byte);
        }
        unit
    }
}

/// A baseline set; the sides are even.
pub fn h264_sps(width: u32, height: u32) -> Vec<u8> {
    let (across, down) = (width.div_ceil(16), height.div_ceil(16));
    let mut writer = Writer::new(&[0x67]);
    writer.bits(66, 8).bits(0, 8).bits(30, 8).ue(0).ue(0).ue(2);
    writer.ue(1).bits(0, 1).ue(across - 1).ue(down - 1);
    writer.bits(1, 1).bits(1, 1).bits(1, 1);
    writer.ue(0).ue((across * 16 - width) / 2);
    writer.ue(0).ue((down * 16 - height) / 2);
    writer.bits(0, 1).unit()
}

/// The payloads of a unit, each of at most `most` bytes: the unit itself, or its pieces (FU-A).
pub fn h264_payloads(unit: &[u8], most: usize) -> Vec<Vec<u8>> {
    let Some((header, rest)) = unit.split_first().filter(|_| unit.len() > most) else {
        return vec![unit.to_vec()];
    };
    let pieces = rest.chunks(most.saturating_sub(2).max(1));
    let last = pieces.len() - 1;
    let pieces = pieces.enumerate().map(|(at, piece)| {
        let begins = u8::from(at == 0) << 7;
        let ends = u8::from(at == last) << 6;
        let mut payload = vec![(header & 0xe0) | 28, begins | ends | (header & 0x1f)];
        payload.extend(piece);
        payload
    });
    pieces.collect()
}

/// An RTP packet of payload type 96 from the source 7.
pub fn rtp(sequence: u16, timestamp: u32, marker: bool, payload: &[u8]) -> Vec<u8> {
    let mut packet = vec![0x80, 96 | (u8::from(marker) << 7)];
    packet.extend(sequence.to_be_bytes());
    packet.extend(timestamp.to_be_bytes());
    packet.extend(7_u32.to_be_bytes());
    packet.extend(payload);
    packet
}
