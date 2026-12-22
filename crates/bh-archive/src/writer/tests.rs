use std::path::Path;

use super::*;
use crate::reader::{Found, Recorded};
use crate::storage::Loaded;
use crate::testing::{
    Folder, config, config_of, files, frame_of, key, read_all, record, shown, utc,
};
use crate::timeline::SpanKind;

/// A second start of the service.
fn opened(root: &Path) -> (Arc<Storage>, Loaded) {
    let storage = Storage::open(root).unwrap();
    let loaded = storage.load().unwrap();
    (storage, loaded)
}

fn check(read: &[Recorded], numbers: impl IntoIterator<Item = u32>) {
    let config = config();
    let numbers: Vec<u32> = numbers.into_iter().collect();
    assert_eq!(read.len(), numbers.len());
    for (read, number) in read.iter().zip(numbers) {
        let frame = frame_of(&config, number, 25);
        assert_eq!(read.time, shown(number));
        assert_eq!(read.start, frame.start());
        assert_eq!(read.config, config);
        assert!(read.data == frame.payload(), "{number}");
    }
}

#[test]
fn frames_come_back_as_they_were() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    record(&storage, 1, 0..130)
        .finish(GapReason::Disabled)
        .unwrap();
    let size = files(folder.path())[0].metadata().unwrap().len();
    assert_eq!(storage.bytes(), size);

    let (again, loaded) = opened(folder.path());
    assert_eq!(loaded, Loaded::default());
    assert_eq!(again.bytes(), size);
    for storage in [storage, again] {
        assert_eq!(storage.streams(), [key(1)]);
        let mut reader = storage.reader(key(1));
        assert_eq!(reader.seek(shown(0)).unwrap(), Found::At(shown(0)));
        let read = read_all(&mut reader);
        check(&read, 0..130);
        assert!(read.iter().all(|frame| frame.duration_micros == 40_000));
        assert!(read.iter().all(|frame| frame.gap_before.is_none()));
    }
}

#[test]
fn what_is_being_recorded_can_be_read() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    let mut writer = record(&storage, 1, 0..130);
    let mut reader = storage.reader(key(1));
    assert!(matches!(reader.seek(shown(10)).unwrap(), Found::Gap { .. }));
    writer
        .tick_at(Instant::now() + Duration::from_secs(9))
        .unwrap();
    assert_eq!(reader.seek(shown(10)).unwrap(), Found::At(shown(0)));
    check(&read_all(&mut reader), 0..125);
    writer.finish(GapReason::Disabled).unwrap();
    check(&read_all(&mut reader), 125..130);
}

#[test]
fn a_segment_ends_at_a_start_point_after_its_time() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    let mut writer = storage.writer(key(1));
    let config = config();
    // One start point a second.
    let numbers: Vec<u32> = (0..1_300).map(|second| second * 25).collect();
    for number in &numbers {
        writer.write(&frame_of(&config, *number, 25)).unwrap();
    }
    writer.finish(GapReason::Disabled).unwrap();
    assert!((3..=4).contains(&files(folder.path()).len()));
    let spans = storage.timeline(&key(1), utc(0), shown(100_000));
    assert_eq!(spans.len(), 1, "{spans:?}");
    let mut reader = storage.reader(key(1));
    reader.seek(shown(0)).unwrap();
    let read = read_all(&mut reader);
    check(&read, numbers);
    assert!(read.iter().all(|frame| frame.gap_before.is_none()));
}

#[test]
fn another_decoder_set_up_begins_another_file() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    let mut writer = record(&storage, 1, 0..50);
    let other = config_of(31);
    for number in 50..100 {
        writer.write(&frame_of(&other, number, 25)).unwrap();
    }
    // The same content in another place is no change.
    writer.write(&frame_of(&config_of(31), 100, 25)).unwrap();
    writer.finish(GapReason::Disabled).unwrap();
    assert_eq!(files(folder.path()).len(), 2);
    let mut reader = storage.reader(key(1));
    reader.seek(shown(0)).unwrap();
    let read = read_all(&mut reader);
    assert_eq!(read.len(), 101);
    assert_eq!((&read[49].config, &read[50].config), (&config(), &other));
    assert!(Arc::ptr_eq(&read[50].config, &read[100].config));
    assert_eq!(read[50].gap_before, None);
}

#[test]
fn a_pause_is_a_gap_in_the_same_file() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    let mut writer = record(&storage, 1, 0..50);
    writer.pause(GapReason::NoMotion).unwrap();
    let config = config();
    // No start point yet: these are left out.
    for number in 248..250 {
        let need = writer.write(&frame_of(&config, number, 25)).unwrap();
        assert_eq!(need, Need::StartPoint);
    }
    for number in 250..300 {
        let need = writer.write(&frame_of(&config, number, 25)).unwrap();
        assert_eq!(need, Need::Nothing);
    }
    writer.finish(GapReason::StreamLost).unwrap();
    assert_eq!(files(folder.path()).len(), 1);

    let (again, _) = opened(folder.path());
    for storage in [storage, again] {
        let spans: Vec<_> = storage
            .timeline(&key(1), utc(0), shown(1_000))
            .iter()
            .map(|span| (span.from, span.to, span.kind))
            .collect();
        let gap = SpanKind::Gap(Some(GapReason::NoMotion));
        assert_eq!(
            spans,
            [
                (shown(0), shown(50), SpanKind::Recorded),
                (shown(50), shown(250), gap),
                (shown(250), shown(300), SpanKind::Recorded),
            ]
        );
        let mut reader = storage.reader(key(1));
        reader.seek(shown(0)).unwrap();
        let read = read_all(&mut reader);
        check(&read, (0..50).chain(250..300));
        assert_eq!(read[50].gap_before, Some(GapReason::NoMotion));
    }
}

#[test]
fn an_unfinished_writer_closes_its_file() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    drop(record(&storage, 1, 0..30));
    let (again, loaded) = opened(folder.path());
    assert_eq!(loaded.repaired, 0);
    let mut reader = again.reader(key(1));
    reader.seek(shown(0)).unwrap();
    check(&read_all(&mut reader), 0..30);
}

/// Not a check but a file for a player: 10 seconds, a grey that changes every second.
#[test]
fn a_file_for_a_player() {
    if std::env::var_os("BH_KEEP_TEST_FILES").is_none() {
        return;
    }
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    record(&storage, 1, 0..250)
        .finish(GapReason::Disabled)
        .unwrap();
    let kept = std::env::temp_dir().join("bh-archive-player.mp4");
    std::fs::copy(&files(folder.path())[0], &kept).unwrap();
    println!("{}", kept.display());
}
