use super::*;
use crate::place::PartKind;
use crate::reader::Found;
use crate::testing::{Folder, files, key, part_key, record, shown, sound, sound_config, utc};
use bh_mp4::GapReason;

/// Frames a day.
const A_DAY: u32 = 2_160_000;

const EMPTY_DISK: Space = Space {
    total: 1 << 40,
    free: 1 << 39,
};

const ALL: Keep = Keep {
    days: 30,
    limit: None,
    reserve: None,
};

/// Two seconds on each of four days, by turns of two streams.
fn four_days(folder: &Folder) -> Arc<Storage> {
    let storage = Storage::open(folder.path()).unwrap();
    for day in 0..4 {
        let first = day * A_DAY;
        record(&storage, day % 2 + 1, first..first + 50)
            .finish(GapReason::NoMotion)
            .unwrap();
    }
    storage
}

fn days_left(storage: &Storage) -> Vec<u32> {
    (0..4)
        .filter(|day| {
            let at = shown(day * A_DAY);
            let spans = storage.timeline(&key(day % 2 + 1), at, utc(at.get() + 1_000));
            spans
                .iter()
                .any(|span| span.kind == crate::timeline::SpanKind::Recorded)
        })
        .collect()
}

#[test]
fn what_is_over_its_days_goes() {
    let folder = Folder::new();
    let storage = four_days(&folder);
    let keep = Keep { days: 2, ..ALL };
    let now = shown(3 * A_DAY + A_DAY / 2);
    let kept = storage.keep_with(&keep, &[], now, EMPTY_DISK).unwrap();
    assert_eq!((kept.deleted, kept.early, kept.more), (2, 0, false));
    assert_eq!(days_left(&storage), [2, 3]);
    assert_eq!(files(folder.path()).len(), 2);
    assert!(storage.keep(&ALL, &[], now).is_ok());
}

#[test]
fn the_oldest_goes_first_over_all_streams() {
    let folder = Folder::new();
    let storage = four_days(&folder);
    let now = shown(3 * A_DAY + 100);
    let keep = Keep {
        limit: Some(storage.bytes() / 2 + 1_000),
        ..ALL
    };
    let kept = storage.keep_with(&keep, &[], now, EMPTY_DISK).unwrap();
    assert_eq!((kept.deleted, kept.early), (2, 2));
    assert_eq!(days_left(&storage), [2, 3]);
    // The free reserve does the same.
    let full = Space {
        total: 1 << 40,
        free: 0,
    };
    let keep = Keep {
        reserve: Some(1),
        ..ALL
    };
    storage.keep_with(&keep, &[], now, full).unwrap();
    assert_eq!(days_left(&storage), [3]);
    // The folder of the day went with its file.
    let days = std::fs::read_dir(key(1).folder(folder.path())).unwrap();
    assert_eq!(days.count(), 0);
}

#[test]
fn what_is_held_or_locked_stays() {
    let folder = Folder::new();
    let storage = four_days(&folder);
    let mut reader = storage.reader(key(1));
    assert_eq!(reader.seek(shown(10)).unwrap(), Found::At(shown(0)));
    let locked = Locked {
        stream: key(2),
        from: shown(A_DAY + 10),
        to: shown(A_DAY + 11),
    };
    let nothing = Keep {
        limit: Some(0),
        ..ALL
    };
    let now = shown(3 * A_DAY + 100);
    let kept = storage
        .keep_with(&nothing, &[locked], now, EMPTY_DISK)
        .unwrap();
    assert_eq!((kept.deleted, kept.stuck), (2, true));
    assert_eq!(days_left(&storage), [0, 1]);
    assert!(reader.read().unwrap().is_some());
    drop(reader);
    let kept = storage.keep_with(&nothing, &[], now, EMPTY_DISK).unwrap();
    assert_eq!((kept.deleted, kept.stuck), (2, false));
    assert_eq!((storage.bytes(), storage.streams().len()), (0, 0));
}

/// Two seconds of sound of the first camera.
fn record_sound(storage: &Arc<Storage>, day: u32) {
    let mut writer = storage.writer(part_key(1, PartKind::Sound));
    let config = sound_config();
    let first = day * A_DAY * 2;
    for number in first..first + 100 {
        writer.write(&sound(&config, number)).unwrap();
    }
    writer.finish(GapReason::NoMotion).unwrap();
}

fn has_sound(storage: &Storage, day: u32) -> bool {
    let at = shown(day * A_DAY);
    let key = part_key(1, PartKind::Sound);
    let spans = storage.timeline(&key, at, utc(at.get() + 1_000));
    spans
        .iter()
        .any(|span| span.kind == crate::timeline::SpanKind::Recorded)
}

#[test]
fn sound_goes_with_the_video_of_its_time() {
    let folder = Folder::new();
    // Video of the first camera on the days 0 and 2, of the second on 1 and 3.
    let storage = four_days(&folder);
    for day in 0..3 {
        record_sound(&storage, day);
    }
    assert_eq!((storage.streams().len(), storage.parts().len()), (2, 1));
    let now = shown(3 * A_DAY + 100);

    // Room for one file is missing: the oldest video goes, and its sound with it.
    let keep = Keep {
        limit: Some(storage.bytes() - 1),
        ..ALL
    };
    let kept = storage.keep_with(&keep, &[], now, EMPTY_DISK).unwrap();
    assert_eq!((kept.deleted, kept.early, kept.stuck), (2, 2, false));
    assert_eq!(days_left(&storage), [1, 2, 3]);
    let left = [0, 1, 2].map(|day| has_sound(&storage, day));
    assert_eq!(left, [false, true, true]);

    // Its own days count only where the camera has no video of that time.
    let locked = Locked {
        stream: key(1),
        from: shown(2 * A_DAY),
        to: shown(2 * A_DAY + 1),
    };
    let keep = Keep { days: 0, ..ALL };
    let now = shown(9 * A_DAY);
    storage
        .keep_with(&keep, &[locked], now, EMPTY_DISK)
        .unwrap();
    assert_eq!(days_left(&storage), [2]);
    let left = [1, 2].map(|day| has_sound(&storage, day));
    assert_eq!(left, [false, true]);
    storage.keep_with(&keep, &[], now, EMPTY_DISK).unwrap();
    assert_eq!((files(folder.path()).len(), storage.bytes()), (0, 0));
}
