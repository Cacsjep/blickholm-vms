//! Turns the frames of a stream into segments.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bh_media::{Frame, StartPoint, StreamConfig, UtcMicros};
use bh_mp4::{GapReason, MAX_ENTRIES, MAX_FRAMES, Marks, Sample, SegmentHead};

use crate::clock::{Break, Clock};
use crate::error::ArchiveError;
use crate::file::{About, OpenFile};
use crate::place::{PartKind, StreamKey};
use crate::segment::MAX_GAPS;
use crate::storage::Storage;

/// A fragment ends after this much video or at this size, and before every start point. Every frame
/// of sound and metadata is one, so there only the first two count.
const FRAGMENT: i64 = 2_000_000;
const FRAGMENT_BYTES: usize = 8 * 1024 * 1024;
/// A segment ends at the first start point after one of these.
const SEGMENT: i64 = 600_000_000;
const SEGMENT_BYTES: u64 = 1024 * 1024 * 1024;
/// And at once after one of these.
const LONGEST: i64 = 2 * SEGMENT;
const LARGEST_BYTES: u64 = 2 * SEGMENT_BYTES;
/// A pause this long ends the segment too.
const LONGEST_PAUSE: Duration = Duration::from_secs(600);
/// Sound and metadata go on to the file after this, also when nothing follows.
const LONGEST_WAIT: Duration = Duration::from_secs(3);
/// How long a picture is shown when nothing says it: one of 25 a second.
const USUAL: i64 = 40_000;

/// What the stream needs next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Nothing,
    /// A start point: nothing is recorded until one comes, or the segment is due to end. Ask the
    /// camera for a key frame.
    StartPoint,
}

/// Writes one stream, be it video, sound or metadata. It holds at most one fragment of frames and about 2 MiB of finished
/// fragments. Every call can wait for the disk.
///
/// After an error the frames up to the next start point are left out, and recording goes on in a
/// new segment as soon as the disk takes it.
pub struct Writer {
    storage: Arc<Storage>,
    stream: StreamKey,
    clock: Clock,
    config: Option<Arc<StreamConfig>>,
    open: Option<OpenFile>,
    frames: Vec<(UtcMicros, Arc<Frame>)>,
    /// When the first of them came.
    since: Option<Instant>,
    bytes: usize,
    /// What the rules say now, and what they said during the fragment.
    now: Marks,
    marks: Marks,
    /// Why nothing was recorded before the next fragment.
    gap: Option<GapReason>,
    paused_since: Option<Instant>,
    needs_start: bool,
    clock_set: bool,
    /// How long a picture was shown last.
    step: i64,
    /// The age at which the open segment ends.
    limit: i64,
    gaps: usize,
}

impl Writer {
    pub(crate) fn new(storage: Arc<Storage>, stream: StreamKey) -> Self {
        // The first segment is shorter, by a different time for each stream, so that not all
        // begin new files at the same moment.
        let spread = stream.stream().bytes().fold(0_i64, |sum, byte| {
            (sum * 31 + i64::from(byte)) % (SEGMENT / 2_000_000)
        });
        Self {
            storage,
            stream,
            clock: Clock::default(),
            config: None,
            open: None,
            frames: Vec::new(),
            since: None,
            bytes: 0,
            now: Marks::default(),
            marks: Marks::default(),
            gap: None,
            paused_since: None,
            needs_start: true,
            clock_set: false,
            step: USUAL,
            limit: SEGMENT / 2 + spread * 1_000_000,
            gaps: 0,
        }
    }

    /// What the rules say from the next frame on.
    pub fn mark(&mut self, marks: Marks) {
        self.now = marks;
    }

    /// Takes the next frame of the stream, in the order of decoding.
    pub fn write(&mut self, frame: &Arc<Frame>) -> Result<Need, ArchiveError> {
        self.write_at(frame, Instant::now())
    }

    pub(crate) fn write_at(
        &mut self,
        frame: &Arc<Frame>,
        now: Instant,
    ) -> Result<Need, ArchiveError> {
        let done = self.take(frame, now);
        self.after(done)
    }

