//! A folder that goes away again, and a small video that a player really shows.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bh_media::{Codec, Format, Frame, MediaTime, PictureSize, StartPoint, StreamConfig, UtcMicros};
use bh_model::id::{SensorId, ServerId, StreamId};

use crate::place::{PartKind, StreamKey};
use crate::reader::{Reader, Recorded};
use crate::storage::Storage;
use crate::writer::Writer;

pub const FRAME: i64 = 40_000;
/// 17 March 2030, 17:46:40.
pub const START: i64 = 1_900_000_000_000_000;

pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("bh-archive-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn utc(micros: i64) -> UtcMicros {
    UtcMicros::new(micros).unwrap()
}

/// The stream with this number.
pub fn key(number: u32) -> StreamKey {
    let id = |kind: u32| format!("{kind:08x}-0000-4000-8000-{number:012x}");
    StreamKey::new(&id(1), &id(2), &id(3)).unwrap()
}

/// The sound or metadata of the camera whose video has [`key`] with this number.
pub fn part_key(number: u32, part: PartKind) -> StreamKey {
    let video = key(number);
    let stream = format!("{:08x}-0000-4000-8000-{number:012x}", 10 + part as u32);
    StreamKey::of_part(
        &ServerId::parse(video.server()).unwrap(),
        &SensorId::parse(video.sensor()).unwrap(),
        &StreamId::parse(&stream).unwrap(),
        part,
    )
}

fn part_frame(
    config: &Arc<StreamConfig>,
    ticks: u64,
    arrival: i64,
    payload: Vec<u8>,
) -> Arc<Frame> {
    let media_time = MediaTime {
        ticks,
        rate: 8_000.try_into().unwrap(),
    };
    let start = StartPoint::Clean;
    let frame = Frame::new(config.clone(), start, media_time, utc(arrival), 0, payload);
    Arc::new(frame.unwrap())
}

pub fn sound_config() -> Arc<StreamConfig> {
    let format = Format::Sound {
        rate: 8_000,
        channels: 1,
    };
    Arc::new(StreamConfig::new(Codec::G711U, format, vec![]).unwrap())
}

/// A packet of 20 ms of G.711.
pub fn sound(config: &Arc<StreamConfig>, number: u32) -> Arc<Frame> {
    let ticks = 5_000 + u64::from(number) * 160;
    let arrival = START + i64::from(number) * 20_000;
    part_frame(config, ticks, arrival, vec![number.to_be_bytes()[3]; 160])
}

/// A document that came with the frame of this number. Its own time says nothing.
pub fn document(config: &Arc<StreamConfig>, number: u32) -> Arc<Frame> {
    let text = format!("<tt:MetadataStream n='{number}'/>");
    let arrival = START + i64::from(number) * FRAME;
    part_frame(config, u64::from(number % 7), arrival, text.into_bytes())
}

pub fn metadata_config() -> Arc<StreamConfig> {
    Arc::new(StreamConfig::new(Codec::OnvifMetadata, Format::Data, vec![]).unwrap())
}

/// Writes a unit bit by bit.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn bits(mut self, value: u32, count: u32) -> Self {
        self.0
            .extend((0..count).rev().map(|bit| (value >> bit) & 1 == 1));
        self
    }

    /// `ue(v)` in the standard.
    fn ue(self, value: u32) -> Self {
        let bits = 32 - (value + 1).leading_zeros();
        self.bits(0, bits - 1).bits(value + 1, bits)
    }

    fn align(mut self) -> Self {
        self.0.resize(self.0.len().next_multiple_of(8), false);
        self
    }

    /// Ends the unit, and puts in the bytes that keep a start code from appearing.
    fn unit(self, header: u8) -> Vec<u8> {
        let whole = self.bits(1, 1).align();
        let mut unit = vec![header];
        let mut zeros = 0;
        for eight in whole.0.chunks(8) {
            let byte = eight
                .iter()
                .fold(0_u8, |byte, bit| (byte << 1) | u8::from(*bit));
            if zeros >= 2 && byte <= 3 {
                unit.push(3);
                zeros = 0;
            }
            zeros = if byte == 0 { zeros + 1 } else { 0 };
            unit.push(byte);
        }
        unit
    }
}

