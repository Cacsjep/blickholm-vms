//! What waits for a worker. A recording server never waits for it: where the worker is too slow
//! the oldest frames of a stream are thrown away and it goes on with a newer key frame.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bh_media::{Frame, StreamConfig};
use bh_motion::Settings;

use crate::pace::{Choice, Pace};
use crate::wire::Order;

/// Frames of one stream: two seconds of most cameras.
const MOST_OF_STREAM: usize = 50;
/// Bytes of all streams.
const MOST_OF_ALL: usize = 64 * 1024 * 1024;

/// What the worker is told in one go, about one stream.
pub(crate) type Orders = (u32, Vec<Order>);

#[derive(Default)]
pub(crate) struct Queue {
    inner: Mutex<Inner>,
    news: Condvar,
}

#[derive(Default)]
struct Inner {
    lines: BTreeMap<u32, Line>,
    /// The streams with something to do, each once, so that none waits for a busier one.
    turns: VecDeque<u32>,
    /// Streams that ended, for the worker to forget.
    closed: VecDeque<u32>,
    bytes: usize,
}

struct Line {
    settings: Settings,
    pace: Pace,
    waiting: VecDeque<(Arc<Frame>, bool)>,
    /// What the worker knows. `None`: nothing.
    told: Option<Arc<StreamConfig>>,
    settings_told: bool,
    is_broken: bool,
    waits_for_key: bool,
    /// With this set-up it killed the worker. Another one is given a chance.
    aside: Option<Arc<StreamConfig>>,
}

impl Line {
    /// Leaves everything out up to the next key frame. Returns the bytes that are free now.
    fn skip(&mut self) -> usize {
        self.waits_for_key = true;
        self.pace.restart();
        self.waiting
            .drain(..)
            .map(|(frame, _)| frame.payload().len())
            .sum()
    }
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn open(&self, stream: u32, settings: Settings) {
        let line = Line {
            settings,
            pace: Pace::default(),
            waiting: VecDeque::new(),
            told: None,
            settings_told: false,
            is_broken: false,
            waits_for_key: true,
            aside: None,
        };
        self.lock().lines.insert(stream, line);
    }

    pub fn close(&self, stream: u32) {
        let mut inner = self.lock();
        if let Some(mut line) = inner.lines.remove(&stream) {
            inner.bytes = inner.bytes.saturating_sub(line.skip());
            if line.told.is_some() {
                inner.closed.push_back(stream);
                self.news.notify_all();
            }
        }
        inner.turns.retain(|turn| *turn != stream);
    }

    /// They count from the next frame on.
    pub fn set(&self, stream: u32, settings: Settings) {
        if let Some(line) = self.lock().lines.get_mut(&stream)
            && line.settings != settings
        {
            line.settings = settings;
            line.settings_told = false;
        }
    }

    /// The stream was interrupted: what comes next does not follow.
    pub fn lost(&self, stream: u32) {
        let mut inner = self.lock();
        let Some(line) = inner.lines.get_mut(&stream) else {
            return;
        };
        line.is_broken = true;
        let free = line.skip();
        inner.bytes = inner.bytes.saturating_sub(free);
        inner.turns.retain(|turn| *turn != stream);
    }

    pub fn put(&self, stream: u32, frame: &Arc<Frame>) {
        let mut inner = self.lock();
        let Inner {
            lines,
            turns,
            bytes,
            ..
        } = &mut *inner;
        let Some(line) = lines.get_mut(&stream) else {
            return;
        };
        if let Some(bad) = &line.aside {
            if bad == frame.config() {
                return;
            }
            line.aside = None;
        }
        // Without the lost part the picture is wrong up to the next key frame, and what is wrong
        // changes. A key frame needs nothing of what waits, and the newest counts.
        let is_new_start = frame.is_key_frame() && !line.waiting.is_empty();
        let is_full = line.waiting.len() >= MOST_OF_STREAM
            || bytes.saturating_add(frame.payload().len()) > MOST_OF_ALL;
        if frame.lost_before() > 0 || is_new_start || is_full {
            *bytes = bytes.saturating_sub(line.skip());
        }
        if line.waits_for_key && !frame.is_key_frame() {
            return;
        }
        if bytes.saturating_add(frame.payload().len()) > MOST_OF_ALL {
            line.waits_for_key = true;
            return;
        }
        line.waits_for_key = false;
        let Choice::Take(compare) = line.pace.choose(frame) else {
            return;
        };
        *bytes = bytes.saturating_add(frame.payload().len());
        line.waiting.push_back((frame.clone(), compare));
        if !turns.contains(&stream) {
            turns.push_back(stream);
        }
        self.news.notify_all();
    }

