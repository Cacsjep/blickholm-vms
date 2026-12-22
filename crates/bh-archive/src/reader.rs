//! Finds a moment in the recordings of a stream and reads from there, forwards or from start point
//! to start point in both directions, across files and gaps.

mod opened;

use std::sync::Arc;

use bh_media::{StartPoint, StreamConfig, UtcMicros};
use bh_mp4::{Entry, GapReason, Placed, read_fragment};

use crate::disk::read_part;
use crate::error::ArchiveError;
use crate::place::{Place, StreamKey};
use crate::segment::{Source, sha256};
use crate::storage::Storage;
use crate::timeline::JOIN;

use opened::Opened;

/// Segments looked through for a start point. A stream has one at least every 10 minutes, or it
/// has none at all.
const MAX_WALK: usize = 3;

/// One recorded frame, as it came from the camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// When it is shown.
    pub time: UtcMicros,
    pub duration_micros: u32,
    pub start: StartPoint,
    pub loss_before: bool,
    /// Why something is missing between the frame before and this one.
    pub gap_before: Option<GapReason>,
    /// The same `Arc` as long as the decoder's set-up is the same.
    pub config: Arc<StreamConfig>,
    pub data: Vec<u8>,
}

/// Where a search ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// Reading begins at the start point shown at this time. Frames before the wanted moment are
    /// only decoded.
    At(UtcMicros),
    /// Nothing is recorded at the moment: why, and the nearest moments that are. The reader did
    /// not move.
    Gap {
        reason: Option<GapReason>,
        before: Option<UtcMicros>,
        after: Option<UtcMicros>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Back,
    Forward,
}

struct Loaded {
    config: Arc<StreamConfig>,
    bytes: Vec<u8>,
    frames: std::vec::IntoIter<Placed>,
}

/// A fragment in a segment.
type Position = (Place, usize);

/// Plays one stream for one viewer. It holds one fragment and the index of one segment, and the
/// file it reads is not deleted. Every call can wait for the disk.
pub struct Reader {
    storage: Arc<Storage>,
    stream: StreamKey,
    opened: Option<Opened>,
    /// The set-up of the last frame.
    config: Option<Arc<StreamConfig>>,
    /// The start point last found, from which [`Reader::step`] goes on.
    anchor: Option<Position>,
    /// The fragment that is read next.
    next: Option<Position>,
    loaded: Option<Loaded>,
    gap: Option<GapReason>,
}

impl Reader {
    pub(crate) fn new(storage: Arc<Storage>, stream: StreamKey) -> Self {
        Self {
            storage,
            stream,
            opened: None,
            config: None,
            anchor: None,
            next: None,
            loaded: None,
            gap: None,
        }
    }

    /// Goes to the start point at or before a moment.
    pub fn seek(&mut self, at: UtcMicros) -> Result<Found, ArchiveError> {
        let first = Place {
            start: at,
            number: 0,
        };
        let catalogue = &self.storage.catalogue;
        let Some(source) = catalogue.at(&self.stream, at) else {
            return Ok(Found::Gap {
                reason: None,
                before: None,
                after: catalogue
                    .from(&self.stream, first)
                    .map(|source| source.place().start),
            });
        };
        let place = source.place();
        let ended = source.ended();
        let opened = self.open(source)?;
        let number = opened.entries.partition_point(|entry| entry.start <= at);
        let following = opened.entries.get(number);
        let entry = number
            .checked_sub(1)
            .and_then(|number| opened.entries.get(number));
        let end = entry.map(Entry::end);
        if end.is_none_or(|end| at.get() >= end) {
            let before = end.and_then(|end| UtcMicros::new(end).ok());
            let begins_here = before.is_none();
            match following {
                Some(next) if next.gap_before.is_some() || begins_here => {
                    return Ok(Found::Gap {
                        reason: next.gap_before,
                        before,
                        after: Some(next.start),
                    });
                }
                // A frame that came late: the picture before it is still shown.
                Some(_) => {}
                None => {
                    let after = self
                        .storage
                        .catalogue
                        .after(&self.stream, place)
                        .map(|source| source.place().start);
                    let goes_on = ended.is_none()
                        && before.zip(after).is_some_and(|(before, after)| {
                            after.get().saturating_sub(before.get()) < JOIN
                        });
                    if !goes_on {
                        let earlier = self.storage.catalogue.before(&self.stream, place);
                        return Ok(Found::Gap {
                            reason: ended,
                            before: before.or(earlier.map(|source| source.end())),
                            after,
                        });
                    }
                }
            }
        }
        let from = (place, number.saturating_sub(1));
        let found = match self.start_before(from, at)? {
            Ok(found) => Some(found),
            // The recording begins in the middle of a group: from the next start point on.
            Err(first) => self.search(first, Direction::Forward)?,
        };
        Ok(match found {
            Some((position, time)) => {
                self.go(position);
                Found::At(time)
            }
            None => Found::Gap {
                reason: None,
                before: None,
                after: None,
            },
        })
    }

