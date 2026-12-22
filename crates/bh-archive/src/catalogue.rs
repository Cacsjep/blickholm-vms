//! What is recorded, in memory: about a hundred bytes for each segment of 10 minutes.

use std::cmp::Reverse;
use std::collections::btree_map::Entry as Slot;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::ops::Bound;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bh_media::UtcMicros;

use crate::place::{Place, StreamKey, date};
use crate::segment::{Live, Segment, Source};

/// The upper end of the catalogue: 38 years of one camera, about 200 MB. What is over it is
/// deleted like what is over the size of the storage.
pub(crate) const MAX_SEGMENTS: usize = 2_000_000;

type Recorded = BTreeMap<Place, Source>;

#[derive(Default)]
struct State {
    streams: BTreeMap<StreamKey, Recorded>,
    segments: usize,
    bytes: u64,
}

#[derive(Default)]
pub(crate) struct Catalogue {
    state: Mutex<State>,
}

/// What [`Catalogue::take_oldest`] does with a segment.
pub(crate) enum Want {
    Take,
    Skip,
    Stop,
}

impl Catalogue {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks something up in the segments of a stream.
    pub fn of<T>(&self, stream: &StreamKey, look: impl FnOnce(&Recorded) -> T) -> Option<T> {
        self.state().streams.get(stream).map(look)
    }

    pub fn streams(&self) -> Vec<StreamKey> {
        self.state().streams.keys().cloned().collect()
    }

    pub fn segments(&self) -> usize {
        self.state().segments
    }

    pub fn bytes(&self) -> u64 {
        self.state().bytes
    }

    pub fn begin(&self, stream: &StreamKey, live: &Arc<Live>) {
        let mut state = self.state();
        state.segments = state.segments.saturating_add(1);
        state
            .streams
            .entry(stream.clone())
            .or_default()
            .insert(live.place, Source::Live(live.clone()));
    }

    /// The file that is being written grew.
    pub fn grew(&self, bytes: u64) {
        let mut state = self.state();
        state.bytes = state.bytes.saturating_add(bytes);
    }

    /// The live segment becomes a closed one; its bytes are counted already.
    pub fn close(&self, stream: &StreamKey, segment: &Arc<Segment>) {
        if let Some(recorded) = self.state().streams.get_mut(stream) {
            recorded.insert(segment.place, Source::Closed(segment.clone()));
        }
    }

    /// Takes a live segment out. Its file, if any stays, is found again by the next load.
    pub fn give_up(&self, stream: &StreamKey, place: Place, written: u64) {
        let mut state = self.state();
        let State {
            streams,
            segments,
            bytes,
        } = &mut *state;
        if streams
            .get_mut(stream)
            .is_some_and(|recorded| recorded.remove(&place).is_some())
        {
            *segments = segments.saturating_sub(1);
            *bytes = bytes.saturating_sub(written);
        }
    }

    /// Adds what was found on the disk, unless it is known.
    pub fn add(&self, stream: &StreamKey, segment: Arc<Segment>) {
        let mut state = self.state();
        let State {
            streams,
            segments,
            bytes,
        } = &mut *state;
        let recorded = streams.entry(stream.clone()).or_default();
        if let Slot::Vacant(slot) = recorded.entry(segment.place) {
            *segments = segments.saturating_add(1);
            *bytes = bytes.saturating_add(segment.size);
            slot.insert(Source::Closed(segment));
        }
    }

    /// The names of the files of a day that are known.
    pub fn file_names(&self, stream: &StreamKey, day: &str) -> BTreeSet<String> {
        self.of(stream, |recorded| {
            recorded
                .keys()
                .filter(|place| date(place.start) == day)
                .map(|place| place.file_name())
                .collect()
        })
        .unwrap_or_default()
    }

    /// The segment to look in for a moment: the last that covers it, else the last that began
    /// before it. After the clock was set back two can cover the same time.
    pub fn at(&self, stream: &StreamKey, time: UtcMicros) -> Option<Source> {
        let last = Place {
            start: time,
            number: u16::MAX,
        };
        self.of(stream, |recorded| {
            let mut before = recorded.range(..=last).rev().map(|(_, source)| source);
            let first = before.next()?;
            let covers = |source: &&Source| source.end() > time;
            [first]
                .into_iter()
                .chain(before.take(3))
                .find(covers)
                .or(Some(first))
                .cloned()
        })
        .flatten()
    }

    pub fn before(&self, stream: &StreamKey, place: Place) -> Option<Source> {
        self.of(stream, |recorded| {
            let mut earlier = recorded.range(..place);
            earlier.next_back().map(|(_, source)| source.clone())
        })
        .flatten()
    }

    pub fn after(&self, stream: &StreamKey, place: Place) -> Option<Source> {
        self.first_from(stream, Bound::Excluded(place))
    }

    /// The segment at this place, or the next one when it was deleted.
    pub fn from(&self, stream: &StreamKey, place: Place) -> Option<Source> {
        self.first_from(stream, Bound::Included(place))
    }

    fn first_from(&self, stream: &StreamKey, from: Bound<Place>) -> Option<Source> {
        self.of(stream, |recorded| {
            let mut later = recorded.range((from, Bound::Unbounded));
            later.next().map(|(_, source)| source.clone())
        })
        .flatten()
    }

    /// Takes out closed segments that nobody holds, over all streams from the oldest on, until
    /// `want` stops it or `most` are taken.
    pub fn take_oldest(
        &self,
        most: usize,
        mut want: impl FnMut(&StreamKey, &Segment) -> Want,
    ) -> Vec<(StreamKey, Arc<Segment>)> {
        let mut state = self.state();
        let mut taken: Vec<(StreamKey, Arc<Segment>)> = Vec::new();
        {
            let mut streams: Vec<_> = state
                .streams
                .iter()
                .map(|(key, recorded)| (key, recorded.values()))
                .collect();
            // The next segment of each stream, the oldest on top.
            let mut next = BinaryHeap::new();
            let mut heads: Vec<Option<&Source>> = Vec::new();
            for (number, (_, sources)) in streams.iter_mut().enumerate() {
                let head = sources.next();
                next.extend(head.map(|source| Reverse((source.place(), number))));
                heads.push(head);
            }
            while taken.len() < most
                && let Some(Reverse((_, number))) = next.pop()
            {
                let (Some((key, sources)), Some(head)) =
                    (streams.get_mut(number), heads.get_mut(number))
                else {
                    break;
                };
                if let Some(Source::Closed(segment)) = *head
                    && Arc::strong_count(segment) == 1
                {
                    match want(key, segment) {
                        Want::Take => taken.push(((*key).clone(), segment.clone())),
                        Want::Skip => {}
                        Want::Stop => break,
                    }
                }
                *head = sources.next();
                next.extend(head.map(|source| Reverse((source.place(), number))));
            }
        }
        for (key, segment) in &taken {
            if let Some(recorded) = state.streams.get_mut(key) {
                recorded.remove(&segment.place);
                if recorded.is_empty() {
                    state.streams.remove(key);
                }
            }
            state.segments = state.segments.saturating_sub(1);
            state.bytes = state.bytes.saturating_sub(segment.size);
        }
        taken
    }
}
