use super::*;
use crate::testing::utc;

const BASE: i64 = 1_900_000_000_000_000;

/// Milliseconds after the base.
fn at(ms: i64) -> UtcMicros {
    utc(BASE + ms * 1_000)
}

fn samples(times: &[i64], first: StartPoint) -> Vec<Sample<'static>> {
    let data: [&[u8]; 3] = [&[0, 0, 0, 1, 5], &[0, 0, 0, 2, 1, 2], &[0, 0, 0, 1, 9]];
    times
        .iter()
        .enumerate()
        .map(|(number, time)| Sample {
            time: at(*time),
            start: if number == 0 { first } else { StartPoint::No },
            loss_before: number == 1,
            data: data[number % 3],
        })
        .collect()
}

fn check(written: &Fragment, samples: &[Sample<'_>]) -> Vec<Placed> {
    let placed = read_fragment(&written.bytes, at(0), samples[0].start).unwrap();
    assert_eq!(placed.len(), samples.len());
    for (placed, sample) in placed.iter().zip(samples) {
        assert_eq!(placed.time, sample.time);
        assert_eq!(placed.start, sample.start);
        assert_eq!(placed.loss_before, sample.loss_before);
        assert_eq!(&written.bytes[placed.data.clone()], sample.data);
    }
    placed
}

#[test]
fn frames_come_back_as_they_were() {
    let mut writer = FragmentWriter::new(at(0));
    let given = samples(&[0, 40, 80], StartPoint::Clean);
    let first = writer.write(&given, at(120)).unwrap();
    let placed = check(&first, &given);
    assert!(placed.iter().all(|frame| frame.duration_micros == 40_000));
    assert_eq!((first.start, first.duration_micros), (at(0), 120_000));
    assert_eq!((first.frames, first.first_shown_after), (3, 0));
    // One read of this length gives the first picture.
    let end = usize::try_from(first.first_picture_end).unwrap();
    let part = read_fragment(&first.bytes[..end], at(0), StartPoint::Clean).unwrap();
    assert_eq!(part[0].data.end, end);

    let given = samples(&[120, 160], StartPoint::No);
    let second = writer.write(&given, at(200)).unwrap();
    check(&second, &given);
    assert_eq!(second.start, at(120));
}

#[test]
fn frames_shown_in_another_order_keep_their_times() {
    let mut writer = FragmentWriter::new(at(0));
    // A cut in the middle of a group: the second fragment begins with pictures shown earlier.
    let given = samples(&[0, 120, 40, 80, 240], StartPoint::Clean);
    check(&writer.write(&given, at(280)).unwrap(), &given);
    let given = samples(&[160, 200, 360, 280, 320], StartPoint::No);
    check(&writer.write(&given, at(400)).unwrap(), &given);
    // An open start: two pictures decoded after it are shown before it.
    let given = samples(&[480, 400, 440], StartPoint::Open);
    let open = writer.write(&given, at(520)).unwrap();
    check(&open, &given);
    assert_eq!((open.start, open.first_shown_after), (at(400), 80_000));
}

#[test]
fn equal_times_are_still_decoded_one_after_the_other() {
    let mut writer = FragmentWriter::new(at(0));
    let given = samples(&[0, 0, 0], StartPoint::Clean);
    let placed = check(&writer.write(&given, at(0)).unwrap(), &given);
    assert!(placed.iter().all(|frame| frame.duration_micros == 1));
}

#[test]
fn what_does_not_fit_is_refused() {
    let mut writer = FragmentWriter::new(at(0));
    assert_eq!(writer.write(&[], at(0)), Err(Mp4Error::Empty));
    let many = samples(&[0; MAX_FRAMES + 1], StartPoint::Clean);
    assert_eq!(writer.write(&many, at(0)), Err(Mp4Error::TooLarge));
    let far = samples(&[0, 5_000_000], StartPoint::Clean);
    assert_eq!(writer.write(&far, at(5_000_040)), Err(Mp4Error::BadTime));
}

#[test]
fn hostile_bytes_are_refused_without_a_panic() {
    let given = samples(&[0, 40, 80], StartPoint::Clean);
    let good = FragmentWriter::new(at(0))
        .write(&given, at(120))
        .unwrap()
        .bytes;
    let head = MOOF_BYTES + 3 * FRAME_BYTES + 8;
    for end in 0..head {
        assert!(read_fragment(&good[..end], at(0), StartPoint::Clean).is_err());
    }
    for at_byte in 0..head {
        for value in [0, 1, 0x7f, 0xff] {
            let mut bytes = good.clone();
            bytes[at_byte] = value;
            if let Ok(frames) = read_fragment(&bytes, at(0), StartPoint::Clean) {
                assert!(frames.iter().all(|frame| frame.data.end <= bytes.len()));
            }
        }
    }
}

#[test]
fn a_free_box_covers_the_fragment() {
    let given = samples(&[0, 40], StartPoint::Clean);
    let mut bytes = FragmentWriter::new(at(0))
        .write(&given, at(80))
        .unwrap()
        .bytes;
    let length = u32::try_from(bytes.len()).unwrap();
    bytes[..8].copy_from_slice(&free_header(length));
    let (kind, content) = Cursor::new(&bytes).next_box().unwrap();
    assert_eq!((&kind, content.len() + 8), (b"free", bytes.len()));
}