/// H.264 baseline, 64 x 48. `level` makes another one, as when a camera's settings change.
pub fn config_of(level: u8) -> Arc<StreamConfig> {
    let sps = Bits::default()
        .bits(66, 8)
        .bits(0, 8)
        .bits(u32::from(level), 8)
        .ue(0)
        .ue(0)
        .ue(2)
        .ue(1)
        .bits(0, 1)
        .ue(3)
        .ue(2)
        .bits(0b1100, 4)
        .unit(0x67);
    let pps = Bits::default()
        .ue(0)
        .ue(0)
        .bits(0, 2)
        .ue(0)
        .ue(0)
        .ue(0)
        .bits(0, 3)
        .ue(0)
        .ue(0)
        .ue(0)
        .bits(0b100, 3)
        .unit(0x68);
    let format = Format::Picture(PictureSize::new(64, 48).unwrap());
    Arc::new(StreamConfig::new(Codec::H264, format, vec![sps, pps]).unwrap())
}

pub fn config() -> Arc<StreamConfig> {
    config_of(30)
}

/// A grey picture, plain samples without any coding, or one that repeats the picture before.
fn picture(number: u32, group: u32) -> Vec<u8> {
    let in_group = number % group;
    let unit = if in_group == 0 {
        let grey = 40 + (number / group * 24) % 180;
        let mut bits = Bits::default()
            .ue(0)
            .ue(7)
            .ue(0)
            .bits(0, 4)
            .ue(number / group % 2)
            .bits(0, 2)
            .ue(0)
            .ue(1);
        for block in 0..12 {
            bits = bits.ue(25).align();
            for _ in 0..256 {
                bits = bits.bits(grey + block, 8);
            }
            for _ in 0..128 {
                bits = bits.bits(128, 8);
            }
        }
        bits.unit(0x65)
    } else {
        Bits::default()
            .ue(0)
            .ue(5)
            .ue(0)
            .bits(in_group % 16, 4)
            .bits(0, 3)
            .ue(0)
            .ue(1)
            .ue(12)
            .unit(0x41)
    };
    let mut frame = u32::try_from(unit.len()).unwrap().to_be_bytes().to_vec();
    frame.extend(unit);
    frame
}

/// The frame with this number at 25 a second, a start point every `group`, arrived in time.
pub fn frame_of(config: &Arc<StreamConfig>, number: u32, group: u32) -> Arc<Frame> {
    let start = if number.is_multiple_of(group) {
        StartPoint::Clean
    } else {
        StartPoint::No
    };
    let since = i64::from(number) * FRAME;
    let media_time = MediaTime {
        ticks: 7_000_000 + u64::from(number) * 3_600,
        rate: 90_000.try_into().unwrap(),
    };
    let payload = picture(number, group);
    let frame = Frame::new(
        config.clone(),
        start,
        media_time,
        utc(START + since),
        0,
        payload,
    );
    Arc::new(frame.unwrap())
}

/// A writer that took the frames of these numbers, a start point every 25.
pub fn record(storage: &Arc<Storage>, stream: u32, numbers: Range<u32>) -> Writer {
    let mut writer = storage.writer(key(stream));
    let config = config();
    for number in numbers {
        writer.write(&frame_of(&config, number, 25)).unwrap();
    }
    writer
}

/// When the frame with this number is shown.
pub fn shown(number: u32) -> UtcMicros {
    utc(START + i64::from(number) * FRAME)
}

/// Everything from the reader's place on.
pub fn read_all(reader: &mut Reader) -> Vec<Recorded> {
    std::iter::from_fn(|| reader.read().unwrap()).collect()
}

/// The video files under a folder, sorted by name.
pub fn files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else if path.extension().is_some_and(|end| end == "mp4") {
            found.push(path);
        }
    }
    found.sort();
    found
}
