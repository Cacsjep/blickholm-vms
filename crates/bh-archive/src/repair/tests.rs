use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::reader::{Found, Recorded};
use crate::storage::{Loaded, Storage};
use crate::testing::{Folder, files, key, read_all, record, shown};

/// The file of a crash after 7 whole seconds, and its path in the storage.
fn crashed() -> (Vec<u8>, PathBuf) {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    let mut writer = record(&storage, 1, 0..180);
    writer
        .tick_at(Instant::now() + Duration::from_secs(9))
        .unwrap();
    let path = files(folder.path()).remove(0);
    let place = path.strip_prefix(folder.path()).unwrap().to_owned();
    (fs::read(&path).unwrap(), place)
}

fn load(bytes: &[u8], place: &Path) -> (Folder, Arc<Storage>, Loaded) {
    let folder = Folder::new();
    let path = folder.path().join(place);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    let storage = Storage::open(folder.path()).unwrap();
    let loaded = storage.load().unwrap();
    (folder, storage, loaded)
}

fn play(storage: &Arc<Storage>) -> Vec<Recorded> {
    let mut reader = storage.reader(key(1));
    assert_eq!(reader.seek(shown(0)).unwrap(), Found::At(shown(0)));
    read_all(&mut reader)
}

/// Where the last entry's box begins.
fn last_part(bytes: &[u8]) -> usize {
    let name = b"BlickholmFragEnt";
    let at = bytes.windows(name.len()).rposition(|part| part == name);
    at.unwrap() - 8
}

#[test]
fn a_cut_tail_costs_only_the_tail() {
    let (bytes, place) = crashed();
    let last = last_part(&bytes);
    let cuts = (last..bytes.len()).step_by(211);
    for (cut, frames) in cuts.map(|cut| (cut, 150)).chain([(bytes.len(), 175)]) {
        let (folder, storage, loaded) = load(&bytes[..cut], &place);
        assert_eq!(loaded.repaired, 1, "{cut}");
        assert_eq!(play(&storage).len(), frames, "{cut}");
        // It is closed now, and why it ended is known.
        let again = Storage::open(folder.path()).unwrap();
        assert_eq!(again.load().unwrap(), Loaded::default());
        assert_eq!(play(&again).len(), frames);
        let end = again.reader(key(1)).seek(shown(1_000)).unwrap();
        let Found::Gap { reason, .. } = end else {
            panic!("{end:?}");
        };
        assert_eq!(reason, Some(GapReason::ServerStopped));
    }
}

#[test]
fn a_part_that_did_not_reach_the_disk_is_covered() {
    let (mut bytes, place) = crashed();
    let last = last_part(&bytes);
    bytes[last - 3_000..last - 1_000].fill(0);
    let (_folder, storage, loaded) = load(&bytes, &place);
    assert_eq!(loaded.repaired, 1);
    let read = play(&storage);
    assert_eq!(read.len(), 150);
    assert_eq!(
        (read[125].time, read[125].gap_before),
        (shown(150), Some(GapReason::Damaged))
    );
}

#[test]
fn a_missing_day_file_is_made_again() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    record(&storage, 1, 0..100)
        .finish(GapReason::Disabled)
        .unwrap();
    let day = files(folder.path())[0].with_file_name(crate::day::FILE);
    let before = fs::read(&day).unwrap();
    fs::remove_file(&day).unwrap();
    let again = Storage::open(folder.path()).unwrap();
    again.load().unwrap();
    assert_eq!(play(&again).len(), 100);
    assert_eq!(fs::read(&day).unwrap(), before);
}

#[test]
fn hostile_files_are_refused_and_stay() {
    let (good, place) = crashed();
    let refused = Loaded {
        refused: 1,
        ..Loaded::default()
    };
    let elsewhere = place.with_file_name("00-00-00-000.mp4");
    for (bytes, place) in [
        (&b"no video at all"[..], &place),
        (&[0xff; 70_000][..], &place),
        (&good[..100], &place),
        (&good[..], &elsewhere),
    ] {
        let (folder, storage, loaded) = load(bytes, place);
        assert_eq!(loaded, refused);
        assert!(folder.path().join(place).exists() && storage.streams().is_empty());
    }
    for at in (0..1_500).step_by(37) {
        let mut bytes = good.clone();
        bytes[at] ^= 0xff;
        let (_folder, storage, _) = load(&bytes, &place);
        let mut reader = storage.reader(key(1));
        let _ = reader.seek(shown(60));
        while let Ok(Some(_)) = reader.read() {}
    }
}

#[test]
fn a_file_without_any_video_goes() {
    let (_, place) = crashed();
    for bytes in [&[][..], &[0; 9_000]] {
        let (folder, _storage, loaded) = load(bytes, &place);
        assert_eq!(loaded, Loaded::default());
        assert!(!folder.path().join(&place).exists());
    }
}
