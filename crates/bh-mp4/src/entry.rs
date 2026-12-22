//! What is known of a fragment without reading it: 96 bytes, big-endian, once before the
//! fragment and once in the index.
//!
//! Bytes: 0 start, 8 duration, 12 offset, 20 length, 24 end of the first picture, 28 when the
//! first picture is shown, 32 number of frames, 36 days, 38 flags, 40 motion level, 41 gap before,
//! 42 zeros (from 48 on the place for a later storage), 64 SHA-256.

use bh_media::{StartPoint, UtcMicros};

use crate::bytes::{Cursor, put_own, put_u16, put_u32, put_u64};
use crate::error::Mp4Error;
use crate::fragment::{MAX_FRAGMENT_BYTES, MAX_FRAMES};

pub const ENTRY_BYTES: usize = 96;
/// The entry in its box, as it stands before the fragment.
pub const ENTRY_BOX_BYTES: usize = 8 + 16 + ENTRY_BYTES;

const NAME: &[u8; 16] = b"BlickholmFragEnt";

const CLEAN: u16 = 1;
const OPEN: u16 = 1 << 1;
const LOSS: u16 = 1 << 2;
const MOTION: u16 = 1 << 3;
const EVENT: u16 = 1 << 4;

/// Why nothing is recorded for a time. The numbers stand in files and never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapReason {
    NoMotion,
    StreamLost,
    ServerStopped,
    DiskFull,
    Disabled,
    Deleted,
    /// It was recorded, but the disk gives back something else.
    Damaged,
    /// The disk refused to write.
    DiskFailed,
}

impl GapReason {
    const ALL: [Self; 8] = [
        Self::NoMotion,
        Self::StreamLost,
        Self::ServerStopped,
        Self::DiskFull,
        Self::Disabled,
        Self::Deleted,
        Self::Damaged,
        Self::DiskFailed,
    ];

    /// The name in messages.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoMotion => "no_motion",
            Self::StreamLost => "stream_lost",
            Self::ServerStopped => "server_stopped",
            Self::DiskFull => "disk_full",
            Self::Disabled => "disabled",
            Self::Deleted => "deleted",
            Self::Damaged => "damaged",
            Self::DiskFailed => "disk_failed",
        }
    }

    /// The number in a file; 0 is no gap.
    pub fn to_byte(reason: Option<Self>) -> u8 {
        match reason {
            None => 0,
            Some(Self::NoMotion) => 1,
            Some(Self::StreamLost) => 2,
            Some(Self::ServerStopped) => 3,
            Some(Self::DiskFull) => 4,
            Some(Self::Disabled) => 5,
            Some(Self::Deleted) => 6,
            Some(Self::Damaged) => 7,
            Some(Self::DiskFailed) => 8,
        }
    }

    pub fn from_byte(byte: u8) -> Result<Option<Self>, Mp4Error> {
        if byte == 0 {
            return Ok(None);
        }
        Self::ALL
            .into_iter()
            .find(|reason| Self::to_byte(Some(*reason)) == byte)
            .map(Some)
            .ok_or(Mp4Error::Broken("gap"))
    }
}

/// What the rules said while a fragment was recorded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Marks {
    /// The longest a rule named; `None`: as long as the storage says.
    pub days: Option<u16>,
    pub motion: bool,
    pub event: bool,
    pub motion_level: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// When its earliest picture is shown.
    pub start: UtcMicros,
    pub duration_micros: u32,
    /// Where `moof` begins in the file.
    pub offset: u64,
    /// `moof` and `mdat` together.
    pub length: u32,
    /// Bytes from `offset` to the end of the first picture: one read gives a picture.
    pub first_picture_end: u32,
    /// How long after `start` the first picture is shown; not 0 when some shown before it follow.
    pub first_shown_after: u32,
    pub frames: u32,
    pub start_point: StartPoint,
    /// Packets were lost in it.
    pub loss: bool,
    pub marks: Marks,
    /// Why nothing was recorded just before it.
    pub gap_before: Option<GapReason>,
    /// SHA-256 of `moof` and `mdat`.
    pub hash: [u8; 32],
}

impl Entry {
    /// The moment after its last picture, in microseconds since 1970.
    pub fn end(&self) -> i64 {
        self.start
            .get()
            .saturating_add(i64::from(self.duration_micros))
    }

    /// When its first picture is shown: a decoder that begins here shows nothing before.
    pub fn first_shown(&self) -> i64 {
        self.start
            .get()
            .saturating_add(i64::from(self.first_shown_after))
    }

    pub fn is_start(&self) -> bool {
        self.start_point != StartPoint::No
    }

    /// The first byte behind the fragment.
    pub fn end_offset(&self) -> u64 {
        self.offset.saturating_add(u64::from(self.length))
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(ENTRY_BYTES);
        self.put(&mut out);
        out
    }

