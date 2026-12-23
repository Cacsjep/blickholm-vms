//! Sound and metadata in files of their own.

use std::fs::{self, OpenOptions};

use super::*;
use crate::reader::Found;
use crate::testing::{
    Folder, document, files, metadata_config, part_key, read_all, shown, sound, sound_config,
};

const SOUND: PartKind = PartKind::Sound;
const METADATA: PartKind = PartKind::Metadata;

fn record_sound(storage: &Arc<Storage>, packets: u32) -> Writer {
    let mut writer = storage.writer(part_key(1, SOUND));
    let config = sound_config();
    for number in 0..packets {
        let need = writer.write(&sound(&config, number)).unwrap();
        assert_eq!(need, Need::Nothing);
    }
    writer
}

/// The boxes of a file, each with those inside it.
fn boxes(bytes: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = bytes;
    while let Some((length, behind)) = rest.split_first_chunk::<4>() {
        let length = usize::try_from(u32::from_be_bytes(*length)).unwrap();
        let kind = String::from_utf8(behind[..4].to_vec()).unwrap();
        let content = &rest[8..length];
        let inside = match kind.as_str() {
            "moov" | "trak" | "mdia" | "minf" | "stbl" | "mvex" | "moof" | "traf" => boxes(content),
            "stsd" => boxes(&content[8..]),
            _ => Vec::new(),
        };
        if kind == "uuid" {
            found.push(String::from_utf8(content[..16].to_vec()).unwrap());
        } else if inside.is_empty() {
            found.push(kind);
        } else {
            found.push(format!("{kind}({})", inside.join(" ")));
        }
        rest = &rest[length..];
    }
    found
}

#[test]
fn a_file_of_a_part_is_like_one_of_video() {
    let head = |entry: &str, header: &str| {
        format!(
            "moov(mvhd trak(tkhd mdia(mdhd hdlr minf({header} dinf stbl(stsd({entry}) stts stsc \
             stsz stco)))) mvex(trex))"
        )
    };
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    // Five seconds: two whole fragments and the rest, not one for each packet.
    record_sound(&storage, 250)
        .finish(GapReason::Disabled)
        .unwrap();
    let path = files(folder.path()).remove(0);
    let day = path.parent().unwrap().parent().unwrap();
    assert!(day.to_str().unwrap().ends_with(".sound"));
    let mut expected = vec![
        "ftyp".to_owned(),
        head("ulaw", "smhd"),
        "BlickholmSegHead".to_owned(),
    ];
    for _ in 0..3 {
        for one in [
            "BlickholmFragEnt",
            "moof(mfhd traf(tfhd tfdt trun))",
            "mdat",
        ] {
            expected.push(one.to_owned());
        }
    }
    expected.push("BlickholmSegIndx".to_owned());
    assert_eq!(boxes(&fs::read(&path).unwrap()), expected);

    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    let mut writer = storage.writer(part_key(1, METADATA));
    writer.write(&document(&metadata_config(), 0)).unwrap();
    writer.finish(GapReason::Disabled).unwrap();
    let written = boxes(&fs::read(files(folder.path()).remove(0)).unwrap());
    assert_eq!(written[1], head("metx", "nmhd"));
}

#[test]
fn sound_comes_back_with_its_times() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    record_sound(&storage, 250)
        .finish(GapReason::Disabled)
        .unwrap();
    let again = Storage::open(folder.path()).unwrap();
    again.load().unwrap();
    assert_eq!((again.streams().len(), again.parts().len()), (0, 1));
    let mut reader = again.reader(again.parts().remove(0));
    // The third second: from the start of its fragment on.
    let (at, from) = (shown(75), shown(50));
    assert_eq!(reader.seek(at).unwrap(), Found::At(from));
    let read = read_all(&mut reader);
    assert_eq!(read.len(), 150);
    let config = sound_config();
    for (number, frame) in (100..).zip(&read) {
        let sent = sound(&config, number);
        assert_eq!(frame.time, sent.arrival());
        assert_eq!(frame.duration_micros, 20_000);
        assert_eq!((frame.start, &frame.config), (StartPoint::Clean, &config));
        assert_eq!(frame.data, sent.payload());
    }
}

#[test]
fn a_rare_document_is_soon_in_the_file() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    let config = metadata_config();
    let mut writer = storage.writer(part_key(1, METADATA));
    let mut now = Instant::now();
    // One a minute.
    for number in [0, 1_500, 3_000] {
        writer.write_at(&document(&config, number), now).unwrap();
        writer.tick_at(now + Duration::from_secs(4)).unwrap();
        writer.tick_at(now + Duration::from_secs(13)).unwrap();
        now += Duration::from_secs(60);
        let mut reader = storage.reader(part_key(1, METADATA));
        assert_eq!(
            reader.seek(shown(number)).unwrap(),
            Found::At(shown(number))
        );
        assert_eq!(
            reader.read().unwrap().unwrap().data,
            document(&config, number).payload()
        );
    }
    writer.finish(GapReason::Disabled).unwrap();
    // Nobody paused, so there is no gap between them.
    let spans = storage.timeline(&part_key(1, METADATA), shown(0), shown(9_000));
    assert_eq!(spans.len(), 1, "{spans:?}");
    assert!(spans[0].to >= shown(3_000));
}

#[test]
fn a_file_left_open_is_repaired() {
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    record_sound(&storage, 250)
        .finish(GapReason::Disabled)
        .unwrap();
    let path = files(folder.path()).remove(0);
    let length = fs::metadata(&path).unwrap().len();
    let file = OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(length - 20).unwrap();
    drop(file);
    fs::remove_file(path.with_file_name(crate::day::FILE)).unwrap();

    let again = Storage::open(folder.path()).unwrap();
    assert_eq!(again.load().unwrap().repaired, 1);
    let mut reader = again.reader(part_key(1, SOUND));
    assert_eq!(reader.seek(shown(0)).unwrap(), Found::At(shown(0)));
    assert_eq!(read_all(&mut reader).len(), 250);
}

#[test]
fn sound_that_cannot_be_stored_is_an_error_of_its_own() {
    use bh_media::{Codec, Format};
    let folder = Folder::new();
    let storage = Storage::open(folder.path()).unwrap();
    let format = Format::Sound {
        rate: 48_000,
        channels: 6,
    };
    let config = Arc::new(StreamConfig::new(Codec::Opus, format, vec![]).unwrap());
    let mut writer = storage.writer(part_key(1, SOUND));
    let failed = (0..200).any(|number| writer.write(&sound(&config, number)).is_err());
    assert!(failed);
    assert!(files(folder.path()).is_empty());
}
