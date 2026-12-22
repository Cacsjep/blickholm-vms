//! The times in which a stream was recorded, for the timeline of a page.

use bh_media::UtcMicros;
use bh_mp4::GapReason;

use crate::catalogue::Catalogue;
use crate::place::{Place, StreamKey};
use crate::segment::Source;

/// The upper end of one answer. Whoever wants more asks again from the end of the last span.
pub const MAX_SPANS: usize = 2_000;
/// Segments that follow each other this closely are one: the times of a picture's end are
/// estimates.
pub(crate) const JOIN: i64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    Recorded,
    /// Nothing is there, and why. Without a reason the recorder went on: most often what was
    /// between was deleted.
    Gap(Option<GapReason>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub from: UtcMicros,
    pub to: UtcMicros,
    pub kind: SpanKind,
}

#[derive(Default)]
struct Spans {
    done: Vec<Span>,
    /// Why nothing follows the last one.
    reason: Option<GapReason>,
}

impl Spans {
    fn recorded(&mut self, from: UtcMicros, to: UtcMicros) {
        if let Some(last) = self.done.last_mut() {
            let end = last.to;
            if from.get().saturating_sub(end.get()) < JOIN && self.reason.is_none() {
                last.to = end.max(to);
                return;
            }
            if from > end {
                self.done.push(Span {
                    from: end,
                    to: from,
                    kind: SpanKind::Gap(self.reason),
                });
            }
            let from = from.max(end);
            if from < to {
                self.push(from, to);
            }
        } else if from < to {
            self.push(from, to);
        }
        self.reason = None;
    }

    fn push(&mut self, from: UtcMicros, to: UtcMicros) {
        self.done.push(Span {
            from,
            to,
            kind: SpanKind::Recorded,
        });
    }

    fn segment(&mut self, source: &Source) {
        let mut from = source.place().start;
        for gap in &source.gaps() {
            self.recorded(from, gap.from);
            self.reason = Some(gap.reason);
            from = gap.to;
        }
        self.recorded(from, source.end());
        self.reason = source.ended();
    }
}

/// Spans from the first recorded moment on, one behind the other, cut to `from` and `to`. What
/// lies before the first and behind the last is not named: nothing is recorded there.
pub(crate) fn timeline(
    catalogue: &Catalogue,
    stream: &StreamKey,
    from: UtcMicros,
    to: UtcMicros,
) -> Vec<Span> {
    let last = Place {
        start: to,
        number: 0,
    };
    let sources: Vec<Source> = catalogue
        .of(stream, |recorded| {
            recorded
                .range(..last)
                .map(|(_, source)| source)
                .filter(|source| source.end() > from)
                .take(MAX_SPANS)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    // The neighbours on both sides, for the gaps that reach into the time asked for.
    let first = sources.first().map_or(last, Source::place);
    let mut spans = Spans::default();
    for source in catalogue
        .before(stream, first)
        .iter()
        .chain(&sources)
        .chain(&catalogue.from(stream, last))
    {
        if spans.done.len() >= MAX_SPANS {
            break;
        }
        spans.segment(source);
    }
    spans
        .done
        .into_iter()
        .map(|span| Span {
            from: span.from.max(from),
            to: span.to.min(to),
            kind: span.kind,
        })
        .filter(|span| span.from < span.to)
        .take(MAX_SPANS)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::segment::{Gap, Segment};
    use crate::testing::{key, utc};

    fn add(catalogue: &Catalogue, from: i64, to: i64, ended: Option<GapReason>, gaps: &[Gap]) {
        let segment = Segment {
            place: Place {
                start: utc(from),
                number: 0,
            },
            end: utc(to),
            size: 1,
            index_at: 0,
            days: None,
            storage_days: true,
            ended,
            gaps: gaps.into(),
        };
        catalogue.add(&key(1), Arc::new(segment));
    }

    #[test]
    fn segments_become_spans_with_gaps_between() {
        const S: i64 = 1_000_000;
        let catalogue = Catalogue::default();
        let gap = Gap {
            from: utc(20 * S),
            to: utc(30 * S),
            reason: GapReason::NoMotion,
        };
        add(&catalogue, 10 * S, 50 * S, None, &[gap]);
        add(
            &catalogue,
            50 * S + 9,
            60 * S,
            Some(GapReason::StreamLost),
            &[],
        );
        add(&catalogue, 70 * S, 80 * S, None, &[]);
        add(&catalogue, 90 * S, 95 * S, None, &[]);
        let shown = |from: i64, to: i64| -> Vec<_> {
            timeline(&catalogue, &key(1), utc(from * S), utc(to * S))
                .iter()
                .map(|span| (span.from.get() / S, span.to.get() / S, span.kind))
                .collect()
        };
        let recorded = SpanKind::Recorded;
        assert_eq!(
            shown(0, 200),
            [
                (10, 20, recorded),
                (20, 30, SpanKind::Gap(Some(GapReason::NoMotion))),
                (30, 60, recorded),
                (60, 70, SpanKind::Gap(Some(GapReason::StreamLost))),
                (70, 80, recorded),
                (80, 90, SpanKind::Gap(None)),
                (90, 95, recorded),
            ]
        );
        assert_eq!(
            shown(25, 40),
            [
                (25, 30, SpanKind::Gap(Some(GapReason::NoMotion))),
                (30, 40, recorded)
            ]
        );
        assert_eq!(
            shown(62, 65),
            [(62, 65, SpanKind::Gap(Some(GapReason::StreamLost)))]
        );
        assert!(shown(0, 10).is_empty() && shown(95, 200).is_empty());
        assert!(timeline(&catalogue, &key(2), utc(0), utc(S)).is_empty());
    }
}
