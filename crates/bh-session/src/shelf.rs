//! What was recorded of one camera, read as one: its streams on each storage. Where the wanted
//! stream has nothing, another one may. Every call waits for the disk.

use bh_archive::{ArchiveError, Direction, Found, GapReason, PartKind, Reader, Recorded};
use bh_media::{StartPoint, UtcMicros};
use bh_model::error::ApiError;
use bh_model::id::SensorId;

use super::Cameras;

/// Read at once: enough for the disk, little enough to stop soon.
const BATCH: usize = 1024 * 1024;
/// Pictures behind the wanted one that a jump brings, for steps from there.
const LATER: u32 = 8;

pub(super) struct Shelf {
    readers: Vec<Reader>,
    /// The one that reads.
    current: usize,
}

/// Why nothing is there, and the nearest moments that are.
pub(super) type Hole = (Option<GapReason>, Option<UtcMicros>, Option<UtcMicros>);
/// A start point and what is missing between it and the one before.
pub(super) type Next = (UtcMicros, Option<Hole>);

pub(super) trait Outcome {
    fn hole(&self) -> Option<Hole>;
    fn start(&self) -> Option<UtcMicros>;
}

impl Outcome for Found {
    fn hole(&self) -> Option<Hole> {
        match *self {
            Self::At(_) => None,
            Self::Gap {
                reason,
                before,
                after,
            } => Some((reason, before, after)),
        }
    }

    fn start(&self) -> Option<UtcMicros> {
        match *self {
            Self::At(start) => Some(start),
            Self::Gap { .. } => None,
        }
    }
}

/// What is known of the group round a moment.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Survey {
    pub(super) frames: u32,
    /// When the picture at the moment is shown.
    pub(super) wanted: UtcMicros,
    pub(super) end: i64,
}

pub(super) fn end_of(frame: &Recorded) -> i64 {
    let duration = i64::from(frame.duration_micros);
    frame.time.get().saturating_add(duration)
}

impl Shelf {
    /// `preferred`: the id of the stream that is asked first.
    pub(super) fn open(cameras: &dyn Cameras, sensor: &SensorId, preferred: Option<&str>) -> Self {
        let mut found = Vec::new();
        for storage in cameras.storages() {
            for key in storage.archive.streams() {
                if key.sensor() == sensor.as_str() {
                    let is_other = preferred != Some(key.stream());
                    found.push((is_other, storage.archive.reader(key)));
                }
            }
        }
        found.sort_by_key(|(is_other, _)| *is_other);
        Self {
            readers: found.into_iter().map(|(_, reader)| reader).collect(),
            current: 0,
        }
    }

    /// The recorded sound or metadata of the camera instead of its video.
    pub(super) fn of_part(cameras: &dyn Cameras, sensor: &SensorId, kind: PartKind) -> Self {
        let mut readers = Vec::new();
        for storage in cameras.storages() {
            for key in storage.archive.parts() {
                if key.sensor() == sensor.as_str() && key.part() == Some(kind) {
                    readers.push(storage.archive.reader(key));
                }
            }
        }
        Self {
            readers,
            current: 0,
        }
    }

    /// The start point before the moment, or the nearest moments round the gap.
    pub(super) fn seek(&mut self, at: UtcMicros) -> Result<Found, ArchiveError> {
        let (mut why, mut before, mut after) = (None, None, None);
        for (number, reader) in self.readers.iter_mut().enumerate() {
            match reader.seek(at)? {
                Found::At(time) => {
                    self.current = number;
                    return Ok(Found::At(time));
                }
                Found::Gap {
                    reason,
                    before: end,
                    after: start,
                } => {
                    why = why.or(reason);
                    before = before.max(end);
                    after = [after, start].into_iter().flatten().min();
                }
            }
        }
        Ok(Found::Gap {
            reason: why,
            before,
            after,
        })
    }

    /// Goes back to a start point that was found, after its group was read.
    pub(super) fn again(&mut self, start: UtcMicros) -> Result<(), ArchiveError> {
        if let Some(reader) = self.readers.get_mut(self.current) {
            reader.seek(start)?;
        }
        Ok(())
    }

    pub(super) fn key_frame(&mut self) -> Result<Option<Recorded>, ArchiveError> {
        match self.readers.get_mut(self.current) {
            Some(reader) => reader.key_frame(),
            None => Ok(None),
        }
    }

    /// The next start point, and the hole before it.
    pub(super) fn later(&mut self, start: UtcMicros) -> Result<Option<Next>, ArchiveError> {
        let next = match self.readers.get_mut(self.current) {
            Some(reader) => reader.step(Direction::Forward)?,
            None => None,
        };
        let next = match next {
            Some(next) => next,
            None => match self.turn(Direction::Forward, start)? {
                Some(next) if next > start => next,
                _ => return Ok(None),
            },
        };
        let current = self.current;
        let hole = match just_before(next) {
            Some(before) => self.seek(before)?.hole(),
            None => None,
        };
        self.current = current;
        self.again(next)?;
        Ok(Some((next, hole)))
    }

