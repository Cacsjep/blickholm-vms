//! The last frames of a stream in memory, from a start point on: for a viewer who joins, and for
//! the seconds before motion.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bh_media::Frame;

/// Bytes held for one stream, and for all of a server.
const MOST_OF_STREAM: usize = 64 * 1024 * 1024;
const MOST_OF_ALL: usize = 4 * 1024 * 1024 * 1024;

/// A frame with its number in the stream and the motion of the camera when it came.
#[derive(Debug, Clone)]
pub(crate) struct Held {
    pub number: u64,
    pub frame: Arc<Frame>,
    pub motion: bool,
    pub level: u8,
}

pub(crate) struct Buffer {
    held: VecDeque<Held>,
    /// The numbers of the start points in it.
    starts: VecDeque<u64>,
    bytes: usize,
    /// The bytes of all buffers of the server.
    all: Arc<AtomicUsize>,
    /// Microseconds wanted from before now.
    before: i64,
    is_short: bool,
}

impl Buffer {
    pub fn new(all: Arc<AtomicUsize>) -> Self {
        Self {
            held: VecDeque::new(),
            starts: VecDeque::new(),
            bytes: 0,
            all,
            before: 0,
            is_short: false,
        }
    }

    pub fn set_before(&mut self, seconds: u8) {
        let before = i64::from(seconds) * 1_000_000;
        if self.before != before {
            self.before = before;
            self.is_short = false;
        }
    }

    /// The memory was too small for the seconds that are wanted.
    pub fn is_short(&self) -> bool {
        self.is_short
    }

    pub fn push(&mut self, held: Held) {
        if held.frame.is_key_frame() {
            self.starts.push_back(held.number);
        } else if self.held.is_empty() {
            // It cannot be decoded without what came before.
            return;
        }
        let bytes = held.frame.payload().len();
        let wanted = held.frame.arrival().get().saturating_sub(self.before);
        self.bytes = self.bytes.saturating_add(bytes);
        self.all.fetch_add(bytes, Ordering::Relaxed);
        self.held.push_back(held);

        while self.second_start().is_some_and(|at| at <= wanted) {
            self.drop_group();
        }
        while self.is_over() {
            self.is_short = true;
            self.drop_group();
        }
    }

    fn is_over(&self) -> bool {
        // The group that is running is held also when the server is at its limit.
        self.bytes > MOST_OF_STREAM
            || (self.starts.len() > 1 && self.all.load(Ordering::Relaxed) > MOST_OF_ALL)
    }

    /// When the second start point arrived: before it the first is still needed.
    fn second_start(&self) -> Option<i64> {
        let number = self.starts.get(1)?;
        let held = self.held.get(self.index(*number)?)?;
        Some(held.frame.arrival().get())
    }

    /// Frames have numbers without a hole.
    fn index(&self, number: u64) -> Option<usize> {
        let first = self.held.front()?.number;
        usize::try_from(number.checked_sub(first)?).ok()
    }

    /// Takes out what lies before the second start point, or everything.
    fn drop_group(&mut self) {
        self.starts.pop_front();
        let until = self.starts.front().copied().unwrap_or(u64::MAX);
        while self.held.front().is_some_and(|held| held.number < until) {
            if let Some(held) = self.held.pop_front() {
                let bytes = held.frame.payload().len();
                self.bytes = self.bytes.saturating_sub(bytes);
                self.all.fetch_sub(bytes, Ordering::Relaxed);
            }
        }
    }

    pub fn clear(&mut self) {
        self.starts.clear();
        self.drop_group();
    }

    /// The number of the oldest frame.
    pub fn first(&self) -> Option<u64> {
        self.held.front().map(|held| held.number)
    }

    /// The number of the last start point that arrived not after a moment, else of the first.
    pub fn start_at(&self, moment: i64) -> Option<u64> {
        let arrived = |number: &&u64| {
            self.index(**number)
                .and_then(|index| self.held.get(index))
                .is_some_and(|held| held.frame.arrival().get() <= moment)
        };
        self.starts
            .iter()
            .rev()
            .find(arrived)
            .or(self.starts.front())
            .copied()
    }

    /// The frames from this number on.
    pub fn from(&self, number: u64) -> impl Iterator<Item = &Held> {
        self.held
            .iter()
            .skip_while(move |held| held.number < number)
    }

    /// The frames from the last start point on, which a decoder needs for the picture of now.
    pub fn group(&self) -> impl Iterator<Item = &Held> {
        self.from(self.starts.back().copied().unwrap_or(u64::MAX))
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::frame;

    fn filled(before: u8, frames: u32) -> (Buffer, Arc<AtomicUsize>) {
        let all = Arc::new(AtomicUsize::new(0));
        let mut buffer = Buffer::new(all.clone());
        buffer.set_before(before);
        for number in 0..frames {
            buffer.push(Held {
                number: u64::from(number),
                frame: frame(number, 100),
                motion: false,
                level: 0,
            });
        }
        (buffer, all)
    }

    #[test]
    fn it_reaches_back_to_the_start_point_before_the_wanted_second() {
        // Frame 260 came at 10.4 s; 3 s before is 7.4 s, in the group from 7 s on.
        let (buffer, _) = filled(3, 261);
        assert_eq!(buffer.first(), Some(175));
        assert_eq!(buffer.group().count(), 11);
        let at = |number: u32| frame(number, 1).arrival().get();
        assert_eq!(buffer.start_at(at(210)), Some(200));
        assert_eq!(buffer.start_at(at(0)), Some(175));
        assert_eq!(buffer.start_at(i64::MAX), Some(250));
        assert_eq!(buffer.from(255).count(), 6);
        assert!(!buffer.is_short());
    }

    #[test]
    fn its_memory_is_counted_and_given_back() {
        let (mut buffer, all) = filled(0, 30);
        let held: usize = buffer.from(0).map(|held| held.frame.payload().len()).sum();
        assert_eq!(
            (buffer.first(), all.load(Ordering::Relaxed)),
            (Some(25), held)
        );
        buffer.clear();
        assert_eq!((buffer.first(), all.load(Ordering::Relaxed)), (None, 0));
        // Without a start point nothing is of use.
        buffer.push(Held {
            number: 31,
            frame: frame(31, 100),
            motion: false,
            level: 0,
        });
        assert_eq!(buffer.first(), None);
    }

    #[test]
    fn a_full_server_leaves_the_running_group() {
        let (mut buffer, all) = filled(10, 60);
        all.fetch_add(MOST_OF_ALL, Ordering::Relaxed);
        buffer.push(Held {
            number: 60,
            frame: frame(60, 100),
            motion: false,
            level: 0,
        });
        assert_eq!(buffer.first(), Some(50));
        assert!(buffer.is_short());
    }
}
