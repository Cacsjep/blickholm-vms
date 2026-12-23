//! The rules that decide what happens with a camera. The first ones only record: there is no
//! other switch for it. Rules add up, and none forbids what another one wants.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::id::{RuleId, SensorId};
use crate::name::DisplayName;
use crate::number::{Days, SecondsAfter, SecondsBefore};
use crate::stream::{Stream, StreamKind, first_of};

const MAX_SENSORS: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub id: RuleId,
    pub name: DisplayName,
    pub is_on: bool,
    pub cameras: Cameras,
    /// Cameras it is not for, although `cameras` holds them.
    #[serde(default, deserialize_with = "read_sensors")]
    pub but_not: Vec<SensorId>,
    /// `while` is a word of Rust.
    #[serde(rename = "while")]
    pub lasts: While,
    pub record: Record,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "which", content = "sensors", rename_all = "snake_case")]
pub enum Cameras {
    /// Also those added later.
    Any,
    These(#[serde(deserialize_with = "read_sensors")] Vec<SensorId>),
}

/// A state that lasts, never a start and a stop: a lost end then heals by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum While {
    Always,
    Motion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub stream: RecordedStream,
    /// Before and after count for motion only: what always lasts has neither.
    pub before: SecondsBefore,
    pub after: SecondsAfter,
    pub before_from: BeforeFrom,
    /// `None`: the days of the storage.
    pub days: Option<Days>,
    /// The name of a storage, because a rule is for many servers. `None`: that of the camera.
    pub storage: Option<DisplayName>,
    pub sound: bool,
    pub metadata: bool,
}

/// A rule is for many cameras, so it cannot name a stream by its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordedStream {
    /// What is automatic for [`crate::stream::StreamUse::Recording`].
    Large,
    /// What is automatic for [`crate::stream::StreamUse::LiveSmall`].
    Small,
}

/// Where the seconds before come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeforeFrom {
    /// The recorded stream runs into memory all the time.
    SameStream,
    /// Saves bandwidth: only the small stream runs.
    Small,
}

impl Default for Record {
    fn default() -> Self {
        Self {
            stream: RecordedStream::Large,
            before: SecondsBefore::TEN,
            after: SecondsAfter::TEN,
            before_from: BeforeFrom::SameStream,
            days: None,
            storage: None,
            sound: false,
            metadata: true,
        }
    }
}

impl Rule {
    /// The rule the system comes with: motion on any camera records that camera. The migration
    /// that makes the table stores exactly this. From then on it is a rule like any other, and
    /// no update brings it back.
    pub fn shipped(id: RuleId) -> Self {
        Self {
            id,
            name: DisplayName::fixed("Motion everywhere"),
            is_on: true,
            cameras: Cameras::Any,
            but_not: Vec::new(),
            lasts: While::Motion,
            record: Record::default(),
        }
    }

    /// Whether it is switched on and for this camera.
    pub fn reaches(&self, sensor: &SensorId) -> bool {
        let is_meant = match &self.cameras {
            Cameras::Any => true,
            Cameras::These(sensors) => sensors.contains(sensor),
        };
        self.is_on && is_meant && !self.but_not.contains(sensor)
    }
}

/// What the rules together want of one stream of a camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub stream: RecordedStream,
    /// How much of the past has to be at hand all the time, for the moment motion begins.
    pub before: SecondsBefore,
    pub before_from: BeforeFrom,
    /// `None`: nothing is written now.
    pub now: Option<Writing>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Writing {
    /// Goes on for so long once this is no longer wanted.
    pub after: SecondsAfter,
    /// The most days a rule names.
    pub days: Option<Days>,
    /// At least one rule leaves the days to the storage.
    pub or_storage_days: bool,
    /// The storage named by the rule that keeps the longest. `None`: that of the camera.
    pub storage: Option<DisplayName>,
    pub sound: bool,
    pub metadata: bool,
    /// Because of which rules, for the page.
    pub rules: Vec<RuleId>,
}

