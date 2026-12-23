//! Fragmented MP4 over bytes, the form recordings have on the disk: the header of a segment, its
//! fragments, an entry before each of them, and the index at its end. It may use `bh-media` and
//! the standard library, and no I/O, clock or cryptography: hashes are given in and compared
//! outside.
//!
//! A segment is `ftyp`, `moov` and a box of ours with the time of its start; then for each
//! fragment a box of ours with its [`Entry`], `moof` and `mdat`; at the end the index, which
//! holds all entries once more. It has one stream: video, sound or metadata. Our boxes are of the kind `uuid`, which players skip. Times in the
//! file are microseconds since the start of the segment. Because the entry stands before its
//! fragment, a file without an index is read from front to back, and so repaired.

mod bits;
mod bytes;
mod decoder;
mod entry;
mod error;
mod fragment;
mod header;
mod index;
#[cfg(test)]
mod testing;
mod track;

pub use decoder::decoder_config;
pub use entry::{ENTRY_BOX_BYTES, ENTRY_BYTES, Entry, GapReason, Marks};
pub use error::Mp4Error;
pub use fragment::{
    Fragment, FragmentWriter, MAX_FRAGMENT_BYTES, MAX_FRAMES, Placed, Sample, free_header,
    read_fragment,
};
pub use header::{MAX_HEADER_BYTES, SegmentHead, read_header, write_header};
pub use index::{INDEX_TAIL_BYTES, Index, MAX_ENTRIES, index_length, read_index, write_index};
