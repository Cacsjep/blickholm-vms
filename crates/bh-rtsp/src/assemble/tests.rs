use super::*;
use crate::rtp;
use crate::testing::{H264_PPS, H265_SPS, h264_sps, rtp as packet};
use bh_media::{Format, PictureSize};

const KEY: &[u8] = &[0x65, 0x88, 1];
const DELTA: &[u8] = &[0x41, 0x9a, 2];

struct Stream {
    assembler: Assembler,
    clock: i64,
}

impl Stream {
    fn new(codec: Codec) -> Self {
        let rate = NonZeroU32::new(90_000).unwrap();
        Self {
            assembler: Assembler::new(codec, rate, None),
            clock: 0,
        }
    }

    /// Each packet arrives a microsecond after the one before.
    fn feed(&mut self, sequence: u16, timestamp: u32, marker: bool, payload: &[u8]) -> Vec<Frame> {
        self.clock += 1;
        let bytes = packet(sequence, timestamp, marker, payload);
        let now = UtcMicros::new(self.clock).unwrap();
        self.assembler.packet(&rtp::parse(&bytes).unwrap(), now)
    }

    /// Parameter sets and a key frame, in the packets 0 to 2.
    fn begin(&mut self) -> Frame {
        assert!(self.feed(0, 100, false, &h264_sps(640, 360)).is_empty());
        assert!(self.feed(1, 100, false, &H264_PPS).is_empty());
        self.feed(2, 100, true, KEY).remove(0)
    }
}

fn payload(units: &[&[u8]]) -> Vec<u8> {
    row(units)
}

#[test]
fn a_key_frame_and_what_follows() {
    let mut stream = Stream::new(Codec::H264);
    let key = stream.begin();
    assert_eq!(key.start(), StartPoint::Clean);
    assert_eq!(key.payload(), payload(&[KEY]));
    assert_eq!(key.arrival().get(), 1);
    let size = PictureSize::new(640, 360).unwrap();
    assert_eq!(key.config().format(), Format::Picture(size));
    assert_eq!(key.config().parameter_sets().len(), 2);

    // Two slices, the second with the marker.
    assert!(stream.feed(3, 3_700, false, DELTA).is_empty());
    let next = stream.feed(4, 3_700, true, &[0x41, 0x40]).remove(0);
    assert_eq!(next.payload(), payload(&[DELTA, &[0x41, 0x40]]));
    assert_eq!(next.start(), StartPoint::No);
    assert_eq!(next.media_time().ticks - key.media_time().ticks, 3_600);
    assert!(Arc::ptr_eq(next.config(), key.config()));
}

#[test]
fn the_first_frame_is_a_key_frame() {
    let mut stream = Stream::new(Codec::H264);
    assert!(stream.feed(0, 1, true, DELTA).is_empty());
    assert_eq!(stream.assembler.left_out, 1);
    stream.assembler.restart();
    stream.begin();
    assert_eq!(stream.feed(3, 200, true, DELTA).len(), 1);
    stream.assembler.need_key_frame();
    assert!(stream.feed(4, 300, true, DELTA).is_empty());
    assert_eq!(stream.feed(5, 400, true, KEY).len(), 1);
}

#[test]
fn without_parameter_sets_nothing_can_be_decoded() {
    let mut stream = Stream::new(Codec::H264);
    assert!(stream.feed(0, 1, true, KEY).is_empty());
    assert!(stream.assembler.unreadable);
}

#[test]
fn a_camera_may_leave_out_the_marker_or_set_it_too_often() {
    let mut stream = Stream::new(Codec::H264);
    assert!(stream.feed(0, 1, true, &h264_sps(640, 360)).is_empty());
    assert!(stream.feed(1, 1, true, &H264_PPS).is_empty());
    assert!(stream.feed(2, 1, false, KEY).is_empty());
    let both = stream.feed(3, 2, true, DELTA);
    let starts: Vec<StartPoint> = both.iter().map(Frame::start).collect();
    assert_eq!(starts, [StartPoint::Clean, StartPoint::No]);
}

#[test]
fn a_picture_with_a_hole_is_not_given_out() {
    let mut stream = Stream::new(Codec::H264);
    stream.begin();
    // In pieces, the middle one is missing.
    stream.feed(3, 200, false, &[0x7c, 0x81, 0x9a]);
    assert!(stream.feed(5, 200, true, &[0x7c, 0x41, 1]).is_empty());
    // The first slice is missing, a second one came.
    assert!(stream.feed(7, 300, true, &[0x41, 0x40]).is_empty());
    let next = stream.feed(8, 400, true, DELTA).remove(0);
    // Two that never came, two pictures thrown away.
    assert_eq!(next.lost_before(), 4);
    assert_eq!(stream.assembler.lost_ever, 2);
    // Between two pictures: the next one has its beginning.
    let next = stream.feed(12, 500, true, DELTA).remove(0);
    assert_eq!(next.lost_before(), 3);
    assert_eq!(stream.feed(13, 600, true, DELTA).remove(0).lost_before(), 0);
}

#[test]
fn changed_parameter_sets_make_a_new_configuration() {
    let mut stream = Stream::new(Codec::H264);
    let first = stream.begin();
    let mut again = |sequence: u16, sps: Vec<u8>| {
        stream.feed(sequence, sequence.into(), false, &sps);
        stream
            .feed(sequence + 1, sequence.into(), true, KEY)
            .remove(0)
    };
    let same = again(3, h264_sps(640, 360));
    assert!(Arc::ptr_eq(first.config(), same.config()));
    let other = again(5, h264_sps(1280, 720));
    let size = PictureSize::new(1280, 720).unwrap();
    assert_eq!(other.config().format(), Format::Picture(size));
}

#[test]
fn a_new_source_begins_anew() {
    let mut stream = Stream::new(Codec::H264);
    let key = stream.begin();
    let mut other = packet(900, 5, true, KEY);
    other[11] = 8;
    let now = UtcMicros::new(9).unwrap();
    let frame = stream
        .assembler
        .packet(&rtp::parse(&other).unwrap(), now)
        .remove(0);
    assert_eq!(frame.lost_before(), 0);
    assert!(frame.media_time().ticks > key.media_time().ticks);
}

#[test]
fn h265_with_an_open_start() {
    let mut stream = Stream::new(Codec::H265);
    let mut sets = vec![0x60, 1, 0, 3, 0x40, 1, 9, 0, 24];
    sets.extend(H265_SPS);
    sets.extend([0, 3, 0x44, 1, 9]);
    assert!(stream.feed(0, 1, false, &sets).is_empty());
    let frame = stream.feed(1, 1, true, &[0x2a, 1, 0x80]).remove(0);
    assert_eq!(frame.start(), StartPoint::Open);
    assert_eq!(frame.payload(), payload(&[&[0x2a, 1, 0x80]]));
    let size = PictureSize::new(1280, 720).unwrap();
    assert_eq!(frame.config().format(), Format::Picture(size));
}

#[test]
fn any_packets_end_without_a_panic() {
    let mut seed = 7_u32;
    let mut random = |below: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % below
    };
    for codec in [Codec::H264, Codec::H265] {
        let mut stream = Stream::new(codec);
        for _ in 0..20_000 {
            let payload: Vec<u8> = (0..random(12)).map(|_| random(256) as u8).collect();
            let (sequence, time) = (random(4) as u16, random(3));
            let marker = random(2) == 1;
            for frame in stream.feed(sequence, time, marker, &payload) {
                assert!(!frame.payload().is_empty());
            }
        }
    }
}
