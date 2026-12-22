//! The file a writer has open.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bh_media::{StartPoint, StreamConfig, UtcMicros};
use bh_mp4::{
    ENTRY_BOX_BYTES, Entry, FragmentWriter, GapReason, Marks, Sample, SegmentHead, write_header,
    write_index,
};

use crate::disk;
use crate::error::ArchiveError;
use crate::motion::motion_of;
use crate::place::{Place, StreamKey};
use crate::segment::{Live, Segment, index_hash, sha256};
use crate::storage::{Storage, note};

/// What is collected goes to the file at this size or age, whichever is first.
const WRITE_BYTES: usize = 2 * 1024 * 1024;
const WRITE_AFTER: Duration = Duration::from_secs(8);
/// What was given to the system is on the disk itself after this. Together with a fragment of 2 s
/// a power cut costs about 20 s.
const SYNC_AFTER: Duration = Duration::from_secs(10);
/// Segments that begin in the same millisecond.
const MAX_NUMBER: u16 = 100;

/// What stands in the entry beside the frames.
pub(crate) struct About {
    pub start_point: StartPoint,
    pub loss: bool,
    pub marks: Marks,
    pub gap_before: Option<GapReason>,
}

pub(crate) struct OpenFile {
    storage: Arc<Storage>,
    stream: StreamKey,
    live: Arc<Live>,
    path: PathBuf,
    file: File,
    fragments: FragmentWriter,
    /// Bytes for the file and the entries of the fragments in them.
    pending: Vec<u8>,
    entries: Vec<Entry>,
    pending_since: Option<Instant>,
    written: u64,
    unsynced_since: Option<Instant>,
    count: usize,
}

impl OpenFile {
    pub fn create(
        storage: Arc<Storage>,
        stream: StreamKey,
        config: &StreamConfig,
        head: &SegmentHead,
        now: Instant,
    ) -> Result<Self, ArchiveError> {
        let pending = write_header(config, head)?;
        let first = Place {
            start: head.start,
            number: 0,
        };
        let day = stream.folder(storage.root()).join(first.date());
        let (live, path, file) = {
            let _held = storage.hold_folders();
            std::fs::create_dir_all(&day).map_err(ArchiveError::disk(&day))?;
            let (place, path, file) = (0..MAX_NUMBER)
                .find_map(|number| {
                    let place = Place { number, ..first };
                    let path = place.path(storage.root(), &stream);
                    match OpenOptions::new().write(true).create_new(true).open(&path) {
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => None,
                        opened => Some(opened.map(|file| (place, path, file))),
                    }
                })
                .unwrap_or_else(|| Err(io::ErrorKind::AlreadyExists.into()))
                .map_err(ArchiveError::disk(&day))?;
            let live = Arc::new(Live::new(place));
            storage.catalogue.begin(&stream, &live);
            (live, path, file)
        };
        let open = Self {
            storage,
            stream,
            live,
            path,
            file,
            fragments: FragmentWriter::new(head.start),
            pending,
            entries: Vec::new(),
            pending_since: Some(now),
            written: 0,
            unsynced_since: None,
            count: 0,
        };
        for folder in [Some(day.as_path()), day.parent()].into_iter().flatten() {
            if let Err(error) = disk::sync_folder(folder) {
                open.give_up();
                return Err(ArchiveError::disk(folder)(error));
            }
        }
        Ok(open)
    }

    pub fn start(&self) -> UtcMicros {
        self.live.place.start
    }

    pub fn size(&self) -> u64 {
        self.written.saturating_add(count(self.pending.len()))
    }

    pub fn fragments(&self) -> usize {
        self.count
    }

    pub fn add(
        &mut self,
        samples: &[Sample<'_>],
        end: UtcMicros,
        about: About,
        now: Instant,
    ) -> Result<(), ArchiveError> {
        let fragment = self.fragments.write(samples, end)?;
        let entry = Entry {
            start: fragment.start,
            duration_micros: fragment.duration_micros,
            offset: self.size().saturating_add(count(ENTRY_BOX_BYTES)),
            length: u32::try_from(fragment.bytes.len()).unwrap_or(u32::MAX),
            first_picture_end: fragment.first_picture_end,
            first_shown_after: fragment.first_shown_after,
            frames: fragment.frames,
            start_point: about.start_point,
            loss: about.loss,
            marks: about.marks,
            gap_before: about.gap_before,
            hash: sha256(&fragment.bytes),
        };
        self.pending.extend(entry.to_box());
        self.pending.extend(fragment.bytes);
        self.entries.push(entry);
        self.pending_since.get_or_insert(now);
        self.count = self.count.saturating_add(1);
        if self.pending.len() >= WRITE_BYTES {
            self.write_out(now)?;
        }
        Ok(())
    }

    /// Does what is due by the time.
    pub fn care(&mut self, now: Instant) -> Result<(), ArchiveError> {
        let is_due = |since: Option<Instant>, after| {
            since.is_some_and(|since| now.saturating_duration_since(since) >= after)
        };
        if is_due(self.pending_since, WRITE_AFTER) {
            self.write_out(now)?;
        }
        if is_due(self.unsynced_since, SYNC_AFTER) {
            self.file
                .sync_data()
                .map_err(ArchiveError::disk(&self.path))?;
            self.unsynced_since = None;
        }
        Ok(())
    }

    fn write_out(&mut self, now: Instant) -> Result<(), ArchiveError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        self.file
            .write_all(&self.pending)
            .map_err(ArchiveError::disk(&self.path))?;
        let length = count(self.pending.len());
        self.written = self.written.saturating_add(length);
        self.pending.clear();
        self.pending_since = None;
        self.unsynced_since.get_or_insert(now);
        self.live.entries().append(&mut self.entries);
        self.storage.catalogue.grew(length);
        Ok(())
    }

    /// Writes the index. On an error the file stays as after a crash, and the next load repairs it.
    pub fn close(mut self, ended: Option<GapReason>, now: Instant) -> Result<(), ArchiveError> {
        match self.finish(ended, now) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.give_up();
                Err(error)
            }
        }
    }

    fn finish(&mut self, ended: Option<GapReason>, now: Instant) -> Result<(), ArchiveError> {
        self.write_out(now)?;
        let index_at = self.written;
        let entries = self.live.entries().clone();
        self.pending = write_index(&entries, ended, &index_hash(&entries))?;
        self.write_out(now)?;
        self.file
            .sync_all()
            .map_err(ArchiveError::disk(&self.path))?;
        let segment = Arc::new(Segment::of_entries(
            self.live.place,
            &entries,
            ended,
            index_at,
            self.written,
        ));
        let _ = self.live.closed.set(segment.clone());
        let _held = self.storage.hold_folders();
        if let Some(folder) = self.path.parent() {
            note(folder, &segment, &motion_of(&entries));
        }
        self.storage.catalogue.close(&self.stream, &segment);
        Ok(())
    }

    /// Leaves the file as it is and out of the catalogue. One without any video goes at once.
    pub fn give_up(self) {
        self.storage
            .catalogue
            .give_up(&self.stream, self.live.place, self.written);
        if self.live.entries().is_empty() {
            drop(self.file);
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn count(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}