    /// Goes to the start point before or after the one found last, also across a gap. `None`: there
    /// is none, and the reader did not move.
    pub fn step(&mut self, direction: Direction) -> Result<Option<UtcMicros>, ArchiveError> {
        let Some((place, number)) = self.anchor else {
            return Ok(None);
        };
        let from = match direction {
            Direction::Forward => Some((place, number.saturating_add(1))),
            Direction::Back => match number.checked_sub(1) {
                Some(number) => Some((place, number)),
                None => self.last_before(place)?,
            },
        };
        let found = match from {
            Some(from) => self.search(from, direction)?,
            None => None,
        };
        Ok(found.map(|(position, time)| {
            self.go(position);
            time
        }))
    }

    /// The picture at the start point found last, with one short read and without moving.
    pub fn key_frame(&mut self) -> Result<Option<Recorded>, ArchiveError> {
        let Some((place, number)) = self.anchor else {
            return Ok(None);
        };
        let known = self.config.clone();
        let Some(opened) = self
            .open_at(place)?
            .filter(|opened| opened.source.place() == place)
        else {
            return Ok(None);
        };
        let config = opened.config(known.as_ref())?;
        let Some(entry) = opened.entries.get(number) else {
            return Ok(None);
        };
        let length = usize::try_from(entry.first_picture_end).unwrap_or_default();
        let bytes = read_part(&opened.file, entry.offset, length)
            .map_err(ArchiveError::disk(&opened.path))?;
        let frames = read_fragment(&bytes, opened.start(), entry.start_point)
            .map_err(ArchiveError::damaged(&opened.path))?;
        Ok(frames
            .into_iter()
            .next()
            .and_then(|frame| recorded(frame, &bytes, config, None)))
    }

    /// The next frame, in the order of decoding. `None`: there is nothing more now; at the end of
    /// a stream that is being recorded a later call can give one.
    pub fn read(&mut self) -> Result<Option<Recorded>, ArchiveError> {
        loop {
            if let Some(loaded) = &mut self.loaded
                && let Some(frame) = loaded.frames.next()
            {
                let config = loaded.config.clone();
                if let Some(frame) = recorded(frame, &loaded.bytes, config, self.gap.take()) {
                    return Ok(Some(frame));
                }
                continue;
            }
            self.loaded = None;
            let Some((wanted, number)) = self.next else {
                return Ok(None);
            };
            // Asked before the entries are: a later segment is there only when these are complete.
            let later = self.storage.catalogue.after(&self.stream, wanted);
            let Some(opened) = self.open_at(wanted)? else {
                return Ok(None);
            };
            opened.refresh();
            let (place, ended) = (opened.source.place(), opened.source.ended());
            let count = opened.entries.len();
            if place != wanted {
                // Deleted meanwhile: on with what is left.
                self.next = Some((place, 0));
                self.gap = Some(GapReason::Deleted);
                continue;
            }
            if number >= count {
                let Some(later) = later else {
                    return Ok(None);
                };
                self.gap = self.gap.or(ended);
                self.next = Some((later.place(), 0));
                continue;
            }
            self.load(place, number)?;
        }
    }

