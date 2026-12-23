//! One storage: a folder on a disk with the recordings of any number of streams.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bh_media::UtcMicros;

use crate::catalogue::{Catalogue, MAX_SEGMENTS};
use crate::day;
use crate::disk::{self, Space};
use crate::error::ArchiveError;
use crate::motion::{Motion, motion};
use crate::place::{StreamKey, is_date};
use crate::reader::Reader;
use crate::repair::{Repaired, repair};
use crate::segment::Segment;
use crate::timeline::{Span, timeline};
use crate::writer::Writer;

pub struct Storage {
    root: PathBuf,
    pub(crate) catalogue: Catalogue,
    /// Held while files of a day appear or go, so that no one sees half of it.
    folders: Mutex<()>,
}

/// What [`Storage::load`] found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Loaded {
    /// Files without an end, as after a power cut, that have one now.
    pub repaired: u32,
    /// Files that hold no recording of ours. They stay where they are.
    pub refused: u32,
    /// Days that are on the disk but not in the catalogue, which is full.
    pub left_out: u32,
}

struct Day {
    date: String,
    stream: StreamKey,
    folder: PathBuf,
}

impl Storage {
    /// Makes the folder if it is missing. The catalogue is empty until [`Storage::load`] ran;
    /// recording may begin before.
    pub fn open(root: &Path) -> Result<Arc<Self>, ArchiveError> {
        fs::create_dir_all(root).map_err(ArchiveError::disk(root))?;
        Ok(Arc::new(Self {
            root: root.to_owned(),
            catalogue: Catalogue::default(),
            folders: Mutex::new(()),
        }))
    }

    /// Reads what is recorded, the newest days first, and repairs what a crash left open. It can
    /// take minutes and runs beside recording and playing. Run again, as after an error of a
    /// writer, it finds what is not known yet.
    pub fn load(&self) -> Result<Loaded, ArchiveError> {
        let mut days = self.days()?;
        days.sort_unstable_by(|a, b| b.date.cmp(&a.date));
        let mut loaded = Loaded::default();
        for day in &days {
            if self.catalogue.segments() >= MAX_SEGMENTS {
                loaded.left_out = loaded.left_out.saturating_add(1);
                continue;
            }
            // One folder that cannot be read does not hide the others.
            if let Err(error) = self.load_day(day, &mut loaded) {
                bh_log::error!("{error}");
            }
        }
        if loaded.left_out > 0 {
            bh_log::error!(
                "{} days of recordings are not shown, because there are more than {MAX_SEGMENTS} \
                 files.",
                loaded.left_out
            );
        }
        Ok(loaded)
    }

    fn days(&self) -> Result<Vec<Day>, ArchiveError> {
        let mut days = Vec::new();
        for (server, folder) in folders(&self.root)? {
            for (sensor, folder) in folders(&folder)? {
                for (stream, folder) in folders(&folder)? {
                    let Ok(key) = StreamKey::of_folder(&server, &sensor, &stream) else {
                        continue;
                    };
                    let found = folders(&folder)?;
                    days.extend(found.into_iter().filter(|(name, _)| is_date(name)).map(
                        |(date, folder)| Day {
                            date,
                            stream: key.clone(),
                            folder,
                        },
                    ));
                }
            }
        }
        Ok(days)
    }

    fn load_day(&self, day: &Day, loaded: &mut Loaded) -> Result<(), ArchiveError> {
        let unknown = {
            let _held = self.hold_folders();
            let recorded = day::read(&day.folder).map_err(ArchiveError::disk(&day.folder))?;
            let mut names = recordings(&day.folder)?;
            for segment in recorded {
                if segment.place.date() == day.date && names.remove(&segment.place.file_name()) {
                    self.catalogue.add(&day.stream, Arc::new(segment));
                }
            }
            if !names.is_empty() {
                let known = self.catalogue.file_names(&day.stream, &day.date);
                names.retain(|name| !known.contains(name));
            }
            names
        };
        for name in unknown {
            let path = day.folder.join(&name);
            match repair(&path, &name, &day.date) {
                Ok(Repaired::Segment(segment, motion)) => {
                    let _held = self.hold_folders();
                    note(&day.folder, &segment, &motion);
                    self.catalogue.add(&day.stream, Arc::new(segment));
                    loaded.repaired = loaded.repaired.saturating_add(1);
                }
                Ok(Repaired::Nothing) => {}
                Err(error) => {
                    bh_log::warn!("{error}");
                    loaded.refused = loaded.refused.saturating_add(1);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn hold_folders(&self) -> MutexGuard<'_, ()> {
        self.folders.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// The writer of a stream. A stream has one at a time.
    pub fn writer(self: &Arc<Self>, stream: StreamKey) -> Writer {
        Writer::new(self.clone(), stream)
    }

    pub fn reader(self: &Arc<Self>, stream: StreamKey) -> Reader {
        Reader::new(self.clone(), stream)
    }

    /// The streams with recorded video.
    pub fn streams(&self) -> Vec<StreamKey> {
        let mut streams = self.catalogue.streams();
        streams.retain(|stream| stream.part().is_none());
        streams
    }

    /// The streams with recorded sound and metadata.
    pub fn parts(&self) -> Vec<StreamKey> {
        let mut streams = self.catalogue.streams();
        streams.retain(|stream| stream.part().is_some());
        streams
    }

    /// What was recorded between two moments, and why not; at most [`crate::MAX_SPANS`].
    pub fn timeline(&self, stream: &StreamKey, from: UtcMicros, to: UtcMicros) -> Vec<Span> {
        timeline(&self.catalogue, stream, from, to)
    }

    /// When there was motion in what was recorded between two moments, from the marks of the
    /// writer; at most [`crate::MAX_SPANS`]. It reads one small file for each day.
    pub fn motion(
        &self,
        stream: &StreamKey,
        from: UtcMicros,
        to: UtcMicros,
    ) -> Result<Vec<Motion>, ArchiveError> {
        motion(self, stream, from, to)
    }

    /// Bytes of all recordings the catalogue knows.
    pub fn bytes(&self) -> u64 {
        self.catalogue.bytes()
    }

    pub fn space(&self) -> Result<Space, ArchiveError> {
        disk::space(&self.root).map_err(ArchiveError::disk(&self.root))
    }
}

/// Adds a segment to `day.idx`. Without it the file is only looked at again at the next start.
pub(crate) fn note(folder: &Path, segment: &Segment, motion: &[Motion]) {
    if let Err(error) = day::append(folder, segment, motion) {
        bh_log::warn!("{}", ArchiveError::disk(&folder.join(day::FILE))(error));
    }
}

/// Names and paths of the folders in a folder; none when it is gone.
fn folders(parent: &Path) -> Result<Vec<(String, PathBuf)>, ArchiveError> {
    let mut found = Vec::new();
    for (name, entry) in list(parent)? {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            found.push((name, entry.path()));
        }
    }
    Ok(found)
}

/// The names of the video files in the folder of a day.
pub(crate) fn recordings(folder: &Path) -> Result<BTreeSet<String>, ArchiveError> {
    let names = list(folder)?.into_iter().map(|(name, _)| name);
    Ok(names.filter(|name| name.ends_with(".mp4")).collect())
}

fn list(folder: &Path) -> Result<Vec<(String, fs::DirEntry)>, ArchiveError> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(ArchiveError::disk(folder)(error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(ArchiveError::disk(folder))?;
        // A name that is no text is none of ours.
        if let Ok(name) = entry.file_name().into_string() {
            found.push((name, entry));
        }
    }
    Ok(found)
}
