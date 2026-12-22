//! When a frame is shown, by the clock of this server: distances come from the stream's own time,
//! and the link between both is corrected slowly, by the frames that arrived fastest. Plain
//! numbers in microseconds; nothing here asks a clock.

/// A stream's time that leaps further than this began anew.
const JUMP: i64 = 1_000_000;
/// The clocks may lie this far apart before the link is made anew; less is blended in.
const BLEND: i64 = 2_000_000;
/// Among this much video the fastest frame counts.
const WINDOW: i64 = 10_000_000;
/// One part in this many is corrected: 0.5 ms a second.
const SLOWNESS: i64 = 2_000;

/// Whether a frame goes on from the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Break {
    None,
    /// The stream's time leapt: something is missing.
    Lost,
    /// This server's clock was set.
    ClockSet,
}

struct Link {
    /// Clock of this server less time of the stream.
    offset: i64,
    /// What is still to be blended in.
    correct: i64,
    media: i64,
    arrival: i64,
    window: i64,
    /// The smallest offset in the window.
    best: i64,
}

#[derive(Default)]
pub(crate) struct Clock {
    link: Option<Link>,
    highest: Option<i64>,
}

impl Clock {
    /// After a pause the next frame makes a new link.
    pub fn restart(&mut self) {
        self.link = None;
    }

    pub fn place(&mut self, media: i64, arrival: i64) -> (i64, Break) {
        let mut found = Break::None;
        if let Some(link) = &mut self.link {
            found = link.follow(media, arrival);
            if found == Break::None {
                let time = media.saturating_add(link.offset);
                self.highest = self.highest.max(Some(time));
                return (time, found);
            }
        }
        let mut offset = arrival.saturating_sub(media);
        let mut time = arrival;
        if let Some(highest) = self.highest
            && time <= highest
        {
            // A little back is moved on, so time never runs backwards; far back, the clock was set.
            let back = highest.saturating_sub(time).saturating_add(1);
            if back <= BLEND {
                offset = offset.saturating_add(back);
                time = time.saturating_add(back);
            } else {
                found = Break::ClockSet;
            }
        }
        self.highest = Some(time);
        self.link = Some(Link {
            offset,
            correct: 0,
            media,
            arrival,
            window: media,
            best: i64::MAX,
        });
        (time, found)
    }
}

impl Link {
    fn follow(&mut self, media: i64, arrival: i64) -> Break {
        let step = media.saturating_sub(self.media);
        let waited = arrival.saturating_sub(self.arrival);
        // A stream with a frame every few seconds leaps too, but no further than the clock.
        if step < -JUMP || (step > JUMP && step.saturating_sub(waited) > JUMP) {
            return Break::Lost;
        }
        let offset = arrival.saturating_sub(media);
        if offset.saturating_sub(self.offset) < -BLEND {
            return Break::ClockSet;
        }
        self.best = self.best.min(offset);
        if media.saturating_sub(self.window) >= WINDOW {
            // Late frames are the network's doing; that not one was in time is the clock's.
            let error = self.best.saturating_sub(self.offset);
            if error > BLEND {
                return Break::ClockSet;
            }
            self.correct = error;
            self.window = media;
            self.best = i64::MAX;
        }
        let most = step.max(0) / SLOWNESS;
        let now = self.correct.clamp(-most, most);
        self.offset = self.offset.saturating_add(now);
        self.correct = self.correct.saturating_sub(now);
        self.media = media;
        self.arrival = arrival;
        Break::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000_000;
    const FRAME: i64 = 40_000;

    #[test]
    fn distances_come_from_the_stream_and_not_from_the_arrival() {
        let mut clock = Clock::default();
        clock.place(500, DAY);
        for (number, late) in [(1, 3_000), (2, 90_000), (3, 0), (5, 0), (4, 100_000)] {
            let media = 500 + number * FRAME;
            let (time, found) = clock.place(media, DAY + number * FRAME + late);
            assert_eq!((time, found), (DAY + number * FRAME, Break::None));
        }
    }

    #[test]
    fn a_small_difference_is_blended_in_slowly() {
        let mut clock = Clock::default();
        clock.place(0, DAY);
        let mut last = DAY;
        for number in 1..=25 * 60 {
            let media = number * FRAME;
            let (time, found) = clock.place(media, DAY + media + 1_000_000);
            assert_eq!(found, Break::None);
            assert!((FRAME..=FRAME + 20).contains(&(time - last)));
            last = time;
        }
        let ahead = last - DAY - 60_000_000;
        assert!((20_000..=30_000).contains(&ahead), "{ahead}");
    }

    #[test]
    fn a_leap_of_the_stream_is_a_loss_but_a_slow_stream_is_not() {
        let mut clock = Clock::default();
        clock.place(0, DAY);
        assert_eq!(
            clock.place(5_000_000, DAY + 5_000_000),
            (DAY + 5_000_000, Break::None)
        );
        assert_eq!(
            clock.place(900_000_000, DAY + 5_040_000),
            (DAY + 5_040_000, Break::Lost)
        );
        assert_eq!(
            clock.place(0, DAY + 5_080_000),
            (DAY + 5_080_000, Break::Lost)
        );
    }

    #[test]
    fn a_clock_that_was_set_is_noticed() {
        let mut clock = Clock::default();
        clock.place(0, DAY);
        // Back by an hour: at once.
        let back = DAY - 3_600_000_000;
        assert_eq!(clock.place(FRAME, back), (back, Break::ClockSet));
        // Ahead by an hour: when no frame of a window came in time.
        let ahead = (2..=600)
            .map(|number| clock.place(number * FRAME, DAY + number * FRAME).1)
            .filter(|found| *found == Break::ClockSet)
            .count();
        assert_eq!(ahead, 1);
    }

    #[test]
    fn time_never_runs_backwards_after_a_pause() {
        let mut clock = Clock::default();
        clock.place(0, DAY);
        clock.place(FRAME, DAY);
        clock.restart();
        let (time, found) = clock.place(77, DAY + 10);
        assert_eq!((time, found), (DAY + FRAME + 1, Break::None));
    }

    #[test]
    fn numbers_at_their_ends_do_no_harm() {
        let mut clock = Clock::default();
        for media in [0, i64::MAX, 0, i64::MIN, i64::MAX] {
            for arrival in [0, i64::MAX, i64::MIN, 5] {
                clock.place(media, arrival);
            }
        }
    }
}