    /// Recording stops until the next frame, for this reason. What was taken stays.
    pub fn pause(&mut self, reason: GapReason) -> Result<(), ArchiveError> {
        let now = Instant::now();
        let done = self.rest(reason, now);
        self.after(done)
    }

    /// Does what is due by the time: call it about once a second, also while no frame comes.
    pub fn tick(&mut self) -> Result<(), ArchiveError> {
        self.tick_at(Instant::now())
    }

    pub(crate) fn tick_at(&mut self, now: Instant) -> Result<(), ArchiveError> {
        let is_over = self
            .paused_since
            .is_some_and(|since| now.saturating_duration_since(since) >= LONGEST_PAUSE);
        let is_waiting = self
            .since
            .is_some_and(|since| now.saturating_duration_since(since) >= LONGEST_WAIT);
        let done = if is_over && self.open.is_some() {
            self.end(self.gap, now)
        } else if is_waiting && self.is_part() {
            // The next document can be minutes away.
            self.seal(None, now)
        } else {
            self.open.as_mut().map_or(Ok(()), |open| open.care(now))
        };
        self.after(done)
    }

    /// Ends the recording and closes the file.
    pub fn finish(mut self, reason: GapReason) -> Result<(), ArchiveError> {
        let done = self.end(Some(reason), Instant::now());
        self.after(done)
    }

    fn after<T>(&mut self, done: Result<T, ArchiveError>) -> Result<T, ArchiveError> {
        if let Err(error) = &done {
            if let Some(open) = self.open.take() {
                open.give_up();
            }
            self.clear();
            self.needs_start = true;
            self.gap = Some(match error {
                ArchiveError::Disk { source, .. }
                    if source.kind() == std::io::ErrorKind::StorageFull =>
                {
                    GapReason::DiskFull
                }
                ArchiveError::Disk { .. } => GapReason::DiskFailed,
                _ => GapReason::StreamLost,
            });
        }
        done
    }

    fn take(&mut self, frame: &Arc<Frame>, now: Instant) -> Result<Need, ArchiveError> {
        let is_same = self
            .config
            .as_ref()
            .is_some_and(|config| Arc::ptr_eq(config, frame.config()) || config == frame.config());
        if !is_same {
            self.end(None, now)?;
            self.needs_start = true;
            self.config = Some(frame.config().clone());
        }
        let media = if self.stream.part() == Some(PartKind::Metadata) {
            // ONVIF gives the time of its packets no meaning.
            frame.arrival().get()
        } else {
            i64::try_from(frame.media_time().micros()).unwrap_or(i64::MAX)
        };
        let (time, found) = self.clock.place(media, frame.arrival().get());
        let time = UtcMicros::new(time)?;
        match found {
            Break::None => {}
            Break::Lost => self.interrupt(GapReason::StreamLost, now)?,
            Break::ClockSet => {
                self.end(None, now)?;
                self.needs_start = true;
                self.clock_set = true;
            }
        }
        if self.needs_start && !frame.is_key_frame() {
            return Ok(Need::StartPoint);
        }
        self.needs_start = false;
        self.paused_since = None;

        let is_full = self.frames.first().is_some_and(|(first, _)| {
            (frame.is_key_frame() && !self.is_part())
                || time.get().saturating_sub(first.get()) >= FRAGMENT
                || self.bytes.saturating_add(frame.payload().len()) > FRAGMENT_BYTES
                || self.frames.len() >= MAX_FRAMES
        });
        if is_full {
            self.seal(Some((time, frame.start())), now)?;
        }
        let mut need = Need::Nothing;
        if let Some(open) = &self.open {
            let age = time.get().saturating_sub(open.start().get());
            let is_due = age >= self.limit || open.size() >= SEGMENT_BYTES;
            let is_over =
                age >= LONGEST || open.size() >= LARGEST_BYTES || open.fragments() >= MAX_ENTRIES;
            if self.frames.is_empty() && (is_over || (is_due && frame.is_key_frame())) {
                self.end(None, now)?;
            } else if is_due && !self.is_part() {
                need = Need::StartPoint;
            }
        }
        if self.frames.is_empty() {
            self.marks = self.now;
            self.since = Some(now);
        } else {
            self.marks = joined(self.marks, self.now);
        }
        self.bytes = self.bytes.saturating_add(frame.payload().len());
        self.frames.push((time, frame.clone()));
        Ok(need)
    }

