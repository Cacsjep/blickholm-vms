//! The last box of a closed segment: all its entries, why the recording ended there, and a hash.
//! Its own length stands once more in the last bytes of the file, so it is found from the end.

use crate::bytes::{Cursor, put_own, put_u32};
use crate::entry::{ENTRY_BYTES, Entry, GapReason};
use crate::error::Mp4Error;

/// Entries of one segment: over 20 minutes in which every picture is a start point.
pub const MAX_ENTRIES: usize = 50_000;
/// The last bytes of the file, which [`index_length`] reads.
pub const INDEX_TAIL_BYTES: usize = 8;

const NAME: &[u8; 16] = b"BlickholmSegIndx";
const FORM: u8 = 1;
const END: &[u8; 4] = b"bhix";
/// The box without its entries: box and name, form, reason, count, hash, tail.
const FIXED_BYTES: usize = 24 + 2 + 4 + 32 + INDEX_TAIL_BYTES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub entries: Vec<Entry>,
    /// Why nothing follows; `None`: the next segment goes on without a gap.
    pub ended: Option<GapReason>,
    /// SHA-256 over the bytes of all entries, compared by the caller.
    pub hash: [u8; 32],
}

/// `hash` is that over [`Entry::to_bytes`] of all entries in their order.
pub fn write_index(
    entries: &[Entry],
    ended: Option<GapReason>,
    hash: &[u8; 32],
) -> Result<Vec<u8>, Mp4Error> {
    let count = u32::try_from(entries.len()).map_err(|_| Mp4Error::TooLarge)?;
    if entries.len() > MAX_ENTRIES {
        return Err(Mp4Error::TooLarge);
    }
    let whole = FIXED_BYTES + ENTRY_BYTES * entries.len();
    let mut out = Vec::with_capacity(whole);
    put_own(&mut out, NAME, |out| {
        out.push(FORM);
        out.push(GapReason::to_byte(ended));
        put_u32(out, count);
        for entry in entries {
            out.extend(entry.to_bytes());
        }
        out.extend(hash);
        put_u32(out, u32::try_from(whole).unwrap_or(u32::MAX));
        out.extend(END);
    });
    Ok(out)
}

/// The length of the index by the last bytes of a file; `None` when the file has none.
pub fn index_length(tail: &[u8; INDEX_TAIL_BYTES]) -> Option<usize> {
    let mut cursor = Cursor::new(tail);
    let length = usize::try_from(cursor.u32().ok()?).ok()?;
    let most = FIXED_BYTES + ENTRY_BYTES * MAX_ENTRIES;
    let is_ours = &cursor.array().ok()? == END && (FIXED_BYTES..=most).contains(&length);
    is_ours.then_some(length)
}

/// Reads an index that stands at `at` in its file. The entries lie before it and one behind the
/// other.
pub fn read_index(bytes: &[u8], at: u64) -> Result<Index, Mp4Error> {
    let mut whole = Cursor::new(bytes);
    let mut cursor = Cursor::new(whole.expect_own(NAME)?);
    if cursor.u8()? != FORM {
        return Err(Mp4Error::NotOurs);
    }
    let ended = GapReason::from_byte(cursor.u8()?)?;
    let count = usize::try_from(cursor.u32()?).map_err(|_| Mp4Error::TooLarge)?;
    if count > MAX_ENTRIES
        || cursor.left() != count * ENTRY_BYTES + 32 + INDEX_TAIL_BYTES
        || !whole.is_empty()
    {
        return Err(Mp4Error::Broken("index"));
    }
    let mut entries = Vec::with_capacity(count);
    let mut free_from = 0;
    for _ in 0..count {
        let entry = Entry::read(&cursor.array()?)?;
        if entry.offset < free_from {
            return Err(Mp4Error::Broken("index"));
        }
        free_from = entry.end_offset();
        entries.push(entry);
    }
    if free_from > at {
        return Err(Mp4Error::Broken("index"));
    }
    Ok(Index {
        entries,
        ended,
        hash: cursor.array()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::example;

    fn entries() -> Vec<Entry> {
        vec![example(1_000), example(6_120), example(11_240)]
    }

    #[test]
    fn an_index_is_found_from_the_end_and_comes_back() {
        for (entries, ended) in [(entries(), Some(GapReason::StreamLost)), (vec![], None)] {
            let written = write_index(&entries, ended, &[9; 32]).unwrap();
            let tail = written.last_chunk().unwrap();
            assert_eq!(index_length(tail), Some(written.len()));
            let index = read_index(&written, 16_240).unwrap();
            assert_eq!(index.entries, entries);
            assert_eq!((index.ended, index.hash), (ended, [9; 32]));
        }
    }

    #[test]
    fn entries_lie_one_behind_the_other_and_before_the_index() {
        let hash = [0; 32];
        let good = write_index(&entries(), None, &hash).unwrap();
        assert!(read_index(&good, 16_239).is_err());
        let over = [example(1_000), example(5_999)];
        assert!(read_index(&write_index(&over, None, &hash).unwrap(), 1 << 40).is_err());
    }

    #[test]
    fn hostile_bytes_are_refused_without_a_panic() {
        let good = write_index(&entries(), None, &[0; 32]).unwrap();
        for end in 0..good.len() {
            assert!(read_index(&good[..end], 1 << 40).is_err(), "{end}");
        }
        for at in 0..good.len() {
            for value in [1, 0x7f, 0xff] {
                let mut bytes = good.clone();
                bytes[at] = value;
                let _ = read_index(&bytes, 1 << 40);
            }
        }
        for tail in [*b"\0\0\0\0bhix", *b"\xff\xff\xff\xffbhix", [0; 8]] {
            assert_eq!(index_length(&tail), None);
        }
    }
}
