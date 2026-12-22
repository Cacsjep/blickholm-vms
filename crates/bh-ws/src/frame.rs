//! The frames of RFC 6455 section 5 as bytes: their heads, the mask, and what a close carries.

/// Which side of the connection this is. Only a client masks what it sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// It accepted the connection.
    Server,
    /// It opened the connection.
    Client,
}

/// The kind of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// The next part of a message.
    Continue,
    /// A text, or its first part.
    Text,
    /// Bytes, or their first part.
    Binary,
    /// The goodbye.
    Close,
    /// Asks for a sign of life.
    Ping,
    /// Gives it.
    Pong,
}

impl Op {
    fn parse(bits: u8) -> Option<Self> {
        Some(match bits {
            0 => Self::Continue,
            1 => Self::Text,
            2 => Self::Binary,
            8 => Self::Close,
            9 => Self::Ping,
            10 => Self::Pong,
            _ => return None,
        })
    }

    fn bits(self) -> u8 {
        match self {
            Self::Continue => 0,
            Self::Text => 1,
            Self::Binary => 2,
            Self::Close => 8,
            Self::Ping => 9,
            Self::Pong => 10,
        }
    }

    pub(crate) fn is_control(self) -> bool {
        matches!(self, Self::Close | Self::Ping | Self::Pong)
    }
}

/// The largest payload of a close, ping or pong.
const MAX_CONTROL: usize = 125;

/// The part of a frame before its payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Head {
    /// Whether the message ends with this frame.
    pub last: bool,
    /// The kind.
    pub op: Op,
    /// What the payload is masked with.
    pub mask: Option<[u8; 4]>,
    /// The bytes of the payload.
    pub len: u64,
}

/// Reads a head and says how many bytes it took; `None` when more bytes are needed. The error
/// says which rule is broken.
pub(crate) fn parse(bytes: &[u8]) -> Result<Option<(Head, usize)>, &'static str> {
    let Some((&[first, second], rest)) = bytes.split_first_chunk::<2>() else {
        return Ok(None);
    };
    if first & 0x70 != 0 {
        return Err("A reserved bit is set.");
    }
    let Some(op) = Op::parse(first & 0x0f) else {
        return Err("The kind of a frame is not known.");
    };
    let last = first & 0x80 != 0;
    let short = second & 0x7f;
    if op.is_control() && (!last || usize::from(short) > MAX_CONTROL) {
        return Err("A control frame is cut in parts or too long.");
    }
    let (len, rest) = match short {
        126 => match rest.split_first_chunk::<2>() {
            Some((len, rest)) => (u64::from(u16::from_be_bytes(*len)), rest),
            None => return Ok(None),
        },
        127 => match rest.split_first_chunk::<8>() {
            Some((len, rest)) => (u64::from_be_bytes(*len), rest),
            None => return Ok(None),
        },
        short => (u64::from(short), rest),
    };
    let least = match short {
        126 => 126,
        127 => 0x1_0000,
        _ => 0,
    };
    if len < least || len > i64::MAX.unsigned_abs() {
        return Err("The length of a frame is not written as it must be.");
    }
    let (mask, rest) = if second & 0x80 == 0 {
        (None, rest)
    } else {
        match rest.split_first_chunk::<4>() {
            Some((mask, rest)) => (Some(*mask), rest),
            None => return Ok(None),
        }
    };
    let head = Head {
        last,
        op,
        mask,
        len,
    };
    Ok(Some((head, bytes.len().saturating_sub(rest.len()))))
}

impl Head {
    /// The head as it is sent.
    pub fn to_bytes(self) -> Vec<u8> {
        let masked = if self.mask.is_some() { 0x80 } else { 0 };
        let mut bytes = Vec::with_capacity(14);
        bytes.push(self.op.bits() | if self.last { 0x80 } else { 0 });
        match (u8::try_from(self.len), u16::try_from(self.len)) {
            (Ok(len), _) if len < 126 => bytes.push(masked | len),
            (_, Ok(len)) => {
                bytes.push(masked | 126);
                bytes.extend_from_slice(&len.to_be_bytes());
            }
            _ => {
                bytes.push(masked | 127);
                bytes.extend_from_slice(&self.len.to_be_bytes());
            }
        }
        bytes.extend_from_slice(self.mask.as_ref().map_or(&[][..], |mask| mask));
        bytes
    }
}

