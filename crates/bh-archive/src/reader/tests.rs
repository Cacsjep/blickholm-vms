use super::*;
use crate::testing::{Folder, files, frame_of, key, read_all, record, shown, utc};

/// Frames 0 to 99, a pause, and 500 to 599.
fn recorded_twice(folder: &Folder) -> Arc<Storage> {
    let storage = Storage::open(folder.path()).unwrap();
    let mut writer = record(&storage, 1, 0..100);
    writer.pause(GapReason::NoMotion).unwrap();
    let config = crate::testing::config();
    for number in 500..600 {
        writer.write(&frame_of(&config, number, 25)).unwrap();
    }
    writer.finish(GapReason::Disabled).unwrap();
    storage
}

#[test]
fn every_moment_leads_to_the_start_point_before_it() {
    let folder = Folder::new();
    let storage = recorded_twice(&folder);
    let mut reader = storage.reader(key(1));
    for number in (0..100).chain(500..600) {
        let start = number / 25 * 25;
        for late in [0, 39_999] {
            let at = utc(shown(number).get() + late);
            assert_eq!(reader.seek(at).unwrap(), Found::At(shown(start)));
        }
        let first = reader.read().unwrap().unwrap();
        assert_eq!((first.time, first.start), (shown(start), StartPoint::Clean));
    }
}

#[test]
fn a_moment_without_a_recording_names_its_neighbours() {
    let folder = Folder::new();
    let storage = recorded_twice(&folder);
    let mut reader = storage.reader(key(1));
    let cases = [
        (utc(5), None, None, Some(shown(0))),
        (
            shown(300),
            Some(GapReason::NoMotion),
            Some(shown(100)),
            Some(shown(500)),
        ),
        (
            shown(9_000),
            Some(GapReason::Disabled),
            Some(shown(600)),
            None,
        ),
    ];
    for (at, reason, before, after) in cases {
        let gap = Found::Gap {
            reason,
            before,
            after,
        };
        assert_eq!(reader.seek(at).unwrap(), gap);
    }
    let mut other = storage.reader(key(2));
    assert!(matches!(
        other.seek(shown(0)).unwrap(),
        Found::Gap { after: None, .. }
    ));
    assert_eq!(other.read().unwrap(), None);
    assert_eq!(other.step(Direction::Back).unwrap(), None);
    assert_eq!(other.key_frame().unwrap(), None);
}

#[test]
fn steps_go_from_start_point_to_start_point_across_gaps_and_files() {
    let folder = Folder::new();
    let storage = recorded_twice(&folder);
    record(&storage, 1, 1_000..1_050)
        .finish(GapReason::Disabled)
        .unwrap();
    let mut reader = storage.reader(key(1));
    reader.seek(shown(510)).unwrap();
    let mut step = |direction| reader.step(direction).unwrap();
    for expected in [75, 50, 25, 0] {
        assert_eq!(step(Direction::Back), Some(shown(expected)));
    }
    assert_eq!(step(Direction::Back), None);
    for expected in [25, 50, 75, 500, 525, 550, 575, 1_000, 1_025] {
        assert_eq!(step(Direction::Forward), Some(shown(expected)));
    }
    assert_eq!(step(Direction::Forward), None);
    assert_eq!(step(Direction::Back), Some(shown(1_000)));
    assert_eq!(step(Direction::Back), Some(shown(575)));

    // The picture alone, and then the same by reading on.
    let picture = reader.key_frame().unwrap().unwrap();
    let frame = frame_of(&picture.config, 575, 25);
    assert_eq!(picture.time, shown(575));
    assert!(picture.data == frame.payload());
    assert_eq!(reader.read().unwrap(), Some(picture));
    let read = read_all(&mut reader);
    assert_eq!(read.len(), 24 + 50);
    assert_eq!(read[24].gap_before, Some(GapReason::Disabled));
}

#[test]
fn a_damaged_part_is_left_out() {
    let folder = Folder::new();
    let storage = recorded_twice(&folder);
    let path = &files(folder.path())[0];
    let mut bytes = std::fs::read(path).unwrap();
    // In the picture of the second start point; each is about 4.6 KB.
    bytes[8_000] ^= 0xff;
    std::fs::write(path, bytes).unwrap();
    let mut reader = storage.reader(key(1));
    reader.seek(shown(0)).unwrap();
    let read = read_all(&mut reader);
    assert_eq!(read.len(), 175);
    assert_eq!(
        (read[25].time, read[25].gap_before),
        (shown(50), Some(GapReason::Damaged))
    );
}
