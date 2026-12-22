//! Boxes: how they are written, and how they are read with every length checked.

use crate::error::Mp4Error;

/// Writes a box and fills in its length afterwards. Nothing here is written over 4 GB, see the
/// limits of each part.
pub(crate) fn put_box(out: &mut Vec<u8>, kind: &[u8; 4], fill: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    out.extend([0; 4]);
    out.extend(kind);
    fill(out);
    let length = u32::try_from(out.len() - at).unwrap_or(u32::MAX);
    if let Some(place) = out.get_mut(at..).and_then(|part| part.first_chunk_mut()) {
        *place = length.to_be_bytes();
    }
}

/// A box with version and flags before its content.
pub(crate) fn put_full(
    out: &mut Vec<u8>,
    kind: &[u8; 4],
    version_and_flags: u32,
    fill: impl FnOnce(&mut Vec<u8>),
) {
    put_box(out, kind, |out| {
        put_u32(out, version_and_flags);
        fill(out);
    });
}

/// A box of ours.
pub(crate) fn put_own(out: &mut Vec<u8>, name: &[u8; 16], fill: impl FnOnce(&mut Vec<u8>)) {
    put_box(out, b"uuid", |out| {
        out.extend(name);
        fill(out);
    });
}

pub(crate) fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_be_bytes());
}

pub(crate) fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_be_bytes());
}

pub(crate) fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend(value.to_be_bytes());
}

/// Reads from the front.
pub(crate) struct Cursor<'a> {
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    pub fn left(&self) -> usize {
        self.rest.len()
    }

    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], Mp4Error> {
        let (field, behind) = self.rest.split_first_chunk().ok_or(Mp4Error::Cut)?;
        self.rest = behind;
        Ok(*field)
    }

    pub fn slice(&mut self, length: usize) -> Result<&'a [u8], Mp4Error> {
        let (part, behind) = self.rest.split_at_checked(length).ok_or(Mp4Error::Cut)?;
        self.rest = behind;
        Ok(part)
    }

    pub fn u8(&mut self) -> Result<u8, Mp4Error> {
        self.array().map(u8::from_be_bytes)
    }

    pub fn u16(&mut self) -> Result<u16, Mp4Error> {
        self.array().map(u16::from_be_bytes)
    }

    pub fn u32(&mut self) -> Result<u32, Mp4Error> {
        self.array().map(u32::from_be_bytes)
    }

    pub fn u64(&mut self) -> Result<u64, Mp4Error> {
        self.array().map(u64::from_be_bytes)
    }

    pub fn i64(&mut self) -> Result<i64, Mp4Error> {
        self.array().map(i64::from_be_bytes)
    }

    /// Kind and content of the next box. The forms for a length over 4 GB and for "to the end
    /// of the file" are never written by us and are refused.
    pub fn next_box(&mut self) -> Result<([u8; 4], &'a [u8]), Mp4Error> {
        let length = usize::try_from(self.u32()?).map_err(|_| Mp4Error::TooLarge)?;
        let kind = self.array()?;
        let content = length.checked_sub(8).ok_or(Mp4Error::Broken("box"))?;
        Ok((kind, self.slice(content)?))
    }

    /// The next box, which has to be of this kind.
    pub fn expect_box(&mut self, kind: &[u8; 4]) -> Result<&'a [u8], Mp4Error> {
        let (found, content) = self.next_box()?;
        if &found == kind {
            Ok(content)
        } else {
            Err(Mp4Error::NotOurs)
        }
    }

    /// The content of the next box, which has to be the one of ours with this name.
    pub fn expect_own(&mut self, name: &[u8; 16]) -> Result<&'a [u8], Mp4Error> {
        self.expect_box(b"uuid")?
            .strip_prefix(name)
            .ok_or(Mp4Error::NotOurs)
    }
}

/// The first box of this kind among the boxes in `bytes`.
pub(crate) fn find<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Result<&'a [u8], Mp4Error> {
    let mut cursor = Cursor::new(bytes);
    while !cursor.is_empty() {
        let (found, content) = cursor.next_box()?;
        if &found == kind {
            return Ok(content);
        }
    }
    Err(Mp4Error::Broken("boxes"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_lie_in_each_other_and_come_back() {
        let mut out = vec![9];
        put_box(&mut out, b"moov", |out| {
            put_full(out, b"mvhd", 7, |out| put_u16(out, 5));
            put_own(out, b"BlickholmSegHead", |out| out.push(1));
        });
        let moov = find(&out[1..], b"moov").unwrap();
        assert_eq!(find(moov, b"mvhd").unwrap(), [0, 0, 0, 7, 0, 5]);
        assert_eq!(find(moov, b"trak"), Err(Mp4Error::Broken("boxes")));
        let mut cursor = Cursor::new(moov);
        cursor.next_box().unwrap();
        assert_eq!(cursor.expect_own(b"BlickholmSegHead").unwrap(), [1]);
        assert!(cursor.is_empty());
    }

    #[test]
    fn a_length_that_cannot_be_is_refused() {
        for bytes in [
            &[0, 0, 0, 7, b'm', b'o', b'o', b'v'][..],
            &[0, 0, 0, 0, b'm', b'o', b'o', b'v'],
            &[0, 0, 0, 9, b'm', b'o', b'o', b'v'],
            &[255, 255, 255, 255, b'm', b'o', b'o', b'v'],
            &[0, 0, 0, 8, b'm'],
            &[0, 0],
        ] {
            assert!(Cursor::new(bytes).next_box().is_err(), "{bytes:?}");
        }
    }
}