/// Puts the mask on or takes it off. `offset` is where in the payload `data` begins.
pub fn mask(data: &mut [u8], mut key: [u8; 4], offset: u64) {
    // The remainder is below 4, so it always fits.
    key.rotate_left(usize::try_from(offset % 4).unwrap_or(0));
    let [a, b, c, d] = key;
    // Eight bytes at once: a video frame is large, and every byte of it passes here.
    let wide = u64::from_ne_bytes([a, b, c, d, a, b, c, d]);
    let (whole, rest) = data.as_chunks_mut::<8>();
    for chunk in whole {
        *chunk = (u64::from_ne_bytes(*chunk) ^ wide).to_ne_bytes();
    }
    for (byte, key) in rest.iter_mut().zip(key.iter().cycle()) {
        *byte ^= key;
    }
}

/// Whether a close may carry this code on the wire.
pub(crate) fn may_be_sent(code: u16) -> bool {
    matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999)
}

/// The payload of a close: empty when the code is one that is never sent. A long reason is cut.
pub fn close_payload(code: u16, reason: &str) -> Vec<u8> {
    if !may_be_sent(code) {
        return Vec::new();
    }
    let end = reason.floor_char_boundary(MAX_CONTROL - 2);
    let mut payload = code.to_be_bytes().to_vec();
    payload.extend_from_slice(reason.get(..end).unwrap_or_default().as_bytes());
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(last: bool, op: Op, mask: Option<[u8; 4]>, len: u64) -> Head {
        Head {
            last,
            op,
            mask,
            len,
        }
    }

    #[test]
    fn heads_are_those_of_the_rfc() {
        // Section 5.7.
        let key = [0x37, 0xfa, 0x21, 0x3d];
        let frames: [(&[u8], Head); 7] = [
            (&[0x81, 0x05], head(true, Op::Text, None, 5)),
            (
                &[0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d],
                head(true, Op::Text, Some(key), 5),
            ),
            (&[0x01, 0x03], head(false, Op::Text, None, 3)),
            (&[0x80, 0x02], head(true, Op::Continue, None, 2)),
            (&[0x89, 0x05], head(true, Op::Ping, None, 5)),
            (&[0x82, 0x7e, 0x01, 0x00], head(true, Op::Binary, None, 256)),
            (
                &[0x82, 0x7f, 0, 0, 0, 0, 0, 1, 0, 0],
                head(true, Op::Binary, None, 65536),
            ),
        ];
        for (bytes, expected) in frames {
            assert_eq!(parse(bytes), Ok(Some((expected, bytes.len()))));
            assert_eq!(expected.to_bytes(), bytes);
            for cut in 0..bytes.len() {
                assert_eq!(parse(&bytes[..cut]), Ok(None), "{bytes:?} {cut}");
            }
        }
    }

    #[test]
    fn hostile_heads_are_refused() {
        let hostile: [(&str, &[u8]); 8] = [
            ("a reserved bit", &[0xc1, 0x00]),
            ("a reserved kind", &[0x83, 0x00]),
            ("a reserved control kind", &[0x8b, 0x00]),
            ("a ping in parts", &[0x09, 0x00]),
            ("a long ping", &[0x89, 0x7e, 0x00, 0x7e]),
            ("125 written too long", &[0x82, 0x7e, 0x00, 0x7d]),
            (
                "65535 written too long",
                &[0x82, 0x7f, 0, 0, 0, 0, 0, 0, 0xff, 0xff],
            ),
            ("the top bit", &[0x82, 0x7f, 0xff, 0, 0, 0, 0, 0, 0, 0]),
        ];
        for (what, bytes) in hostile {
            assert!(parse(bytes).is_err(), "{what}");
        }
    }

    #[test]
    fn the_mask_works_from_any_offset() {
        let key = [0x37, 0xfa, 0x21, 0x3d];
        let mut hello = [0x7f, 0x9f, 0x4d, 0x51, 0x58];
        mask(&mut hello, key, 0);
        assert_eq!(&hello, b"Hello");

        let plain: Vec<u8> = (0..100).collect();
        let mut whole = plain.clone();
        mask(&mut whole, key, 0);
        for cut in 0..20 {
            let mut parts = plain.clone();
            let (one, two) = parts.split_at_mut(cut);
            mask(one, key, 0);
            mask(two, key, cut as u64);
            assert_eq!(parts, whole, "{cut}");
        }
    }

    #[test]
    fn a_close_never_carries_what_is_not_sent() {
        assert_eq!(close_payload(1000, "bye"), b"\x03\xe8bye");
        for code in [0, 999, 1004, 1005, 1006, 1015, 2000, 5000] {
            assert!(close_payload(code, "x").is_empty(), "{code}");
        }
        let long = close_payload(1000, &"ü".repeat(100));
        assert_eq!(long.len(), 124);
        assert!(std::str::from_utf8(&long[2..]).is_ok());
    }
}