impl Writing {
    /// The longest wins.
    pub fn kept(&self, storage_days: Days) -> Days {
        match self.days {
            Some(days) if self.or_storage_days => days.max(storage_days),
            Some(days) => days,
            None => storage_days,
        }
    }
}

/// What should be recorded of a camera at this moment: at most one entry for each stream, and
/// none for a stream no rule names.
pub fn wanted(rules: &[Rule], sensor: &SensorId, motion: bool) -> Vec<Wanted> {
    let reaching: Vec<&Rule> = rules.iter().filter(|rule| rule.reaches(sensor)).collect();
    [RecordedStream::Large, RecordedStream::Small]
        .into_iter()
        .filter_map(|stream| {
            let of_stream: Vec<&Rule> = reaching
                .iter()
                .copied()
                .filter(|rule| rule.record.stream == stream)
                .collect();
            of_stream.first()?;
            Some(together(stream, &of_stream, motion))
        })
        .collect()
}

/// The streams that are recorded together with the video of a camera.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Beside<'a> {
    pub sound: Option<&'a Stream>,
    pub metadata: Option<&'a Stream>,
}

/// What the rules for this camera need beside its video, whether it moves now or not: the
/// seconds before need it at hand, too. `streams` are those of this camera. Whether it is
/// written now is said by [`Writing::sound`] and [`Writing::metadata`].
pub fn beside<'a>(rules: &[Rule], sensor: &SensorId, streams: &'a [Stream]) -> Beside<'a> {
    let needs = |flag: fn(&Record) -> bool| {
        rules
            .iter()
            .any(|rule| rule.reaches(sensor) && flag(&rule.record))
    };
    let first = |is_needed: bool, kind| is_needed.then(|| first_of(streams, kind)).flatten();
    Beside {
        sound: first(needs(|record| record.sound), StreamKind::Sound),
        metadata: first(needs(|record| record.metadata), StreamKind::Metadata),
    }
}

fn together(stream: RecordedStream, rules: &[&Rule], motion: bool) -> Wanted {
    let on_motion = rules
        .iter()
        .filter(|rule| rule.lasts == While::Motion && rule.record.before > SecondsBefore::NONE);
    // One rule that wants the full picture from the first second is enough.
    let needs_same = on_motion
        .clone()
        .any(|rule| rule.record.before_from == BeforeFrom::SameStream);
    let active: Vec<&Rule> = rules
        .iter()
        .copied()
        .filter(|rule| rule.lasts == While::Always || motion)
        .collect();
    Wanted {
        stream,
        before: on_motion
            .map(|rule| rule.record.before)
            .max()
            .unwrap_or(SecondsBefore::NONE),
        before_from: if needs_same {
            BeforeFrom::SameStream
        } else {
            BeforeFrom::Small
        },
        now: (!active.is_empty()).then(|| writing(&active)),
    }
}

fn writing(active: &[&Rule]) -> Writing {
    let records = || active.iter().map(|rule| &rule.record);
    let mut storage: Option<(&DisplayName, Option<Days>)> = None;
    for record in records() {
        if let Some(name) = &record.storage
            && storage.is_none_or(|(_, days)| record.days > days)
        {
            storage = Some((name, record.days));
        }
    }
    Writing {
        after: active
            .iter()
            .filter(|rule| rule.lasts == While::Motion)
            .map(|rule| rule.record.after)
            .max()
            .unwrap_or(SecondsAfter::NONE),
        days: records().filter_map(|record| record.days).max(),
        or_storage_days: records().any(|record| record.days.is_none()),
        storage: storage.map(|(name, _)| name.clone()),
        sound: records().any(|record| record.sound),
        metadata: records().any(|record| record.metadata),
        rules: active.iter().map(|rule| rule.id.clone()).collect(),
    }
}

fn read_sensors<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<SensorId>, D::Error> {
    let sensors = Vec::<SensorId>::deserialize(deserializer)?;
    if sensors.len() > MAX_SENSORS {
        return Err(D::Error::custom(format!(
            "A rule names too many cameras: it must be at most {MAX_SENSORS}, or any camera."
        )));
    }
    Ok(sensors)
}

#[cfg(test)]
mod tests;
