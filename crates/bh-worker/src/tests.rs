use std::sync::Arc;

use bh_media::{Codec, Format, PictureSize, StreamConfig, UtcMicros};
use bh_model::error::ApiError;
use bh_motion::{Grey, Seen, Settings};

use super::*;
use crate::streams::{Pictures, Stream};

/// A decoder whose picture has the brightness that the payload says; 0 cannot be decoded, and 1
/// gives no picture yet.
struct Played(Vec<u8>);

impl Pictures for Played {
    fn feed(&mut self, payload: &[u8], _: bool) -> Result<Option<Grey<'_>>, ApiError> {
        match payload {
            [0, ..] => return Err(ApiError::new("decode.broken", "Broken.")),
            [1, ..] => return Ok(None),
            [brightness, ..] => self.0 = vec![*brightness; 64 * 36],
            [] => {}
        }
        Ok(Some(Grey {
            data: &self.0,
            width: 64,
            height: 36,
            stride: 64,
        }))
    }
}

fn stream() -> Stream<'static> {
    let mut stream = Stream::default();
    stream.set_up(Ok(Box::new(Played(Vec::new()))));
    stream
}

fn value(seen: Result<Option<Seen>, ApiError>) -> Option<u8> {
    seen.unwrap().map(|seen| seen.value)
}

#[test]
fn only_due_pictures_are_compared_and_a_late_one_counts() {
    let mut stream = stream();
    // Nothing before the first key frame.
    assert_eq!(value(stream.feed(&[9], false, true)), None);
    assert_eq!(value(stream.feed(&[50], true, true)), Some(0));
    // Bright for a moment that is not looked at.
    assert_eq!(value(stream.feed(&[200], false, false)), None);
    assert_eq!(value(stream.feed(&[50], false, true)), Some(0));
    // The decoder needs one frame more.
    assert_eq!(value(stream.feed(&[1], false, true)), None);
    assert_eq!(value(stream.feed(&[200], false, false)), Some(100));
    stream.forget();
    assert_eq!(value(stream.feed(&[9], false, true)), None);
    assert_eq!(value(stream.feed(&[9], true, true)), Some(0));
}

#[test]
fn what_cannot_be_decoded_is_said_once() {
    let mut stream = stream();
    let mut said = 0;
    for _ in 0..20 {
        said += u32::from(stream.feed(&[0], true, true).is_err());
    }
    assert_eq!(said, 1);
    assert_eq!(value(stream.feed(&[50], true, true)), Some(0));
    assert_eq!(value(stream.feed(&[0], false, true)), None);
    // Up to the next key frame nothing is believed.
    assert_eq!(value(stream.feed(&[200], false, true)), None);

    stream.set_up(Err(ApiError::new("decode.no", "No.")));
    assert!(stream.feed(&[50], true, true).is_err());
    assert_eq!(value(stream.feed(&[50], true, true)), None);
}

/// A message in the form of `bh-worker-link`.
fn message(kind: u8, flags: u8, stream: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![kind, flags];
    bytes.extend(stream.to_be_bytes());
    bytes.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
    bytes.extend(body);
    bytes
}

#[test]
fn it_answers_what_it_is_told() {
    let format = Format::Picture(PictureSize::new(640, 360).unwrap());
    let config = Arc::new(StreamConfig::new(Codec::H264, format, vec![vec![0x67]]).unwrap());
    let mut body = Vec::new();
    for part in [&640_u32.to_be_bytes()[..], &360_u32.to_be_bytes()] {
        body.extend(part);
    }
    for part in [&b"h264"[..], &[0x67]] {
        body.extend(u32::try_from(part.len()).unwrap().to_be_bytes());
        body.extend(part);
    }
    let frame = |at: i64, brightness: u8| {
        let body = [&at.to_be_bytes()[..], &[brightness]].concat();
        message(3, 0b11, 4, &body)
    };
    let input = [
        message(1, 0, 4, &[50, 60]),
        message(2, 0, 4, &body),
        frame(1_000, 50),
        frame(2_000, 200),
        message(5, 0, 4, &[]),
    ]
    .concat();
    let mut output = Vec::new();
    let expected = config.clone();
    serve(&mut input.as_slice(), &mut output, &move |config| {
        assert_eq!(*config, *expected);
        Ok(Box::new(Played(Vec::new())))
    })
    .unwrap();

    let at = |micros| UtcMicros::new(micros).unwrap();
    let mut all = Vec::new();
    let settings = Settings {
        sensitivity: 50,
        threshold: 60,
    };
    let mut detector = bh_motion::Detector::default();
    let (dark, bright) = (vec![50; 64 * 36], vec![200; 64 * 36]);
    let grey = |data| Grey {
        data,
        width: 64,
        height: 36,
        stride: 64,
    };
    detector.feed(grey(&dark), settings);
    let seen = detector.feed(grey(&bright), settings);
    assert!(seen.is_motion);
    for told in [
        Told::Hello(Ok(())),
        Told::Busy(4),
        Told::Done(4),
        Told::Busy(4),
        Told::Seen(4, at(1_000), Seen::NOTHING),
        Told::Done(4),
        Told::Busy(4),
        Told::Seen(4, at(2_000), seen),
        Told::Done(4),
    ] {
        told.write(&mut all).unwrap();
    }
    assert_eq!(output, all);
}
