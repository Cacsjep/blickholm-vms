//! `day.idx`: what a folder of one day holds, so that a start does not open every file. Records of
//! 48 bytes, big-endian: kind, reason, number, days, flags, four numbers of 8 bytes and the first
//! 8 bytes of a SHA-256. A segment's gaps and
//! the times with motion stand before it. It can be made again from the files: a
//! file without a record is looked at and gets one, a record without its file is passed over.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use bh_media::UtcMicros;
use bh_mp4::GapReason;

use crate::motion::Motion;
use crate::place::Place;
use crate::segment::{Gap, MAX_GAPS, Segment, sha256};

pub(crate) const FILE: &str = "day.idx";

const RECORD: usize = 48;
const BODY: usize = 40;
/// Far more than a day has: 170,000 records.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const SEGMENT: u8 = 1;
const GAP: u8 = 2;
const MOTION: u8 = 3;
const STORAGE_DAYS: u16 = 1;

struct Record {
    kind: u8,
    reason: Option<GapReason>,
    number: u16,
    days: u16,
    flags: u16,
    numbers: [u64; 4],
}

impl Record {
    fn put(&self, out: &mut Vec<u8>) {
        let mut body = vec![self.kind, GapReason::to_byte(self.reason)];
        for number in [self.number, self.days, self.flags] {
            body.extend(number.to_be_bytes());
        }
        for number in self.numbers {
            body.extend(number.to_be_bytes());
        }
        let sum = sha256(&body);
        out.extend(body);
        out.extend(sum.iter().take(RECORD - BODY));
    }

    /// `None` for a record that was cut or changed.
    fn read(bytes: &[u8; RECORD]) -> Option<Self> {
        let (body, sum) = bytes.split_at_checked(BODY)?;
        if !sha256(body).starts_with(sum) {
            return None;
        }
        let ([kind, reason, rest @ ..], numbers) = body.split_first_chunk::<8>()?;
        let mut small = rest.as_chunks::<2>().0.iter();
        let mut small = || small.next().map(|two| u16::from_be_bytes(*two));
        let mut large = numbers.as_chunks::<8>().0.iter();
        let mut large = || large.next().map(|eight| u64::from_be_bytes(*eight));
        Some(Self {
            kind: *kind,
            reason: GapReason::from_byte(*reason).ok()?,
            number: small()?,
            days: small()?,
            flags: small()?,
            numbers: [large()?, large()?, large()?, large()?],
        })
    }
}

fn number(time: UtcMicros) -> u64 {
    time.get().unsigned_abs()
}

fn time(number: u64) -> Option<UtcMicros> {
    UtcMicros::new(i64::try_from(number).ok()?).ok()
}

/// Adds a segment. The caller sees to it that nobody else writes to the folder's file.
pub(crate) fn append(folder: &Path, segment: &Segment, motion: &[Motion]) -> io::Result<()> {
    let start = number(segment.place.start);
    let mut bytes = Vec::new();
    for gap in &segment.gaps {
        Record {
            kind: GAP,
            reason: Some(gap.reason),
            number: segment.place.number,
            days: 0,
            flags: 0,
            numbers: [start, number(gap.from), number(gap.to), 0],
        }
        .put(&mut bytes);
    }
    for span in motion {
        Record {
            kind: MOTION,
            reason: None,
            number: segment.place.number,
            days: 0,
            flags: 0,
            numbers: [
                start,
                number(span.from),
                number(span.to),
                u64::from(span.level),
            ],
        }
        .put(&mut bytes);
    }
    Record {
        kind: SEGMENT,
        reason: segment.ended,
        number: segment.place.number,
        days: segment.days.unwrap_or(0),
        flags: if segment.storage_days {
            STORAGE_DAYS
        } else {
            0
        },
        numbers: [start, number(segment.end), segment.size, segment.index_at],
    }
    .put(&mut bytes);

    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(FILE))?;
    // A power cut can leave half a record; the next one takes its place, so all stay in step.
    let length = file.metadata()?.len();
    let whole = length - length % (RECORD as u64);
    file.seek(SeekFrom::Start(whole))?;
    file.write_all(&bytes)
}

