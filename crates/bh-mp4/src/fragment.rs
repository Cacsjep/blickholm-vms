//! A fragment: up to 2 seconds of frames as `moof` and `mdat`.
//!
//! Frames come in the order of decoding with the time they are shown. MP4 wants both orders, and a
//! camera gives only the second: the times of decoding are the times of showing in sorted order.
//! A picture shown before one that is decoded earlier has a negative distance, which version 1 of
//! `trun` allows.

use std::ops::Range;

use bh_media::{StartPoint, UtcMicros};

use crate::bytes::{Cursor, find, put_box, put_full, put_u32, put_u64};
use crate::error::Mp4Error;

pub const MAX_FRAMES: usize = 4096;
pub const MAX_FRAGMENT_BYTES: usize = 64 * 1024 * 1024;

/// Bytes of `moof` without its frames, and of each frame.
const MOOF_BYTES: usize = 88;
const FRAME_BYTES: usize = 16;

const SYNC: u32 = 0x0200_0000;
const NO_SYNC: u32 = 0x0101_0000;
/// In the bits MP4 leaves to the writer ("degradation priority"): packets were lost before.
const LOSS: u32 = 1;

const TFHD_FLAGS: u32 = 0x02_0000;
const TRUN_FLAGS: u32 = 0x0100_0f01;

/// A frame as it goes in.
#[derive(Debug, Clone, Copy)]
pub struct Sample<'a> {
    pub time: UtcMicros,
    pub start: StartPoint,
    pub loss_before: bool,
    pub data: &'a [u8],
}

/// A written fragment and what its entry says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    pub bytes: Vec<u8>,
    pub start: UtcMicros,
    pub duration_micros: u32,
    pub first_shown_after: u32,
    pub first_picture_end: u32,
    pub frames: u32,
}

/// Where a frame lies in the bytes of its fragment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub time: UtcMicros,
    pub duration_micros: u32,
    pub start: StartPoint,
    pub loss_before: bool,
    pub data: Range<usize>,
}

/// Writes the fragments of one segment, one after the other.
#[derive(Debug)]
pub struct FragmentWriter {
    start: i64,
    sequence: u32,
    /// The earliest time the next frame can be decoded at.
    decode: i64,
}

struct Timed {
    duration: u32,
    /// From decoding to showing.
    shift: i32,
}

impl FragmentWriter {
    /// `start` is that of the segment, as in its header.
    pub fn new(start: UtcMicros) -> Self {
        Self {
            start: start.get(),
            sequence: 0,
            decode: 0,
        }
    }

