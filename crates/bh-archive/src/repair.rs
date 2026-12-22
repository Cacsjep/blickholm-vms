//! Gives a file that was open at a crash its end: the entry before each fragment says where the
//! next one begins, the hashes of the last minute say what reached the disk.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

use bh_mp4::{
    ENTRY_BOX_BYTES, Entry, GapReason, INDEX_TAIL_BYTES, MAX_ENTRIES, Mp4Error, free_header,
    index_length, write_index,
};

use crate::disk::read_part;
use crate::error::ArchiveError;
use crate::motion::{Motion, motion_of};
use crate::place::Place;
use crate::segment::{Segment, file_header, file_index, index_hash, sha256};

/// Video this far before the last entry was flushed to the disk long ago.
const CHECKED: i64 = 60_000_000;

pub(crate) enum Repaired {
    Segment(Segment, Vec<Motion>),
    /// There was no video in the file, or no file.
    Nothing,
}

/// `name` and `date` are where the file was found. A file that says something else is not ours.
pub(crate) fn repair(path: &Path, name: &str, date: &str) -> Result<Repaired, ArchiveError> {
    let mut file = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Repaired::Nothing),
        Err(error) => return Err(ArchiveError::disk(path)(error)),
    };
    let size = file.metadata().map_err(ArchiveError::disk(path))?.len();
    let (head, first) = match file_header(&file, path) {
        Ok((_, head, first)) => (head, first),
        Err(_) if is_blank(&file, size) => return remove(file, path),
        Err(error) => return Err(error),
    };
    let place = Place::of_file(name, head.start)
        .filter(|place| place.date() == date)
        .ok_or_else(|| ArchiveError::damaged(path)(Mp4Error::NotOurs))?;

    if let Some(at) = index_place(&file, size)
        && let Ok((entries, ended)) = file_index(&file, path, at, size)
    {
        let segment = Segment::of_entries(place, &entries, ended, at, size);
        return Ok(Repaired::Segment(segment, motion_of(&entries)));
    }

    let found = walk(&file, first, size);
    let good = check(&mut file, path, found)?;
    let Some(end) = good.last().map(Entry::end_offset) else {
        return remove(file, path);
    };
    let ended = Some(GapReason::ServerStopped);
    let index = write_index(&good, ended, &index_hash(&good))?;
    file.set_len(end)
        .and_then(|()| file.seek(SeekFrom::Start(end)))
        .and_then(|_| file.write_all(&index))
        .and_then(|()| file.sync_all())
        .map_err(ArchiveError::disk(path))?;
    let size = end.saturating_add(u64::try_from(index.len()).unwrap_or(u64::MAX));
    bh_log::info!(
        "{} was repaired: {size} bytes, {} parts.",
        path.display(),
        good.len()
    );
    let segment = Segment::of_entries(place, &good, ended, end, size);
    Ok(Repaired::Segment(segment, motion_of(&good)))
}

/// A power cut can leave a file with a length but without its bytes.
fn is_blank(file: &File, size: u64) -> bool {
    let length = usize::try_from(size.min(4096)).unwrap_or_default();
    read_part(file, 0, length).is_ok_and(|bytes| bytes.iter().all(|byte| *byte == 0))
}

fn remove(file: File, path: &Path) -> Result<Repaired, ArchiveError> {
    drop(file);
    fs::remove_file(path).map_err(ArchiveError::disk(path))?;
    Ok(Repaired::Nothing)
}

fn index_place(file: &File, size: u64) -> Option<u64> {
    let tail_at = size.checked_sub(u64::try_from(INDEX_TAIL_BYTES).ok()?)?;
    let tail = read_part(file, tail_at, INDEX_TAIL_BYTES).ok()?;
    let length = index_length(tail.as_array()?)?;
    size.checked_sub(u64::try_from(length).ok()?)
}

/// The entries of the fragments that lie whole in the file, from the front on.
fn walk(file: &File, first: u64, size: u64) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut at = first;
    while entries.len() < MAX_ENTRIES
        && let Ok(bytes) = read_part(file, at, ENTRY_BOX_BYTES)
        && let Ok(entry) = Entry::from_box(&bytes, at)
        && entry.end_offset() <= size
    {
        at = entry.end_offset();
        entries.push(entry);
    }
    entries
}

/// Leaves out the fragments that do not have their hash, and covers those before a good one, so
/// that players pass over them.
fn check(file: &mut File, path: &Path, found: Vec<Entry>) -> Result<Vec<Entry>, ArchiveError> {
    let from = found
        .last()
        .map_or(0, |last| last.start.get().saturating_sub(CHECKED));
    let mut good: Vec<Entry> = Vec::with_capacity(found.len());
    let mut bad: Vec<Entry> = Vec::new();
    for mut entry in found {
        if entry.start.get() >= from && !is_whole(file, &entry) {
            bad.push(entry);
            continue;
        }
        for damaged in bad.drain(..) {
            file.seek(SeekFrom::Start(damaged.offset))
                .and_then(|_| file.write_all(&free_header(damaged.length)))
                .map_err(ArchiveError::disk(path))?;
            entry.gap_before = Some(GapReason::Damaged);
        }
        good.push(entry);
    }
    Ok(good)
}

fn is_whole(file: &File, entry: &Entry) -> bool {
    usize::try_from(entry.length)
        .ok()
        .and_then(|length| read_part(file, entry.offset, length).ok())
        .is_some_and(|bytes| sha256(&bytes) == entry.hash)
}

#[cfg(test)]
mod tests;
