//! What is known of a segment: of a closed one a few numbers, of the one being written its entries.

use std::fs::File;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use bh_media::{StreamConfig, UtcMicros};
use bh_mp4::{Entry, GapReason, MAX_HEADER_BYTES, Mp4Error, SegmentHead, read_header, read_index};
use ring::digest::{Context, SHA256, digest};

use crate::disk;
use crate::error::ArchiveError;
use crate::place::Place;

/// A segment ends when a pause begins that would be one more than this.
pub(crate) const MAX_GAPS: usize = 64;

/// A time in which nothing was recorded, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub from: UtcMicros,
    pub to: UtcMicros,
    pub reason: GapReason,
}

/// A closed segment, as `day.idx` has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Segment {
    pub place: Place,
    pub end: UtcMicros,
    pub size: u64,
    /// Where its index begins.
    pub index_at: u64,
    /// The longest a rule named.
    pub days: Option<u16>,
    /// Some of it is kept as long as the storage says.
    pub storage_days: bool,
    /// Why nothing follows; `None`: the next one goes on.
    pub ended: Option<GapReason>,
    pub gaps: Box<[Gap]>,
}

impl Segment {
    pub fn of_entries(
        place: Place,
        entries: &[Entry],
        ended: Option<GapReason>,
        index_at: u64,
        size: u64,
    ) -> Self {
        let mut end = place.start;
        let mut gaps = Vec::new();
        for entry in entries {
            if let Some(reason) = entry.gap_before
                && entry.start > end
                && gaps.len() < MAX_GAPS
            {
                gaps.push(Gap {
                    from: end,
                    to: entry.start,
                    reason,
                });
            }
            end = end.max(UtcMicros::new(entry.end()).unwrap_or(entry.start));
        }
        Self {
            place,
            end,
            size,
            index_at,
            days: entries.iter().filter_map(|entry| entry.marks.days).max(),
            storage_days: entries.iter().any(|entry| entry.marks.days.is_none()),
            ended,
            gaps: gaps.into(),
        }
    }
}

/// The segment a writer has open. Readers see an entry once its fragment is in the file.
#[derive(Debug)]
pub(crate) struct Live {
    pub place: Place,
    entries: Mutex<Vec<Entry>>,
    /// Set at its end, so a reader that began before it still holds the closed segment.
    pub closed: OnceLock<Arc<Segment>>,
}

impl Live {
    pub fn new(place: Place) -> Self {
        Self {
            place,
            entries: Mutex::new(Vec::new()),
            closed: OnceLock::new(),
        }
    }

    pub fn entries(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A segment of the catalogue. Whoever holds one keeps it from being deleted.
#[derive(Debug, Clone)]
pub(crate) enum Source {
    Closed(Arc<Segment>),
    Live(Arc<Live>),
}

impl Source {
    pub fn place(&self) -> Place {
        match self {
            Self::Closed(segment) => segment.place,
            Self::Live(live) => live.place,
        }
    }

    pub fn end(&self) -> UtcMicros {
        match self {
            Self::Closed(segment) => segment.end,
            Self::Live(live) => live
                .entries()
                .last()
                .and_then(|entry| UtcMicros::new(entry.end()).ok())
                .unwrap_or(live.place.start),
        }
    }

    pub fn ended(&self) -> Option<GapReason> {
        match self {
            Self::Closed(segment) => segment.ended,
            Self::Live(live) => live.closed.get().and_then(|segment| segment.ended),
        }
    }

    pub fn gaps(&self) -> Box<[Gap]> {
        match self {
            Self::Closed(segment) => segment.gaps.clone(),
            Self::Live(live) => Segment::of_entries(live.place, &live.entries(), None, 0, 0).gaps,
        }
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    digest(&SHA256, bytes)
        .as_ref()
        .try_into()
        .unwrap_or_default()
}

/// The hash an index carries.
pub(crate) fn index_hash(entries: &[Entry]) -> [u8; 32] {
    let mut context = Context::new(&SHA256);
    for entry in entries {
        context.update(&entry.to_bytes());
    }
    context.finish().as_ref().try_into().unwrap_or_default()
}

/// The front of a file, and how long it is.
pub(crate) fn file_header(
    file: &File,
    path: &Path,
) -> Result<(StreamConfig, SegmentHead, u64), ArchiveError> {
    let size = file.metadata().map_err(ArchiveError::disk(path))?.len();
    let length = usize::try_from(size)
        .unwrap_or(usize::MAX)
        .min(MAX_HEADER_BYTES);
    let bytes = disk::read_part(file, 0, length).map_err(ArchiveError::disk(path))?;
    let (config, head, length) = read_header(&bytes).map_err(ArchiveError::damaged(path))?;
    Ok((config, head, u64::try_from(length).unwrap_or(u64::MAX)))
}

/// More than the index of a segment with the most entries has.
const MAX_INDEX_BYTES: u64 = 8 * 1024 * 1024;

/// The entries of a closed segment and why it ended, from the index between `at` and the end of
/// the file at `size`.
pub(crate) fn file_index(
    file: &File,
    path: &Path,
    at: u64,
    size: u64,
) -> Result<(Vec<Entry>, Option<GapReason>), ArchiveError> {
    let broken = || ArchiveError::damaged(path)(Mp4Error::Broken("index"));
    let length = size
        .checked_sub(at)
        .filter(|length| *length <= MAX_INDEX_BYTES)
        .and_then(|length| usize::try_from(length).ok())
        .ok_or_else(broken)?;
    let bytes = disk::read_part(file, at, length).map_err(ArchiveError::disk(path))?;
    let index = read_index(&bytes, at).map_err(ArchiveError::damaged(path))?;
    if index.hash != index_hash(&index.entries) {
        return Err(broken());
    }
    Ok((index.entries, index.ended))
}
