//! Packets over UDP may overtake each other. This holds the early ones back for a moment, until
//! the missing one comes or is given up.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MAX_HELD: usize = 64;
/// Longer than packets overtake each other in a local network, shorter than anybody sees.
const WAIT: Duration = Duration::from_millis(30);
/// Farther from the expected number, the camera counts anew or very much is lost.
const FAR: u16 = 128;

#[derive(Default)]
pub struct Reorder {
    expected: Option<u16>,
    /// By their numbers, the next one first.
    held: Vec<(u16, Vec<u8>)>,
    /// Since when a packet is missing.
    since: Option<Instant>,
    ready: VecDeque<Vec<u8>>,
}

impl Reorder {
    /// `now` is the time of any clock that only runs forward. What is late or double is left out.
    pub fn put(&mut self, sequence: u16, packet: Vec<u8>, now: Instant) {
        let expected = *self.expected.get_or_insert(sequence);
        let ahead = sequence.wrapping_sub(expected);
        let behind = expected.wrapping_sub(sequence);
        if (1..=FAR).contains(&behind) {
            return;
        }
        if ahead > FAR {
            let held = std::mem::take(&mut self.held);
            self.ready
                .extend(held.into_iter().map(|(_, packet)| packet));
            self.ready.push_back(packet);
            self.expected = Some(sequence.wrapping_add(1));
            self.since = None;
            return;
        }
        let distance = |held: &(u16, Vec<u8>)| held.0.wrapping_sub(expected);
        let place = self.held.partition_point(|held| distance(held) < ahead);
        if self.held.get(place).is_some_and(|held| held.0 == sequence) {
            return;
        }
        self.held.insert(place, (sequence, packet));
        self.since.get_or_insert(now);
        self.settle(now);
    }

    /// Gives up what is missing for too long.
    pub fn settle(&mut self, now: Instant) {
        while let Some((sequence, _)) = self.held.first() {
            let sequence = *sequence;
            if Some(sequence) != self.expected {
                let waited = self
                    .since
                    .is_some_and(|since| now.saturating_duration_since(since) >= WAIT);
                if !waited && self.held.len() <= MAX_HELD {
                    return;
                }
                self.since = Some(now);
            }
            let (_, packet) = self.held.remove(0);
            self.ready.push_back(packet);
            self.expected = Some(sequence.wrapping_add(1));
        }
        self.since = None;
    }

    /// The next packet in order.
    pub fn take(&mut self) -> Option<Vec<u8>> {
        self.ready.pop_front()
    }

    /// When [`Reorder::settle`] has something to do.
    pub fn due(&self) -> Option<Instant> {
        self.since.map(|since| since + WAIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(reorder: &mut Reorder) -> Vec<u8> {
        std::iter::from_fn(|| reorder.take()).flatten().collect()
    }

    /// Each packet holds the last byte of its number.
    fn put(reorder: &mut Reorder, now: Instant, sequences: &[u16]) -> Vec<u8> {
        for sequence in sequences {
            reorder.put(*sequence, vec![sequence.to_be_bytes()[1]], now);
        }
        taken(reorder)
    }

    #[test]
    fn packets_are_put_in_order() {
        let (mut reorder, now) = (Reorder::default(), Instant::now());
        assert_eq!(put(&mut reorder, now, &[65_535]), [255]);
        assert_eq!(put(&mut reorder, now, &[2, 1, 2]), [0_u8; 0]);
        assert_eq!(put(&mut reorder, now, &[0]), [0, 1, 2]);
        assert_eq!(reorder.due(), None);
        // Late and double ones are gone.
        assert_eq!(put(&mut reorder, now, &[1, 2, 3]), [3]);
    }

    #[test]
    fn what_never_comes_is_given_up() {
        let (mut reorder, now) = (Reorder::default(), Instant::now());
        assert_eq!(put(&mut reorder, now, &[1, 3, 5]), [1]);
        let due = reorder.due().unwrap();
        reorder.settle(due - Duration::from_millis(1));
        assert_eq!(taken(&mut reorder), [0_u8; 0]);
        reorder.settle(due);
        assert_eq!(taken(&mut reorder), [3]);
        reorder.settle(due + WAIT);
        assert_eq!(taken(&mut reorder), [5]);
        assert_eq!(reorder.due(), None);
    }

    #[test]
    fn what_is_held_has_an_upper_end() {
        let (mut reorder, now) = (Reorder::default(), Instant::now());
        put(&mut reorder, now, &[0]);
        let many: Vec<u16> = (2..200).collect();
        assert_eq!(put(&mut reorder, now, &many).len(), many.len());
        assert!(reorder.held.len() <= MAX_HELD);
        // The camera counts anew.
        assert_eq!(put(&mut reorder, now, &[40_000, 40_001]), [64, 65]);
    }
}
