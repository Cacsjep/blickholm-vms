//! Deletes what is over its days, over the size of the storage, or in the way of the free reserve.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::sync::Arc;

use bh_media::UtcMicros;

use crate::catalogue::{MAX_SEGMENTS, Want};
use crate::day;
use crate::disk::Space;
use crate::error::ArchiveError;
use crate::place::StreamKey;
use crate::segment::Segment;
use crate::storage::{Storage, recordings};

/// Files deleted by one call, so that the disk has time for the recording.
const MOST: usize = 50;
const DAY: i64 = 86_400_000_000;
const LARGEST_RESERVE: u64 = 50 * 1024 * 1024 * 1024;

/// How long and how much a storage keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keep {
    /// For what no rule named days for.
    pub days: u16,
    /// Bytes of recordings; `None`: as much as the disk holds.
    pub limit: Option<u64>,
    /// Bytes of the disk that stay free; `None`: 5 percent or 50 GB, the smaller.
    pub reserve: Option<u64>,
}

/// A time that is never deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    pub stream: StreamKey,
    pub from: UtcMicros,
    pub to: UtcMicros,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kept {
    pub deleted: u32,
    pub bytes: u64,
    /// How many of them went before their days were over, because there was no room.
    pub early: u32,
    /// There is more to delete: call again soon.
    pub more: bool,
    /// Room is missing and nothing may be deleted: all that is left is locked, being played or
    /// being recorded.
    pub stuck: bool,
}

impl Storage {
    /// Deletes whole segments, the oldest first, at most 50 in a call and with each the sound and
    /// metadata of its time. Those have no days of their own as long as there is video beside them. Call it once a minute, and
    /// after a few seconds when there is more. A segment that a reader has open stays.
    pub fn keep(
        &self,
        keep: &Keep,
        locked: &[Locked],
        now: UtcMicros,
    ) -> Result<Kept, ArchiveError> {
        let space = self.space()?;
        self.keep_with(keep, locked, now, space)
    }

    fn keep_with(
        &self,
        keep: &Keep,
        locked: &[Locked],
        now: UtcMicros,
        space: Space,
    ) -> Result<Kept, ArchiveError> {
        let is_locked = |stream: &StreamKey, segment: &Segment| {
            locked.iter().any(|lock| {
                lock.stream == *stream && lock.from < segment.end && segment.place.start < lock.to
            })
        };
        let over = self.catalogue.take_oldest(MOST, |stream, segment| {
            if is_over(segment, keep.days, now) && !is_locked(stream, segment) {
                Want::Take
            } else {
                Want::Skip
            }
        });
        let mut kept = Kept::default();
        self.delete(&over, &mut kept);
        self.delete(&self.catalogue.take_parts(&over), &mut kept);

        let reserve = keep
            .reserve
            .unwrap_or_else(|| (space.total / 20).min(LARGEST_RESERVE));
        let free = space.free.saturating_add(kept.bytes);
        let mut bytes = reserve.saturating_sub(free).max(
            keep.limit
                .map_or(0, |limit| self.bytes().saturating_sub(limit)),
        );
        let mut files = self.catalogue.segments().saturating_sub(MAX_SEGMENTS);
        let room = MOST.saturating_sub(over.len());
        let mut early = Vec::new();
        if bytes > 0 || files > 0 {
            early = self.catalogue.take_oldest(room, |stream, segment| {
                if bytes == 0 && files == 0 {
                    return Want::Stop;
                }
                if is_locked(stream, segment) {
                    return Want::Skip;
                }
                bytes = bytes.saturating_sub(segment.size);
                files = files.saturating_sub(1);
                Want::Take
            });
        }
        let before = kept.deleted;
        self.delete(&early, &mut kept);
        self.delete(&self.catalogue.take_parts(&early), &mut kept);
        kept.early = kept.deleted.saturating_sub(before);
        let is_short = bytes > 0 || files > 0;
        kept.more = over.len() + early.len() >= MOST;
        kept.stuck = is_short && !kept.more;
        Ok(kept)
    }

    fn delete(&self, taken: &[(StreamKey, Arc<Segment>)], kept: &mut Kept) {
        let mut days = BTreeSet::new();
        for (stream, segment) in taken {
            let path = segment.place.path(self.root(), stream);
            match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    bh_log::error!("{}", ArchiveError::disk(&path)(error));
                    // It is still there, so it is tried again.
                    self.catalogue.add(stream, segment.clone());
                }
                _ => {
                    kept.deleted = kept.deleted.saturating_add(1);
                    kept.bytes = kept.bytes.saturating_add(segment.size);
                    days.insert((stream, segment.place.date()));
                }
            }
        }
        for (stream, day) in days {
            self.tidy(stream, &day);
        }
    }

    /// Takes away the folder of a day without recordings. A writer makes it again when it needs it.
    fn tidy(&self, stream: &StreamKey, day: &str) {
        let _held = self.hold_folders();
        let folder = stream.folder(self.root()).join(day);
        if recordings(&folder).is_ok_and(|names| names.is_empty()) {
            let _ = fs::remove_file(folder.join(day::FILE));
            let _ = fs::remove_dir(&folder);
        }
    }
}

/// Whether the longest time anybody wanted it for is over.
fn is_over(segment: &Segment, days: u16, now: UtcMicros) -> bool {
    let named = segment.days.unwrap_or(0);
    let days = if segment.storage_days {
        named.max(days)
    } else {
        named
    };
    now.get().saturating_sub(segment.end.get()) > i64::from(days) * DAY
}

#[cfg(test)]
mod tests;
