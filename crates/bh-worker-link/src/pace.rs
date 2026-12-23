//! Which frames of a stream a worker needs, so that five pictures a second are compared and as
//! few as possible are decoded.

use bh_media::{Codec, Frame, units};

/// Pictures compared: five a second. A little less than that, because frames come unevenly.
const EVERY: i64 = 180_000;
/// Key frames so close together that they alone are enough.
const ENOUGH_KEYS: i64 = 200_000;
/// So often in a row. Two can be close by chance, when somebody asked for one, and what is left
/// out after them is missed until the next, which can be a long time.
const IN_A_ROW: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Leave,
    /// Others need it. With `true` its picture is compared, too.
    Take(bool),
}

#[derive(Default)]
pub(crate) struct Pace {
    /// When the last frame came whose picture is compared.
    compared: Option<i64>,
    last_key: Option<i64>,
    /// How many key frames in a row came soon after the one before.
    close_keys: u8,
}

impl Pace {
    /// After a break or a frame that was left out for want of time: nothing is known.
    pub fn restart(&mut self) {
        *self = Self::default();
    }

    pub fn choose(&mut self, frame: &Frame) -> Choice {
        let at = frame.arrival().get();
        // A clock that was set back does not stop it.
        let is_due = self
            .compared
            .is_none_or(|last| !(0..EVERY).contains(&at.saturating_sub(last)));
        let is_key = frame.is_key_frame();
        if is_key {
            let is_close = self
                .last_key
                .is_some_and(|last| (0..=ENOUGH_KEYS).contains(&at.saturating_sub(last)));
            self.close_keys = if is_close {
                self.close_keys.saturating_add(1)
            } else {
                0
            };
            self.last_key = Some(at);
        }
        let keys_are_enough = self.close_keys >= IN_A_ROW;
        if !is_due && (keys_are_enough || is_unreferenced(frame)) {
            return Choice::Leave;
        }
        if keys_are_enough && !is_key {
            return Choice::Leave;
        }
        if is_due {
            self.compared = Some(at);
        }
        Choice::Take(is_due)
    }
}

/// Whether no other picture is made from this one. H.264 says so for sure (`nal_ref_idc` is 0 in
/// each slice). H.265 says it only for pictures of the same layer in time, so none is left out.
fn is_unreferenced(frame: &Frame) -> bool {
    if frame.codec() != Codec::H264 || frame.is_key_frame() {
        return false;
    }
    let units = units(frame.payload()).unwrap_or_default();
    let mut slices = units
        .iter()
        .filter_map(|unit| unit.first())
        .filter(|header| (1..=5).contains(&(*header & 0x1f)))
        .peekable();
    slices.peek().is_some() && slices.all(|header| header & 0x60 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{frame, frame_of};

    /// A P slice that others need, and one that none does.
    const NEEDED: u8 = 0x41;
    const SPARE: u8 = 0x01;

    #[test]
    fn five_a_second_are_compared_and_what_they_need_is_decoded() {
        let mut pace = Pace::default();
        let chosen: Vec<Choice> = (0..25)
            .map(|number| pace.choose(&frame(number, number == 0)))
            .collect();
        for (number, choice) in chosen.iter().enumerate() {
            assert_eq!(*choice, Choice::Take(number % 5 == 0), "{number}");
        }
    }

    #[test]
    fn frames_that_no_other_needs_are_left_out() {
        let mut pace = Pace::default();
        let found: Vec<Choice> = (0..11)
            .map(|number| {
                let header = if number % 2 == 1 { SPARE } else { NEEDED };
                pace.choose(&frame_of(number, number == 0, header))
            })
            .collect();
        assert_eq!(found[1], Choice::Leave);
        assert_eq!(found[2], Choice::Take(false));
        // Due, so its picture is wanted although no other needs it.
        assert_eq!(found[5], Choice::Take(true));
        assert_eq!(found[7], Choice::Leave);
    }

    #[test]
    fn two_key_frames_close_by_chance_leave_nothing_out() {
        let mut pace = Pace::default();
        for number in 0..100 {
            let choice = pace.choose(&frame(number, number == 0 || number == 3));
            assert_ne!(choice, Choice::Leave, "{number}");
        }
    }

    #[test]
    fn key_frames_alone_are_enough_when_they_come_often() {
        let mut pace = Pace::default();
        // One in five. The fourth is the third in a row that came soon.
        let found: Vec<Choice> = (0..50)
            .map(|number| pace.choose(&frame(number, number % 5 == 0)))
            .collect();
        for (number, choice) in found.iter().enumerate().skip(15) {
            let expected = if number % 5 == 0 {
                Choice::Take(true)
            } else {
                Choice::Leave
            };
            assert_eq!(*choice, expected, "{number}");
        }
        // Only pictures that need no other: every fifth is taken.
        pace.restart();
        let taken = (0..50)
            .filter(|number| pace.choose(&frame(*number, true)) != Choice::Leave)
            .count();
        assert!((10..=12).contains(&taken), "{taken}");
    }
}
