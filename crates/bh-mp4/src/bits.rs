//! The few bits of a sequence parameter set a decoder's set-up repeats: the kind of colour and
//! the depth of a sample. Every read ends with `None` at the end of the bytes.

/// What is wanted stands far in front of this; what follows is not even copied.
const MAX_READ: usize = 2048;

/// Chroma format, depth of brightness and depth of colour, both less 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Depth {
    pub chroma: u8,
    pub luma: u8,
    pub colour: u8,
}

/// The unit without the bytes a coder puts in so that no start code appears inside it.
pub(crate) fn unescape(unit: &[u8]) -> Vec<u8> {
    let unit = unit.get(..MAX_READ).unwrap_or(unit);
    let mut plain = Vec::with_capacity(unit.len());
    let mut zeros = 0;
    for &byte in unit {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        plain.push(byte);
    }
    plain
}

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<bool> {
        let byte = self.bytes.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1 == 1;
        self.at += 1;
        Some(bit)
    }

    /// `ue(v)` in the standards.
    fn unsigned(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.bit()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let mut number = 0_u32;
        for _ in 0..zeros {
            number = (number << 1) | u32::from(self.bit()?);
        }
        ((1_u32 << zeros) - 1).checked_add(number)
    }

    fn depth(&mut self) -> Option<u8> {
        u8::try_from(self.unsigned()?)
            .ok()
            .filter(|depth| *depth <= 8)
    }

    fn chroma(&mut self) -> Option<u8> {
        let chroma = u8::try_from(self.unsigned()?)
            .ok()
            .filter(|chroma| *chroma <= 3)?;
        if chroma == 3 {
            self.bit()?;
        }
        Some(chroma)
    }
}

/// Of an H.264 set (7.3.2.1.1) whose profile has these fields.
pub(crate) fn h264_depth(plain: &[u8]) -> Option<Depth> {
    let mut bits = Bits {
        bytes: plain,
        at: 4 * 8,
    };
    bits.unsigned()?;
    Some(Depth {
        chroma: bits.chroma()?,
        luma: bits.depth()?,
        colour: bits.depth()?,
    })
}

/// Of an H.265 set (7.3.2.2) with this many further layers.
pub(crate) fn h265_depth(plain: &[u8], layers: u8) -> Option<Depth> {
    // Unit header, one byte, profile and level.
    let mut bits = Bits {
        bytes: plain,
        at: 15 * 8,
    };
    let mut further = 0;
    for _ in 0..layers {
        further += if bits.bit()? { 88 } else { 0 };
        further += if bits.bit()? { 8 } else { 0 };
    }
    if layers > 0 {
        further += 2 * (8 - usize::from(layers.min(8)));
    }
    bits.at += further;
    bits.unsigned()?;
    let chroma = bits.chroma()?;
    bits.unsigned()?;
    bits.unsigned()?;
    if bits.bit()? {
        for _ in 0..4 {
            bits.unsigned()?;
        }
    }
    Some(Depth {
        chroma,
        luma: bits.depth()?,
        colour: bits.depth()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{H264_SPS, H265_SPS};

    #[test]
    fn depths_are_read() {
        let usual = Some(Depth {
            chroma: 1,
            luma: 0,
            colour: 0,
        });
        assert_eq!(h264_depth(&unescape(H264_SPS)), usual);
        assert_eq!(h265_depth(&unescape(H265_SPS), 0), usual);
    }

    #[test]
    fn cut_and_senseless_sets_end() {
        for end in 0..16 {
            assert_eq!(h265_depth(H265_SPS.get(..end).unwrap_or_default(), 6), None);
        }
        assert_eq!(h264_depth(&[0; 100]), None);
        assert_eq!(h265_depth(&[0; 100], 7), None);
        let _ = h265_depth(&[0xff; 100], 7);
    }
}
