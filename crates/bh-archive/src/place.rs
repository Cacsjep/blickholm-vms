//! Where a recording lies: `<storage>/<server>/<sensor>/<stream>/<UTC date>/<UTC time>.mp4`.

use std::path::{Path, PathBuf};

use bh_media::UtcMicros;
use bh_model::id::{SensorId, ServerId, StreamId};

use crate::error::ArchiveError;

/// One stream of one camera at one recording server. Each part is the id as a UUID in its text
/// form, so it is safe as the name of a folder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreamKey {
    server: String,
    sensor: String,
    stream: String,
}

impl StreamKey {
    pub fn new(server: &str, sensor: &str, stream: &str) -> Result<Self, ArchiveError> {
        Ok(Self {
            server: id(server)?,
            sensor: id(sensor)?,
            stream: id(stream)?,
        })
    }

    /// The ids of the data model have the form already.
    pub fn of(server: &ServerId, sensor: &SensorId, stream: &StreamId) -> Self {
        Self {
            server: server.as_str().to_owned(),
            sensor: sensor.as_str().to_owned(),
            stream: stream.as_str().to_owned(),
        }
    }

    pub fn server(&self) -> &str {
        &self.server
    }

    pub fn sensor(&self) -> &str {
        &self.sensor
    }

    pub fn stream(&self) -> &str {
        &self.stream
    }

    pub(crate) fn folder(&self, root: &Path) -> PathBuf {
        root.join(&self.server)
            .join(&self.sensor)
            .join(&self.stream)
    }
}

fn id(text: &str) -> Result<String, ArchiveError> {
    let is_id = text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        });
    if is_id {
        Ok(text.to_ascii_lowercase())
    } else {
        Err(ArchiveError::BadId {
            given: text.chars().take(100).collect(),
        })
    }
}

/// A segment among those of its stream. The number tells apart two that begin in the same
/// millisecond, as after the clock was set back; it is 0 nearly always.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    pub start: UtcMicros,
    pub number: u16,
}

impl Place {
    /// The folder of its day, such as `2027-03-01`.
    pub fn date(self) -> String {
        date(self.start)
    }

    /// Such as `13-03-27-400.mp4`, or `13-03-27-400-1.mp4` with a number.
    pub fn file_name(self) -> String {
        let time = self.start.to_string().replace(':', "-");
        let time = time.get(11..19).unwrap_or_default();
        let milliseconds = self.start.get() / 1_000 % 1_000;
        match self.number {
            0 => format!("{time}-{milliseconds:03}.mp4"),
            number => format!("{time}-{milliseconds:03}-{number}.mp4"),
        }
    }

    pub fn path(self, root: &Path, stream: &StreamKey) -> PathBuf {
        stream.folder(root).join(self.date()).join(self.file_name())
    }

    /// The place of a file with this name that says of itself that it begins at `start`.
    pub fn of_file(name: &str, start: UtcMicros) -> Option<Self> {
        let first = Self { start, number: 0 };
        if name == first.file_name() {
            return Some(first);
        }
        let (_, number) = name.strip_suffix(".mp4")?.rsplit_once('-')?;
        let place = Self {
            start,
            number: number.parse().ok()?,
        };
        (place.file_name() == name).then_some(place)
    }
}

pub(crate) fn date(time: UtcMicros) -> String {
    time.to_string().chars().take(10).collect()
}

/// Whether a folder has the form of a date.
pub(crate) fn is_date(name: &str) -> bool {
    name.len() == 10
        && name.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    #[test]
    fn only_ids_become_folders() {
        let key = StreamKey::new(&ID.to_uppercase(), ID, ID).unwrap();
        let folder = Path::new("r").join(ID).join(ID).join(ID);
        assert_eq!(key.folder(Path::new("r")), folder);
        for bad in ["", "..", "../../../../../../../../etc/passwd/aa", "con"] {
            assert!(StreamKey::new(ID, bad, ID).is_err());
        }
    }

    #[test]
    fn a_file_is_named_after_its_start() {
        // 1 March 2028, 13:03:27.400123.
        let start = UtcMicros::new(1_835_528_607_400_123).unwrap();
        for (number, name) in [(0, "13-03-27-400.mp4"), (12, "13-03-27-400-12.mp4")] {
            let place = Place { start, number };
            assert_eq!(place.date(), "2028-03-01");
            assert!(is_date(&place.date()));
            assert_eq!(place.file_name(), name);
            assert_eq!(Place::of_file(name, start), Some(place));
        }
        for name in ["13-03-27-401.mp4", "13-03-27-400-012.mp4", "a.mp4", "x", ""] {
            assert_eq!(Place::of_file(name, start), None, "{name}");
        }
    }
}