    /// The start point before, and the hole behind it.
    pub(super) fn earlier(&mut self, start: UtcMicros) -> Result<Option<Next>, ArchiveError> {
        let Some(before) = just_before(start) else {
            return Ok(None);
        };
        let found = self.seek(before)?;
        let hole = found.hole();
        let time = match found {
            Found::At(time) if time < start => Some(time),
            // The recording begins in the middle of a group, which cannot be shown.
            Found::At(_) => match self.readers.get_mut(self.current) {
                Some(reader) => reader.step(Direction::Back)?,
                None => None,
            },
            Found::Gap { before, .. } => match before.and_then(just_before) {
                Some(inside) => self.seek(inside)?.start(),
                None => None,
            },
        };
        Ok(time.filter(|time| *time < start).map(|time| (time, hole)))
    }

    /// Goes on in another stream when this one has nothing more.
    pub(super) fn turn(
        &mut self,
        direction: Direction,
        last: UtcMicros,
    ) -> Result<Option<UtcMicros>, ArchiveError> {
        let mut best: Option<(usize, UtcMicros)> = None;
        for (number, reader) in self.readers.iter_mut().enumerate() {
            if number == self.current {
                continue;
            }
            let Some(time) = beyond(reader, direction, last)? else {
                continue;
            };
            let is_nearer = best.is_none_or(|(_, known)| match direction {
                Direction::Forward => time < known,
                Direction::Back => time > known,
            });
            if is_nearer {
                best = Some((number, time));
            }
        }
        Ok(best.map(|(number, time)| {
            self.current = number;
            time
        }))
    }

    /// Frames from here on. `true`: nothing follows, or, with `is_group`, the group is over.
    pub(super) fn batch(
        &mut self,
        is_group: bool,
        is_first: bool,
    ) -> Result<(Vec<Recorded>, bool), ArchiveError> {
        let (mut frames, mut bytes) = (Vec::new(), 0);
        let Some(reader) = self.readers.get_mut(self.current) else {
            return Ok((frames, true));
        };
        while bytes < BATCH {
            let Some(frame) = reader.read()? else {
                return Ok((frames, true));
            };
            let begins = frame.start != StartPoint::No && !(is_first && frames.is_empty());
            if is_group && begins {
                return Ok((frames, true));
            }
            bytes += frame.data.len();
            frames.push(frame);
        }
        Ok((frames, false))
    }

    /// Frames shown from `from` on, up to the first one behind `until`. None: nothing follows now.
    pub(super) fn stretch(
        &mut self,
        from: UtcMicros,
        until: i64,
    ) -> Result<Vec<Recorded>, ArchiveError> {
        let (mut frames, mut bytes) = (Vec::new(), 0);
        let Some(reader) = self.readers.get_mut(self.current) else {
            return Ok(frames);
        };
        while bytes < BATCH
            && let Some(frame) = reader.read()?
        {
            if frame.time < from {
                continue;
            }
            let is_last = frame.time.get() > until;
            bytes += frame.data.len();
            frames.push(frame);
            if is_last {
                break;
            }
        }
        Ok(frames)
    }

    /// Reads the group that begins at `start` as far as it is needed for the picture at `at`.
    pub(super) fn survey(
        &mut self,
        start: UtcMicros,
        at: UtcMicros,
    ) -> Result<Survey, ArchiveError> {
        let mut survey = Survey {
            frames: 0,
            wanted: start,
            end: start.get(),
        };
        let mut later = 0;
        loop {
            let (frames, is_over) = self.batch(true, survey.frames == 0)?;
            for frame in &frames {
                survey.frames = survey.frames.saturating_add(1);
                survey.end = survey.end.max(end_of(frame));
                if frame.time <= at {
                    survey.wanted = survey.wanted.max(frame.time);
                } else {
                    later += 1;
                }
                if later == LATER {
                    return Ok(survey);
                }
            }
            if is_over {
                return Ok(survey);
            }
        }
    }
}

/// Moves a reader to its nearest start point beyond `last`.
fn beyond(
    reader: &mut Reader,
    direction: Direction,
    last: UtcMicros,
) -> Result<Option<UtcMicros>, ArchiveError> {
    let is_beyond = |time: &UtcMicros| match direction {
        Direction::Forward => *time >= last,
        Direction::Back => *time < last,
    };
    let found = match reader.seek(last)? {
        Found::Gap { before, after, .. } => {
            let near = match direction {
                Direction::Forward => after,
                Direction::Back => before.and_then(just_before),
            };
            match near {
                Some(near) => reader.seek(near)?,
                None => return Ok(None),
            }
        }
        found => found,
    };
    match found {
        Found::At(time) if is_beyond(&time) => Ok(Some(time)),
        Found::At(_) => Ok(reader.step(direction)?.filter(is_beyond)),
        Found::Gap { .. } => Ok(None),
    }
}

/// Inside of what ends at this moment.
pub(super) fn just_before(end: UtcMicros) -> Option<UtcMicros> {
    UtcMicros::new(end.get().saturating_sub(1)).ok()
}

/// Runs work that waits for the disk where it may wait.
pub(super) async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ArchiveError> + Send + 'static,
) -> Result<T, ApiError> {
    match tokio::task::spawn_blocking(work).await {
        Ok(done) => done.map_err(|why| why.api_error()),
        Err(ended) => Err(ApiError::new(
            "media.failed",
            "The recordings could not be read, because this part of the service failed: load the \
             page again, and report this mistake if it comes back.",
        )
        .with("reason", ended.to_string())),
    }
}