    fn put(&self, out: &mut Vec<u8>) {
        let start = match self.start_point {
            StartPoint::No => 0,
            StartPoint::Clean => CLEAN,
            StartPoint::Open => OPEN,
        };
        let flag = |set: bool, bit: u16| if set { bit } else { 0 };
        out.extend(self.start.get().to_be_bytes());
        put_u32(out, self.duration_micros);
        put_u64(out, self.offset);
        put_u32(out, self.length);
        put_u32(out, self.first_picture_end);
        put_u32(out, self.first_shown_after);
        put_u32(out, self.frames);
        put_u16(out, self.marks.days.unwrap_or(0));
        put_u16(
            out,
            start
                | flag(self.loss, LOSS)
                | flag(self.marks.motion, MOTION)
                | flag(self.marks.event, EVENT),
        );
        out.push(self.marks.motion_level);
        out.push(GapReason::to_byte(self.gap_before));
        out.extend([0; 22]);
        out.extend(self.hash);
    }

    pub(crate) fn read(bytes: &[u8; ENTRY_BYTES]) -> Result<Self, Mp4Error> {
        let mut cursor = Cursor::new(bytes);
        let start = UtcMicros::new(cursor.i64()?)?;
        let duration_micros = cursor.u32()?;
        let offset = cursor.u64()?;
        let length = cursor.u32()?;
        let first_picture_end = cursor.u32()?;
        let first_shown_after = cursor.u32()?;
        let frames = cursor.u32()?;
        let days = cursor.u16()?;
        let flags = cursor.u16()?;
        let motion_level = cursor.u8()?;
        let gap_before = GapReason::from_byte(cursor.u8()?)?;
        cursor.slice(22)?;
        let start_point = match flags & (CLEAN | OPEN) {
            0 => StartPoint::No,
            CLEAN => StartPoint::Clean,
            OPEN => StartPoint::Open,
            _ => return Err(Mp4Error::Broken("entry")),
        };
        let fits = usize::try_from(length).is_ok_and(|length| length <= MAX_FRAGMENT_BYTES)
            && usize::try_from(frames).is_ok_and(|frames| (1..=MAX_FRAMES).contains(&frames))
            && first_picture_end <= length;
        if !fits {
            return Err(Mp4Error::Broken("entry"));
        }
        Ok(Self {
            start,
            duration_micros,
            offset,
            length,
            first_picture_end,
            first_shown_after,
            frames,
            start_point,
            loss: flags & LOSS != 0,
            marks: Marks {
                days: (days > 0).then_some(days),
                motion: flags & MOTION != 0,
                event: flags & EVENT != 0,
                motion_level,
            },
            gap_before,
            hash: cursor.array()?,
        })
    }

    /// The box that stands before the fragment.
    pub fn to_box(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(ENTRY_BOX_BYTES);
        put_own(&mut out, NAME, |out| self.put(out));
        out
    }

    /// Reads the box that begins at `at` in the file. Whether the fragment behind it is whole says
    /// only its hash.
    pub fn from_box(bytes: &[u8], at: u64) -> Result<Self, Mp4Error> {
        let content = Cursor::new(bytes).expect_own(NAME)?;
        let entry = Self::read(content.as_array().ok_or(Mp4Error::Broken("entry"))?)?;
        let behind = u64::try_from(ENTRY_BOX_BYTES)
            .ok()
            .and_then(|length| at.checked_add(length));
        if behind != Some(entry.offset) {
            return Err(Mp4Error::Broken("entry"));
        }
        Ok(entry)
    }
}

#[cfg(test)]
pub(crate) fn example(offset: u64) -> Entry {
    Entry {
        start: crate::testing::utc(1_900_000_000_000_000),
        duration_micros: 1_000_000,
        offset,
        length: 5_000,
        first_picture_end: 3_000,
        first_shown_after: 80_000,
        frames: 25,
        start_point: StartPoint::Open,
        loss: true,
        marks: Marks {
            days: Some(90),
            motion: true,
            event: true,
            motion_level: 200,
        },
        gap_before: Some(GapReason::NoMotion),
        hash: [7; 32],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_comes_back_from_its_box() {
        let entry = example(1_120);
        let written = entry.to_box();
        assert_eq!(written.len(), ENTRY_BOX_BYTES);
        assert_eq!(entry.to_bytes().len(), ENTRY_BYTES);
        assert_eq!(Entry::from_box(&written, 1_000), Ok(entry));
        assert!(Entry::from_box(&written, 1_001).is_err());
        assert!(Entry::from_box(&written, u64::MAX).is_err());
        for end in 0..written.len() {
            assert!(Entry::from_box(&written[..end], 1_000).is_err(), "{end}");
        }
    }

    #[test]
    fn values_there_are_not_are_refused() {
        let good = example(1_120).to_box();
        // A time before 1970, a length over the limit, no frames, both kinds of start point, no
        // such gap, another box.
        for (at, value) in [(0, 0x80), (20, 0xff), (32, 1), (39, 0b11), (41, 99)] {
            let mut bytes = good.clone();
            bytes[24 + at] = value;
            assert!(Entry::from_box(&bytes, 1_000).is_err(), "{at}");
        }
        let mut other = good;
        other[10] = 0;
        assert_eq!(Entry::from_box(&other, 1_000), Err(Mp4Error::NotOurs));
    }

    #[test]
    fn every_reason_has_its_number() {
        for reason in GapReason::ALL {
            let byte = GapReason::to_byte(Some(reason));
            assert_eq!(GapReason::from_byte(byte), Ok(Some(reason)));
        }
        assert_eq!(GapReason::from_byte(0), Ok(None));
        assert!(GapReason::from_byte(9).is_err());
    }
}