    /// The next thing to say. Waits not longer than the time; `None`: there was nothing.
    pub fn next(&self, limit: Duration) -> Option<Orders> {
        let mut inner = self.lock();
        if inner.closed.is_empty() && inner.turns.is_empty() {
            let waited = self.news.wait_timeout(inner, limit);
            inner = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        if let Some(stream) = inner.closed.pop_front() {
            return Some((stream, vec![Order::Close]));
        }
        let stream = inner.turns.pop_front()?;
        let line = inner.lines.get_mut(&stream)?;
        let (frame, compare) = line.waiting.pop_front()?;
        let mut orders = Vec::with_capacity(4);
        if !line.settings_told {
            line.settings_told = true;
            orders.push(Order::Settings(line.settings));
        }
        if std::mem::take(&mut line.is_broken) {
            orders.push(Order::Forget);
        }
        if line.told.as_ref() != Some(frame.config()) {
            line.told = Some(frame.config().clone());
            orders.push(Order::Config(frame.config().clone()));
        }
        let is_more = !line.waiting.is_empty();
        let bytes = frame.payload().len();
        orders.push(Order::Frame { frame, compare });
        inner.bytes = inner.bytes.saturating_sub(bytes);
        if is_more {
            inner.turns.push_back(stream);
        }
        Some((stream, orders))
    }

    /// A new worker knows nothing.
    pub fn restart(&self) {
        let mut inner = self.lock();
        for line in inner.lines.values_mut() {
            line.skip();
            line.told = None;
            line.settings_told = false;
        }
        inner.turns.clear();
        inner.closed.clear();
        inner.bytes = 0;
    }

    /// The worker gets nothing more of this stream until its set-up changes.
    pub fn set_aside(&self, stream: u32) {
        let mut inner = self.lock();
        if let Some(line) = inner.lines.get_mut(&stream) {
            line.aside = line.told.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{config, frame, of_config};

    const SETTINGS: Settings = Settings {
        sensitivity: 50,
        threshold: 50,
    };
    const SOON: Duration = Duration::from_millis(1);

    fn queue(streams: u32) -> Queue {
        let queue = Queue::default();
        for stream in 0..streams {
            queue.open(stream, SETTINGS);
        }
        queue
    }

    /// In words, for a comparison: each order by its first letter, a frame by its second.
    fn said(orders: &Orders) -> (u32, String) {
        let words = orders.1.iter().map(|order| match order {
            Order::Settings(_) => "s".to_owned(),
            Order::Config(_) => "c".to_owned(),
            Order::Forget => "f".to_owned(),
            Order::Close => "x".to_owned(),
            Order::Frame { frame, .. } => {
                let at = frame.arrival().get() - crate::testing::START;
                (at / 40_000).to_string()
            }
        });
        (orders.0, words.collect::<Vec<_>>().join(" "))
    }

    fn next(queue: &Queue) -> Option<(u32, String)> {
        queue.next(SOON).as_ref().map(said)
    }

    #[test]
    fn the_worker_hears_all_it_needs_and_streams_take_turns() {
        let queue = queue(2);
        queue.put(0, &frame(0, false));
        assert_eq!(next(&queue), None);
        for number in 1..4 {
            queue.put(0, &frame(number, number == 1));
        }
        queue.put(1, &frame(3, true));
        assert_eq!(next(&queue), Some((0, "s c 1".into())));
        assert_eq!(next(&queue), Some((1, "s c 3".into())));
        assert_eq!(next(&queue), Some((0, "2".into())));
        queue.set(
            0,
            Settings {
                threshold: 9,
                ..SETTINGS
            },
        );
        assert_eq!(next(&queue), Some((0, "s 3".into())));
        queue.put(0, &of_config(config(2), 4, true, 0x65));
        assert_eq!(next(&queue), Some((0, "c 4".into())));
        queue.lost(0);
        queue.put(0, &frame(5, false));
        assert_eq!(next(&queue), None);
        queue.put(0, &frame(6, true));
        assert_eq!(next(&queue), Some((0, "f c 6".into())));
        queue.close(0);
        queue.put(0, &frame(7, true));
        assert_eq!(next(&queue), Some((0, "x".into())));
        assert_eq!(next(&queue), None);
    }

    #[test]
    fn the_newest_wins_and_the_queue_has_an_end() {
        let queue = queue(1);
        for number in 0..30 {
            queue.put(0, &frame(number, number % 25 == 0));
        }
        // The second key frame needs nothing of what waited before it.
        assert_eq!(next(&queue), Some((0, "s c 25".into())));
        // A long time without a key frame: all is left out until one comes.
        for number in 30..100 {
            queue.put(0, &frame(number, false));
        }
        assert_eq!(next(&queue), None);
        queue.put(0, &frame(100, true));
        assert_eq!(next(&queue), Some((0, "100".into())));
        assert_eq!(queue.lock().bytes, 0);
    }

    #[test]
    fn a_new_worker_hears_everything_again_and_nothing_old() {
        let queue = queue(1);
        queue.put(0, &frame(0, true));
        next(&queue);
        queue.put(0, &frame(1, false));
        queue.restart();
        queue.put(0, &frame(2, false));
        assert_eq!(next(&queue), None);
        queue.put(0, &frame(3, true));
        assert_eq!(next(&queue), Some((0, "s c 3".into())));
        assert_eq!(queue.lock().bytes, 0);
    }

    #[test]
    fn a_stream_set_aside_comes_back_with_another_set_up() {
        let queue = queue(1);
        queue.put(0, &frame(0, true));
        next(&queue);
        queue.set_aside(0);
        queue.restart();
        queue.put(0, &frame(1, true));
        assert_eq!(next(&queue), None);
        queue.put(0, &of_config(config(2), 2, true, 0x65));
        assert_eq!(next(&queue), Some((0, "s c 2".into())));
    }
}