    /// `end` is when the last picture shown ends. Of video only the first frame may be a start
    /// point; of sound and metadata every one is.
    pub fn write(&mut self, samples: &[Sample<'_>], end: UtcMicros) -> Result<Fragment, Mp4Error> {
        let (Some(first), Some(start)) = (
            samples.first(),
            samples.iter().map(|sample| sample.time).min(),
        ) else {
            return Err(Mp4Error::Empty);
        };
        let data = samples
            .iter()
            .try_fold(0_usize, |sum, sample| sum.checked_add(sample.data.len()))
            .ok_or(Mp4Error::TooLarge)?;
        let head = MOOF_BYTES + FRAME_BYTES * samples.len().min(MAX_FRAMES) + 8;
        if samples.len() > MAX_FRAMES || data > MAX_FRAGMENT_BYTES - head {
            return Err(Mp4Error::TooLarge);
        }
        let (decode, timed) = self.times(samples, end)?;
        self.sequence = self.sequence.wrapping_add(1);

        let mut bytes = Vec::with_capacity(head + data);
        put_box(&mut bytes, b"moof", |out| {
            put_full(out, b"mfhd", 0, |out| put_u32(out, self.sequence));
            put_box(out, b"traf", |out| {
                put_full(out, b"tfhd", TFHD_FLAGS, |out| put_u32(out, 1));
                put_full(out, b"tfdt", 0x0100_0000, |out| put_u64(out, decode));
                put_full(out, b"trun", TRUN_FLAGS, |out| {
                    put_u32(out, small(samples.len()));
                    put_u32(out, small(head));
                    for (sample, timed) in samples.iter().zip(&timed) {
                        put_u32(out, timed.duration);
                        put_u32(out, small(sample.data.len()));
                        put_u32(out, flags(sample));
                        out.extend(timed.shift.to_be_bytes());
                    }
                });
            });
        });
        put_box(&mut bytes, b"mdat", |out| {
            for sample in samples {
                out.extend(sample.data);
            }
        });
        Ok(Fragment {
            start,
            duration_micros: micros(end.get().saturating_sub(start.get()).max(1))?,
            first_shown_after: micros(first.time.get().saturating_sub(start.get()))?,
            first_picture_end: small(head + first.data.len()),
            frames: small(samples.len()),
            bytes,
        })
    }

    /// When the first is decoded, and the times of each. Both orders start together, so a stream
    /// without B-frames has no distance at all.
    fn times(
        &mut self,
        samples: &[Sample<'_>],
        end: UtcMicros,
    ) -> Result<(u64, Vec<Timed>), Mp4Error> {
        let since_start = |time: UtcMicros| time.get().saturating_sub(self.start);
        let mut decode: Vec<i64> = samples
            .iter()
            .map(|sample| since_start(sample.time))
            .collect();
        decode.sort_unstable();
        let mut earliest = self.decode;
        for time in &mut decode {
            *time = (*time).max(earliest);
            earliest = time.saturating_add(1);
        }
        let ends = decode
            .iter()
            .skip(1)
            .copied()
            .chain([since_start(end).max(earliest)]);
        let timed = samples
            .iter()
            .zip(&decode)
            .zip(ends)
            .map(|((sample, decode), end)| {
                let shift = since_start(sample.time).saturating_sub(*decode);
                Ok(Timed {
                    duration: micros(end.saturating_sub(*decode))?,
                    shift: i32::try_from(shift).map_err(|_| Mp4Error::BadTime)?,
                })
            })
            .collect::<Result<_, Mp4Error>>()?;
        let first = decode.first().copied().unwrap_or_default();
        self.decode = earliest;
        Ok((u64::try_from(first).map_err(|_| Mp4Error::BadTime)?, timed))
    }
}

fn flags(sample: &Sample<'_>) -> u32 {
    let sync = if sample.start == StartPoint::No {
        NO_SYNC
    } else {
        SYNC
    };
    sync | if sample.loss_before { LOSS } else { 0 }
}

/// For numbers under the limits of a fragment.
fn small(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

fn micros(distance: i64) -> Result<u32, Mp4Error> {
    u32::try_from(distance).map_err(|_| Mp4Error::BadTime)
}

/// Finds the frames of a fragment. `start` is that of its segment and `first` the start point of
/// its entry. `bytes` may end inside `mdat`, as when only the first picture was read: then
/// `data` of a later frame lies outside of them.
pub fn read_fragment(
    bytes: &[u8],
    start: UtcMicros,
    first: StartPoint,
) -> Result<Vec<Placed>, Mp4Error> {
    let broken = Mp4Error::Broken("fragment");
    let mut cursor = Cursor::new(bytes);
    let moof = cursor.expect_box(b"moof")?;
    let data_at = bytes.len().saturating_sub(cursor.left()).saturating_add(8);
    let mdat = usize::try_from(cursor.u32()?).map_err(|_| Mp4Error::TooLarge)?;
    if &cursor.array::<4>()? != b"mdat" {
        return Err(broken);
    }
    let data_end = mdat
        .checked_sub(8)
        .and_then(|length| data_at.checked_add(length))
        .filter(|end| *end <= MAX_FRAGMENT_BYTES)
        .ok_or(Mp4Error::Broken("mdat"))?;

    let traf = find(moof, b"traf")?;
    if find(traf, b"tfhd")? != [TFHD_FLAGS.to_be_bytes(), 1_u32.to_be_bytes()].concat() {
        return Err(broken);
    }
    let mut tfdt = Cursor::new(find(traf, b"tfdt")?);
    if tfdt.u32()? != 0x0100_0000 {
        return Err(broken);
    }
    let mut decode = start.get().saturating_add_unsigned(tfdt.u64()?);

    let mut trun = Cursor::new(find(traf, b"trun")?);
    let (form, count, offset) = (trun.u32()?, trun.u32()?, trun.u32()?);
    let count = usize::try_from(count)
        .ok()
        .filter(|count| (1..=MAX_FRAMES).contains(count))
        .ok_or(Mp4Error::Broken("trun"))?;
    if form != TRUN_FLAGS || offset != small(data_at) || trun.left() != count * FRAME_BYTES {
        return Err(Mp4Error::Broken("trun"));
    }
    let mut frames = Vec::with_capacity(count);
    let mut at = data_at;
    for number in 0..count {
        let (duration_micros, length, flags) = (trun.u32()?, trun.u32()?, trun.u32()?);
        let shift = i32::from_be_bytes(trun.array()?);
        let end = usize::try_from(length)
            .ok()
            .and_then(|length| at.checked_add(length))
            .filter(|end| *end <= data_end)
            .ok_or(Mp4Error::Broken("trun"))?;
        frames.push(Placed {
            time: UtcMicros::new(decode.saturating_add(i64::from(shift)))?,
            duration_micros,
            start: match (flags & NO_SYNC, number) {
                (0, 0) => first,
                (0, _) => StartPoint::Clean,
                _ => StartPoint::No,
            },
            loss_before: flags & LOSS != 0,
            data: at..end,
        });
        decode = decode.saturating_add(i64::from(duration_micros));
        at = end;
    }
    Ok(frames)
}

/// Eight bytes that, written over the beginning of a damaged fragment of this length, turn it into
/// a `free` box, so that players go on behind it.
pub fn free_header(length: u32) -> [u8; 8] {
    let [a, b, c, d] = length.to_be_bytes();
    [a, b, c, d, b'f', b'r', b'e', b'e']
}

#[cfg(test)]
mod tests;
