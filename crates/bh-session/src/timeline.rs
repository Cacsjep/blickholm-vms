//! `GET /api/media/timeline`: when a camera was recorded, all its streams and storages together,
//! why not in between, and when something moved. Times are milliseconds since 1970.

use std::sync::Arc;

use bh_archive::{ArchiveError, GapReason, MAX_SPANS, Span, SpanKind, Storage, StreamKey};
use bh_media::UtcMicros;
use bh_model::error::ApiError;
use bh_model::id::SensorId;
use serde::Serialize;

use super::Cameras;
use super::shelf::{Outcome, Shelf, on_disk};
use super::stamp::{down, up};

/// Spans that follow this closely are one: the end of a picture is an estimate.
const JOIN: i64 = 1_000;
/// Answers of one storage that are put together. After them the rest is left out.
const ROUNDS: usize = 100;

#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Row {
    spans: Vec<Part>,
    motion: Vec<Time>,
    /// The nearest recorded moments at or outside the two ends.
    before: Option<i64>,
    after: Option<i64>,
}

#[derive(Debug, PartialEq, Serialize)]
struct Part {
    from: i64,
    to: i64,
    /// `recorded` or `gap`.
    kind: &'static str,
    reason: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Time {
    from: i64,
    to: i64,
}

type Hole = (Time, Option<GapReason>);

pub(super) async fn of_camera(
    cameras: &Arc<dyn Cameras>,
    sensor: &SensorId,
    from: UtcMicros,
    to: UtcMicros,
) -> Result<Row, ApiError> {
    let (cameras, sensor) = (cameras.clone(), sensor.clone());
    on_disk(move || read(&*cameras, &sensor, from, to)).await
}

fn read(
    cameras: &dyn Cameras,
    sensor: &SensorId,
    from: UtcMicros,
    to: UtcMicros,
) -> Result<Row, ArchiveError> {
    let (mut recorded, mut holes, mut motion) = (Vec::new(), Vec::new(), Vec::new());
    for storage in cameras.storages() {
        for key in storage.archive.streams() {
            if key.sensor() != sensor.as_str() {
                continue;
            }
            for span in spans(&storage.archive, &key, from, to) {
                let time = time(span.from, span.to);
                match span.kind {
                    SpanKind::Recorded => recorded.push(time),
                    SpanKind::Gap(reason) => holes.push((time, reason)),
                }
            }
            let found = storage.archive.motion(&key, from, to)?;
            motion.extend(found.iter().map(|one| time(one.from, one.to)));
        }
    }
    let mut shelf = Shelf::open(cameras, sensor, None);
    let before = shelf.seek(from)?;
    let after = shelf.seek(to)?;
    let before = match before.hole() {
        Some((_, before, _)) => before.map(|time| down(time.get())),
        None => Some(up(from.get())),
    };
    let after = match after.hole() {
        Some((_, _, after)) => after.map(|time| up(time.get())),
        None => Some(down(to.get())),
    };
    // Each recorded span may have a gap behind it.
    let recorded = joined(recorded, MAX_SPANS / 2);
    Ok(Row {
        spans: parts(&recorded, &holes),
        motion: joined(motion, MAX_SPANS),
        before,
        after,
    })
}

fn time(from: UtcMicros, to: UtcMicros) -> Time {
    Time {
        from: up(from.get()),
        to: down(to.get()),
    }
}

fn spans(archive: &Arc<Storage>, key: &StreamKey, from: UtcMicros, to: UtcMicros) -> Vec<Span> {
    let (mut all, mut from) = (Vec::new(), from);
    for _ in 0..ROUNDS {
        let found = archive.timeline(key, from, to);
        let is_whole = found.len() < MAX_SPANS;
        let end = found.last().map(|last| last.to);
        all.extend(found);
        match end {
            Some(end) if !is_whole && end > from => from = end,
            _ => break,
        }
    }
    all
}

/// In order and without overlap. When there are more than `most` the smallest holes are closed.
fn joined(mut times: Vec<Time>, most: usize) -> Vec<Time> {
    times.retain(|time| time.from < time.to);
    times.sort_unstable();
    let mut join = JOIN;
    loop {
        let mut all: Vec<Time> = Vec::new();
        for time in times {
            match all.last_mut() {
                Some(last) if time.from.saturating_sub(last.to) < join => {
                    last.to = last.to.max(time.to);
                }
                _ => all.push(time),
            }
        }
        if all.len() <= most {
            return all;
        }
        times = all;
        join = join.saturating_mul(2);
    }
}

/// The recorded spans with the gaps between and beside them. A gap at an end is named only when
/// it is known why.
fn parts(recorded: &[Time], holes: &[Hole]) -> Vec<Part> {
    let gap = |from: i64, to: i64| {
        let inside = holes.iter().filter_map(|(hole, reason)| {
            let part = Time {
                from: hole.from.max(from),
                to: hole.to.min(to),
            };
            (part.from < part.to).then_some((part, *reason))
        });
        inside.max_by_key(|(part, reason)| (reason.is_some(), part.to - part.from))
    };
    let mut parts = Vec::new();
    let mut end = i64::MIN;
    for time in recorded {
        if end == i64::MIN {
            parts.extend(gap(end, time.from).map(|(hole, why)| as_gap(hole, why)));
        } else {
            let whole = Time {
                from: end,
                to: time.from,
            };
            let why = gap(end, time.from).and_then(|(_, why)| why);
            parts.push(as_gap(whole, why));
        }
        parts.push(Part {
            from: time.from,
            to: time.to,
            kind: "recorded",
            reason: None,
        });
        end = time.to;
    }
    parts.extend(gap(end, i64::MAX).map(|(hole, why)| as_gap(hole, why)));
    parts
}

fn as_gap(time: Time, why: Option<GapReason>) -> Part {
    Part {
        from: time.from,
        to: time.to,
        kind: "gap",
        reason: why.map(GapReason::as_str),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(all: &[(i64, i64)]) -> Vec<Time> {
        all.iter().map(|&(from, to)| Time { from, to }).collect()
    }

    #[test]
    fn two_streams_become_one_row() {
        let all = times(&[(5_000, 9_000), (0, 4_500), (20_000, 30_000), (8_000, 8_000)]);
        let recorded = joined(all, 10);
        assert_eq!(recorded, times(&[(0, 9_000), (20_000, 30_000)]));
        let holes = [
            (times(&[(4_500, 20_000)])[0], Some(GapReason::NoMotion)),
            (
                times(&[(30_000, 40_000)])[0],
                Some(GapReason::ServerStopped),
            ),
        ];
        let row: Vec<_> = parts(&recorded, &holes)
            .iter()
            .map(|part| (part.from, part.to, part.reason))
            .collect();
        let expected = [
            (0, 9_000, None),
            (9_000, 20_000, Some("no_motion")),
            (20_000, 30_000, None),
            (30_000, 40_000, Some("server_stopped")),
        ];
        assert_eq!(row, expected);
    }

    #[test]
    fn a_long_time_is_told_in_few_spans() {
        let all = (0..5_000).map(|n| (n * 10_000, n * 10_000 + 5_000 - n % 2 * 2_000));
        let few = joined(times(&all.collect::<Vec<_>>()), 100);
        assert!(!few.is_empty() && few.len() <= 100);
        assert_eq!((few[0].from, few[few.len() - 1].to), (0, 49_993_000));
    }
}
