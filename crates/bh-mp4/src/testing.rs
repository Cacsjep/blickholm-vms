//! Real parameter sets for the tests.

use std::sync::Arc;

use bh_media::{Codec, Format, PictureSize, StreamConfig, UtcMicros};

/// High profile, 1280 x 720.
pub const H264_SPS: &[u8] = &[
    0x67, 0x64, 0x00, 0x1f, 0xac, 0xd9, 0x40, 0x50, 0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00,
    0x10, 0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83, 0x19, 0x60,
];
pub const H264_PPS: &[u8] = &[0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0];
pub const H265_VPS: &[u8] = &[0x40, 0x01, 0x0c, 0x01, 0xff, 0xff];
/// Main profile, level 3.1, 1280 x 720.
pub const H265_SPS: &[u8] = &[
    0x42, 0x01, 0x01, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03,
    0x00, 0x5d, 0xa0, 0x02, 0x80, 0x80, 0x2d, 0x16,
];
pub const H265_PPS: &[u8] = &[0x44, 0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40];

pub fn config(codec: Codec, sets: &[&[u8]]) -> Arc<StreamConfig> {
    let format = Format::Picture(PictureSize::new(1280, 720).unwrap());
    let sets = sets.iter().map(|set| set.to_vec()).collect();
    Arc::new(StreamConfig::new(codec, format, sets).unwrap())
}

pub fn h264() -> Arc<StreamConfig> {
    config(Codec::H264, &[H264_SPS, H264_PPS])
}

pub fn h265() -> Arc<StreamConfig> {
    config(Codec::H265, &[H265_VPS, H265_SPS, H265_PPS])
}

pub fn sound(codec: Codec, rate: u32, channels: u8, sets: &[&[u8]]) -> Arc<StreamConfig> {
    let format = Format::Sound { rate, channels };
    let sets = sets.iter().map(|set| set.to_vec()).collect();
    Arc::new(StreamConfig::new(codec, format, sets).unwrap())
}

pub fn metadata() -> Arc<StreamConfig> {
    Arc::new(StreamConfig::new(Codec::OnvifMetadata, Format::Data, vec![]).unwrap())
}

/// One of each kind that can be recorded.
pub fn every_kind() -> [Arc<StreamConfig>; 7] {
    [
        h264(),
        h265(),
        sound(Codec::G711A, 8_000, 1, &[]),
        sound(Codec::G711U, 16_000, 2, &[]),
        sound(Codec::Aac, 16_000, 1, &[&[0x14, 0x08]]),
        sound(Codec::Opus, 48_000, 2, &[]),
        metadata(),
    ]
}

pub fn utc(micros: i64) -> UtcMicros {
    UtcMicros::new(micros).unwrap()
}