    fn rest(&mut self, reason: GapReason, now: Instant) -> Result<(), ArchiveError> {
        self.clock.restart();
        self.interrupt(reason, now)
    }

    fn interrupt(&mut self, reason: GapReason, now: Instant) -> Result<(), ArchiveError> {
        self.seal(None, now)?;
        self.needs_start = true;
        self.paused_since.get_or_insert(now);
        if self.gap.is_none() {
            self.gap = Some(reason);
            self.gaps = self.gaps.saturating_add(1);
        }
        if self.gaps > MAX_GAPS {
            self.end(self.gap, now)?;
        }
        Ok(())
    }

    /// Ends the segment.
    fn end(&mut self, reason: Option<GapReason>, now: Instant) -> Result<(), ArchiveError> {
        self.seal(None, now)?;
        self.gaps = 0;
        if let Some(open) = self.open.take() {
            self.limit = SEGMENT;
            // A pause that goes on is the reason, whatever ends the file now.
            open.close(self.gap.or(reason), now)?;
        }
        Ok(())
    }

    fn is_part(&self) -> bool {
        self.stream.part().is_some()
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.since = None;
        self.bytes = 0;
    }

    /// Makes a fragment of the frames. `next` is the frame that follows without a gap.
    fn seal(
        &mut self,
        next: Option<(UtcMicros, StartPoint)>,
        now: Instant,
    ) -> Result<(), ArchiveError> {
        let Some((_, first)) = self.frames.first() else {
            return Ok(());
        };
        let start_point = first.start();
        let config = first.config().clone();
        let mut times: Vec<UtcMicros> = self.frames.iter().map(|(time, _)| *time).collect();
        times.sort_unstable();
        let (Some(start), Some(last)) = (times.first().copied(), times.last().copied()) else {
            return Ok(());
        };
        if let Some(before) = times.iter().rev().nth(1) {
            self.step = last.get().saturating_sub(before.get()).max(1);
        }
        let usual = last.get().saturating_add(self.step);
        let end = match next {
            // Pictures that follow an open start are shown before it, so it is not the end.
            Some((next, StartPoint::No | StartPoint::Clean)) if next > last => next.get(),
            Some((next, StartPoint::Open)) if next > last => next.get().min(usual),
            _ => usual,
        };
        let samples: Vec<Sample<'_>> = self
            .frames
            .iter()
            .map(|(time, frame)| Sample {
                time: *time,
                start: frame.start(),
                loss_before: frame.lost_before() > 0,
                data: frame.payload(),
            })
            .collect();
        let open = match &mut self.open {
            Some(open) => open,
            None => {
                let head = SegmentHead {
                    start,
                    continues: start_point == StartPoint::No,
                    clock_set: self.clock_set,
                };
                let open = OpenFile::create(
                    self.storage.clone(),
                    self.stream.clone(),
                    &config,
                    &head,
                    now,
                )?;
                self.clock_set = false;
                self.open.insert(open)
            }
        };
        open.add(
            &samples,
            UtcMicros::new(end)?,
            About {
                start_point,
                loss: samples.iter().any(|sample| sample.loss_before),
                marks: self.marks,
                gap_before: self.gap.take(),
            },
            now,
        )?;
        self.clear();
        Ok(())
    }
}

impl Drop for Writer {
    /// For a writer that was not finished, as when its task was cancelled.
    fn drop(&mut self) {
        if self.open.is_none() && self.frames.is_empty() {
            return;
        }
        let done = self.end(Some(GapReason::ServerStopped), Instant::now());
        if let Err(error) = self.after(done) {
            bh_log::error!("{error}");
        }
    }
}

/// The marks of a fragment in which they changed.
fn joined(a: Marks, b: Marks) -> Marks {
    Marks {
        days: a.days.max(b.days),
        motion: a.motion || b.motion,
        event: a.event || b.event,
        motion_level: a.motion_level.max(b.motion_level),
    }
}

#[cfg(test)]
mod parts;
#[cfg(test)]
mod tests;
