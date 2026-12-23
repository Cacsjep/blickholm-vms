//! Frames for the tests of this crate.

use std::sync::Arc;

use bh_media::{Codec, Format, Frame, MediaTime, PictureSize, StartPoint, StreamConfig, UtcMicros};

pub const START: i64 = 1_900_000_000_000_000;

/// The set-up of a camera with this number.
pub fn config(number: u8) -> Arc<StreamConfig> {
    let format = Format::Picture(PictureSize::new(640, 360).unwrap());
    let sets = vec![vec![0x67, 66, 0, 30, number], vec![0x68, 1]];
    Arc::new(StreamConfig::new(Codec::H264, format, sets).unwrap())
}

/// At 25 pictures a second.
pub fn frame(number: u32, is_key: bool) -> Arc<Frame> {
    frame_of(number, is_key, if is_key { 0x65 } else { 0x41 })
}

/// With this first byte of its one slice.
pub fn frame_of(number: u32, is_key: bool, header: u8) -> Arc<Frame> {
    of_config(config(1), number, is_key, header)
}

pub fn of_config(config: Arc<StreamConfig>, number: u32, is_key: bool, header: u8) -> Arc<Frame> {
    let start = if is_key {
        StartPoint::Clean
    } else {
        StartPoint::No
    };
    let media_time = MediaTime {
        ticks: u64::from(number) * 3_600,
        rate: 90_000.try_into().unwrap(),
    };
    let arrival = UtcMicros::new(START + i64::from(number) * 40_000).unwrap();
    let payload = vec![0, 0, 0, 3, header, 1, 2];
    Arc::new(Frame::new(config, start, media_time, arrival, 0, payload).unwrap())
}