    /// Reads a fragment. One that is damaged is passed over up to the next start point.
    fn load(&mut self, place: Place, number: usize) -> Result<(), ArchiveError> {
        let Some(opened) = &mut self.opened else {
            return Ok(());
        };
        let config = opened.config(self.config.as_ref())?;
        let Some(entry) = opened.entries.get(number) else {
            return Ok(());
        };
        let length = usize::try_from(entry.length).unwrap_or_default();
        let bytes = match read_part(&opened.file, entry.offset, length) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Vec::new(),
            Err(error) => return Err(ArchiveError::disk(&opened.path)(error)),
        };
        let frames = if sha256(&bytes) == entry.hash {
            read_fragment(&bytes, opened.start(), entry.start_point).ok()
        } else {
            None
        };
        if let Some(frames) = frames {
            self.gap = self.gap.or(entry.gap_before);
            self.config = Some(config.clone());
            self.loaded = Some(Loaded {
                config,
                bytes,
                frames: frames.into_iter(),
            });
            self.next = Some((place, number.saturating_add(1)));
            return Ok(());
        }
        bh_log::warn!(
            "{} is damaged at byte {}: this part is left out.",
            opened.path.display(),
            entry.offset
        );
        let behind = number.saturating_add(1);
        let skipped = opened
            .entries
            .iter()
            .skip(behind)
            .take_while(|entry| !entry.is_start())
            .count();
        self.next = Some((place, behind.saturating_add(skipped)));
        self.gap = Some(GapReason::Damaged);
        Ok(())
    }

    fn go(&mut self, position: Position) {
        self.anchor = Some(position);
        self.next = Some(position);
        self.loaded = None;
        self.gap = None;
    }

    /// The start point at or before `from` that is shown not after `at`, without crossing a gap.
    /// Where there is none: the first position that was reached.
    fn start_before(
        &mut self,
        from: Position,
        at: UtcMicros,
    ) -> Result<Result<(Position, UtcMicros), Position>, ArchiveError> {
        let (mut place, mut number) = from;
        for _ in 0..MAX_WALK {
            let Some(opened) = self.open_at(place)? else {
                break;
            };
            let begins = opened.start();
            while let Some(entry) = opened.entries.get(number) {
                if entry.is_start()
                    && let Ok(time) = UtcMicros::new(entry.first_shown())
                    && time <= at
                {
                    return Ok(Ok(((place, number), time)));
                }
                if entry.gap_before.is_some() {
                    return Ok(Err((place, number)));
                }
                let Some(before) = number.checked_sub(1) else {
                    break;
                };
                number = before;
            }
            // The segment before, when this one goes on from it.
            let before = self
                .storage
                .catalogue
                .before(&self.stream, place)
                .filter(|source| {
                    let hole = begins.get().saturating_sub(source.end().get());
                    source.ended().is_none() && hole < JOIN
                });
            let Some(before) = before else {
                break;
            };
            let Some(last) = self.last_of(before)? else {
                break;
            };
            (place, number) = last;
        }
        Ok(Err((place, number)))
    }

    /// The first start point from `from` on, itself included.
    fn search(
        &mut self,
        from: Position,
        direction: Direction,
    ) -> Result<Option<(Position, UtcMicros)>, ArchiveError> {
        let (mut place, mut number) = from;
        for _ in 0..MAX_WALK {
            let Some(opened) = self.open_at(place)? else {
                return Ok(None);
            };
            opened.refresh();
            place = opened.source.place();
            while let Some(entry) = opened.entries.get(number) {
                if entry.is_start()
                    && let Ok(time) = UtcMicros::new(entry.first_shown())
                {
                    return Ok(Some(((place, number), time)));
                }
                let next = match direction {
                    Direction::Back => number.checked_sub(1),
                    Direction::Forward => number.checked_add(1),
                };
                let Some(next) = next else {
                    break;
                };
                number = next;
            }
            let next = match direction {
                Direction::Back => self.last_before(place)?,
                Direction::Forward => self
                    .storage
                    .catalogue
                    .after(&self.stream, place)
                    .map(|source| (source.place(), 0)),
            };
            let Some(next) = next else {
                return Ok(None);
            };
            (place, number) = next;
        }
        Ok(None)
    }

    /// The last fragment of the segment before this one.
    fn last_before(&mut self, place: Place) -> Result<Option<Position>, ArchiveError> {
        match self.storage.catalogue.before(&self.stream, place) {
            Some(source) => self.last_of(source),
            None => Ok(None),
        }
    }

    fn last_of(&mut self, source: Source) -> Result<Option<Position>, ArchiveError> {
        let place = source.place();
        let opened = self.open(source)?;
        Ok(opened
            .entries
            .len()
            .checked_sub(1)
            .map(|number| (place, number)))
    }

    /// Opens the segment at this place, or the next one when it was deleted.
    fn open_at(&mut self, place: Place) -> Result<Option<&mut Opened>, ArchiveError> {
        // The open one is held, and so still there.
        let is_open = self
            .opened
            .as_ref()
            .is_some_and(|opened| opened.source.place() == place);
        if is_open {
            return Ok(self.opened.as_mut());
        }
        match self.storage.catalogue.from(&self.stream, place) {
            Some(source) => self.open(source).map(Some),
            None => Ok(None),
        }
    }

    fn open(&mut self, source: Source) -> Result<&mut Opened, ArchiveError> {
        let place = source.place();
        let known = self
            .opened
            .take()
            .filter(|opened| opened.source.place() == place);
        let opened = match known {
            Some(mut opened) => {
                opened.refresh();
                opened
            }
            None => Opened::open(&self.storage, &self.stream, source)?,
        };
        Ok(self.opened.insert(opened))
    }
}

/// `None` when the frame lies outside of the bytes, which a whole fragment never has.
fn recorded(
    frame: Placed,
    bytes: &[u8],
    config: Arc<StreamConfig>,
    gap_before: Option<GapReason>,
) -> Option<Recorded> {
    Some(Recorded {
        time: frame.time,
        duration_micros: frame.duration_micros,
        start: frame.start,
        loss_before: frame.loss_before,
        gap_before,
        config,
        data: bytes.get(frame.data)?.to_vec(),
    })
}

#[cfg(test)]
mod tests;