fn records(folder: &Path) -> io::Result<Vec<Record>> {
    let mut bytes = Vec::new();
    match File::open(folder.join(FILE)) {
        Ok(file) => file.take(MAX_BYTES).read_to_end(&mut bytes)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let whole = bytes.as_chunks::<RECORD>().0;
    Ok(whole.iter().filter_map(Record::read).collect())
}

/// The times with motion in the segments of a day, each with the place of its segment.
pub(crate) fn motion(folder: &Path) -> io::Result<Vec<(Place, Motion)>> {
    let found = records(folder)?.into_iter().filter_map(|record| {
        let [start, from, to, level] = record.numbers;
        let place = Place {
            start: time(start)?,
            number: record.number,
        };
        let motion = Motion {
            from: time(from)?,
            to: time(to)?,
            level: u8::try_from(level).ok()?,
        };
        (record.kind == MOTION).then_some((place, motion))
    });
    Ok(found.collect())
}

/// The segments of a day; none when the file is missing.
pub(crate) fn read(folder: &Path) -> io::Result<Vec<Segment>> {
    let mut segments = Vec::new();
    let mut gaps: Vec<(u64, u16, Gap)> = Vec::new();
    for record in records(folder)? {
        let [start, a, b, c] = record.numbers;
        match (record.kind, time(start), time(a)) {
            (GAP, Some(_), Some(from)) => {
                if let (Some(to), Some(reason)) = (time(b), record.reason) {
                    gaps.push((start, record.number, Gap { from, to, reason }));
                }
            }
            (SEGMENT, Some(at), Some(end)) => {
                let own = gaps
                    .drain(..)
                    .filter(|(of, number, _)| (*of, *number) == (start, record.number))
                    .map(|(_, _, gap)| gap)
                    .take(MAX_GAPS)
                    .collect();
                segments.push(Segment {
                    place: Place {
                        start: at,
                        number: record.number,
                    },
                    end,
                    size: b,
                    index_at: c,
                    days: (record.days > 0).then_some(record.days),
                    storage_days: record.flags & STORAGE_DAYS != 0,
                    ended: record.reason,
                    gaps: own,
                });
            }
            _ => {}
        }
    }
    Ok(segments)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, utc};

    fn segment(number: u16, gaps: usize) -> Segment {
        let start = 1_900_000_000_000_000;
        let gap = Gap {
            from: utc(start + 5),
            to: utc(start + 9),
            reason: GapReason::NoMotion,
        };
        Segment {
            place: Place {
                start: utc(start),
                number,
            },
            end: utc(start + 600_000_000),
            size: 1_000,
            index_at: 900,
            days: Some(90),
            storage_days: number == 1,
            ended: Some(GapReason::StreamLost),
            gaps: vec![gap; gaps].into(),
        }
    }

    #[test]
    fn segments_come_back_with_their_gaps() {
        let folder = Folder::new();
        assert!(read(folder.path()).unwrap().is_empty());
        let given = [segment(0, 0), segment(1, 3), segment(2, 1)];
        for segment in &given {
            append(folder.path(), segment, &[]).unwrap();
        }
        assert_eq!(read(folder.path()).unwrap(), given);
    }

    #[test]
    fn a_cut_or_changed_record_costs_only_itself() {
        let folder = Folder::new();
        let path = folder.path().join(FILE);
        append(folder.path(), &segment(0, 0), &[]).unwrap();
        append(folder.path(), &segment(1, 0), &[]).unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[20] ^= 1;
        bytes.truncate(RECORD + 30);
        std::fs::write(&path, bytes).unwrap();
        append(folder.path(), &segment(2, 0), &[]).unwrap();
        assert_eq!(read(folder.path()).unwrap(), [segment(2, 0)]);
        std::fs::write(&path, [0xff; 1_000]).unwrap();
        assert!(read(folder.path()).unwrap().is_empty());
    }
}
