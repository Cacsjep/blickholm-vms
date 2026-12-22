//! Reads single bits and the numbers of variable length (exp-Golomb) in a parameter set. Every
//! read ends with `None` at the end of the bytes.

/// Takes out the bytes a coder puts in so that no start code appears inside a unit.
pub(crate) fn unescape(unit: &[u8]) -> Vec<u8> {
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

pub(crate) struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn bit(&mut self) -> Option<bool> {
        let byte = self.bytes.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1 == 1;
        self.at += 1;
        Some(bit)
    }

    /// At most 32 bits.
    pub fn number(&mut self, bits: u32) -> Option<u32> {
        let mut number = 0;
        for _ in 0..bits {
            number = (number << 1) | u32::from(self.bit()?);
        }
        Some(number)
    }

    pub fn skip(&mut self, bits: usize) -> Option<()> {
        self.at = self.at.checked_add(bits)?;
        (self.at / 8 <= self.bytes.len()).then_some(())
    }

    /// `ue(v)` in the standards.
    pub fn unsigned(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.bit()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        ((1_u32 << zeros) - 1).checked_add(self.number(zeros)?)
    }

    /// `se(v)` in the standards.
    pub fn signed(&mut self) -> Option<i64> {
        let code = i64::from(self.unsigned()?);
        Some(if code % 2 == 1 {
            (code + 1) / 2
        } else {
            -(code / 2)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_variable_length() {
        // 1, 010, 011, 00100, 00101: 0 to 4.
        let bytes = [0b1010_0110, 0b0100_0010, 0b1000_0000];
        let mut bits = Bits::new(&bytes);
        for expected in 0..5 {
            assert_eq!(bits.unsigned(), Some(expected));
        }
        let mut bits = Bits::new(&bytes);
        for expected in [0, 1, -1, 2, -2] {
            assert_eq!(bits.signed(), Some(expected));
        }
    }

    #[test]
    fn the_end_is_an_end() {
        assert_eq!(Bits::new(&[]).bit(), None);
        assert_eq!(Bits::new(&[0xff]).number(9), None);
        assert_eq!(Bits::new(&[0; 100]).unsigned(), None);
        assert_eq!(Bits::new(&[0]).skip(9_999), None);
        assert_eq!(Bits::new(&[0]).skip(usize::MAX), None);
        // 31 zeros and only ones: the largest number there is.
        let largest = [0, 0, 0, 1, 0xff, 0xff, 0xff, 0xff];
        assert_eq!(Bits::new(&largest).unsigned(), Some(u32::MAX - 1));
    }

    #[test]
    fn inserted_bytes_are_taken_out() {
        assert_eq!(
            unescape(&[0, 0, 3, 1, 0, 0, 3, 0, 0, 3]),
            [0, 0, 1, 0, 0, 0, 0]
        );
        assert_eq!(unescape(&[3, 0, 3, 0]), [3, 0, 3, 0]);
    }
}
