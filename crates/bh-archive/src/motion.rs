//! When there was motion in what was recorded: the marks of the fragments, joined.

use std::collections::{BTreeMap, BTreeSet};

use bh_media::UtcMicros;
use bh_mp4::Entry;

use crate::day;
use crate::error::ArchiveError;
use crate::place::{Place, StreamKey};
use crate::segment::Source;
use crate::storage::Storage;
use crate::timeline::{JOIN, MAX_SPANS};

/// Times of one segment. With more the last one reaches over the rest.
const MOST: usize = 256;

/// A time with motion, as exact as a fragment is long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Motion {
    pub from: UtcMicros,
    pub to: UtcMicros,
    /// The highest level the writer was told, 0 to 255.
    pub level: u8,
}

pub(crate) fn motion_of(entries: &[Entry]) -> Vec<Motion> {
    let mut found: Vec<Motion> = Vec::new();
    for entry in entries.iter().filter(|entry| entry.marks.motion) {
        let from = entry.start;
        let to = UtcMicros::new(entry.end()).unwrap_or(from);
        let level = entry.marks.motion_level;
        let is_full = found.len() >= MOST;
        match found.last_mut() {
            Some(last) if is_full || from.get().saturating_sub(last.to.get()) < JOIN => {
                last.to = last.to.max(to);
                last.level = last.level.max(level);
            }
            _ => found.push(Motion { from, to, level }),
        }
    }
    found
}

pub(crate) fn motion(
    storage: &Storage,
    stream: &StreamKey,
    from: UtcMicros,
    to: UtcMicros,
) -> Result<Vec<Motion>, ArchiveError> {
    let last = Place {
        start: to,
        number: 0,
    };
    let sources: BTreeMap<Place, Source> = storage
        .catalogue
        .of(stream, |recorded| {
            recorded
                .range(..last)
                .filter(|(_, source)| source.end() > from)
                .map(|(place, source)| (*place, source.clone()))
                .collect()
        })
        .unwrap_or_default();
    let mut found = Vec::new();
    let mut days = BTreeSet::new();
    for (place, source) in &sources {
        match source {
            Source::Closed(_) => {
                days.insert(place.date());
            }
            Source::Live(live) => found.extend(motion_of(&live.entries())),
        }
    }
    for date in days {
        let folder = stream.folder(storage.root()).join(date);
        let of_day = day::motion(&folder).map_err(ArchiveError::disk(&folder))?;
        // What stands there of a segment that was deleted does not count.
        let is_there = |place: &Place| matches!(sources.get(place), Some(Source::Closed(_)));
        found.extend(
            of_day
                .into_iter()
                .filter(|(place, _)| is_there(place))
                .map(|(_, motion)| motion),
        );
    }
    found.retain(|motion| motion.from < to && motion.to > from);
    found.sort_unstable_by_key(|motion| motion.from);
    found.truncate(MAX_SPANS);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use bh_mp4::{GapReason, Marks};

    use super::*;
    use crate::testing::{Folder, config, files, frame_of, key, shown, utc};

    #[test]
    fn marks_of_the_writer_are_found_again() {
        let folder = Folder::new();
        let storage = Storage::open(folder.path()).unwrap();
        let mut writer = storage.writer(key(1));
        let config = config();
        for number in 0..200 {
            writer.mark(Marks {
                motion: (50..100).contains(&number) || number >= 150,
                motion_level: if number < 60 { 40 } else { 70 },
                ..Marks::default()
            });
            writer.write(&frame_of(&config, number, 25)).unwrap();
        }
        writer.finish(GapReason::Disabled).unwrap();
        let expected = [
            Motion {
                from: shown(50),
                to: shown(100),
                level: 70,
            },
            Motion {
                from: shown(150),
                to: shown(200),
                level: 70,
            },
        ];
        let all = |storage: &Storage| storage.motion(&key(1), utc(0), shown(900)).unwrap();
        assert_eq!(all(&storage), expected);
        assert_eq!(
            storage.motion(&key(1), shown(110), shown(160)).unwrap(),
            expected[1..]
        );
        // It is made again from the file.
        std::fs::remove_file(files(folder.path())[0].with_file_name(day::FILE)).unwrap();
        let again = Storage::open(folder.path()).unwrap();
        again.load().unwrap();
        assert_eq!(all(&again), expected);
    }
}
