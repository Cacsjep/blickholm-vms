//! Activity in the stream: motion guessed from the size of the encoded frames, without a look at a
//! picture, for as long as no worker does that. A frame between two key frames holds what changed, so it is small while nothing moves.
//!
//! What it cannot see: where something moves and what. It is blind where the camera sends a fixed
//! bit rate, because then all frames are of one size, and it takes rain or a flickering lamp for
//! motion. It costs a few additions for each frame.

use std::collections::VecDeque;

use bh_media::Frame;

use crate::motion::{Reading, Sensitivity};

/// The mean over this much video counts.
const WINDOW: i64 = 1_000_000;
/// Fewer frames in it say nothing.
const FEWEST: usize = 3;
const MOST: usize = 256;
/// Frames right after a key frame are larger or smaller by the camera's rate control.
const AFTER_KEY: u8 = 2;
/// Without a frame for so long, what was seen before is not compared any more.
const LOST: i64 = 3_000_000;
/// The first seconds only teach what is usual.
const LEARN: i64 = 3_000_000;
/// Motion ends after the size was usual for so long.
const HOLD: i64 = 2_000_000;

/// The value reaches 100 at this many times the usual size.
const FULL: f64 = 6.0;
/// Bytes added to each size, so that a few bytes more in a tiny frame are not much. A dark still
/// scene at 50 pictures a second has about 150 bytes a frame, and what moves there is spread over
/// many frames, so more than this would hide it.
const FLOOR: f64 = 100.0;
/// Motion ends when the value falls under this part of the threshold.
const OFF: f64 = 0.7;
const LOWEST_THRESHOLD: f64 = 5.0;

/// How fast the usual size follows, in seconds: down, up, and up during motion.
const DOWN: f64 = 5.0;
const UP: f64 = 60.0;
const UP_IN_MOTION: f64 = 600.0;
/// Motion for so long, and all the time of nearly one size, is a new usual size: a changed bit
/// rate, or the noise of the night. What moves changes its size.
const PLATEAU: i64 = 30_000_000;
const STEADY: f64 = 0.05;
/// The seconds over which "of one size" is judged.
const STEADY_OVER: f64 = 8.0;

pub(crate) struct Activity {
    /// The value from which on there is motion.
    threshold: f64,
    window: VecDeque<(i64, f64)>,
    after_key: u8,
    last: Option<i64>,
    learned: i64,
    /// Logarithms of sizes: the usual one, the recent one smoothed, and how far it strays.
    usual: Option<f64>,
    smooth: f64,
    strays: f64,
    on_since: Option<i64>,
    /// When the value last was high enough to go on.
    high: i64,
    value: f64,
}

impl Activity {
    pub fn new(sensitivity: Sensitivity) -> Self {
        Self {
            threshold: threshold(sensitivity),
            window: VecDeque::new(),
            after_key: 0,
            last: None,
            learned: 0,
            usual: None,
            smooth: 0.0,
            strays: 1.0,
            on_since: None,
            high: 0,
            value: 0.0,
        }
    }

    pub fn frame(&mut self, frame: &Frame) -> Reading {
        if frame.lost_before() > 0 {
            // What comes up to the next key frame repairs the loss, or fails to.
            self.after_key = 0;
        }
        let at = frame.arrival().get();
        self.size(at, frame.is_key_frame(), frame.payload().len())
    }

    /// The stream ended or was paused: what comes next does not follow.
    pub fn lost(&mut self) {
        self.forget();
    }

    pub fn set_sensitivity(&mut self, sensitivity: Sensitivity) {
        self.threshold = threshold(sensitivity);
    }

    /// The next frame: when, whether it is a key frame, and its size.
    fn size(&mut self, at: i64, is_key: bool, bytes: usize) -> Reading {
        let passed = self.last.map_or(0, |last| at.saturating_sub(last));
        if !(0..=LOST).contains(&passed) {
            self.forget();
        }
        self.last = Some(at);
        if is_key {
            self.after_key = 0;
            return self.reading();
        }
        self.after_key = self.after_key.saturating_add(1);
        if self.after_key <= AFTER_KEY {
            return self.reading();
        }
        let bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
        self.window.push_back((at, f64::from(bytes)));
        while self.window.len() > MOST
            || self
                .window
                .front()
                .is_some_and(|(first, _)| at.saturating_sub(*first) > WINDOW)
        {
            self.window.pop_front();
        }
        if self.window.len() >= FEWEST {
            self.learned = self.learned.saturating_add(passed.max(0));
            self.compare(at, passed);
        }
        self.reading()
    }

    fn compare(&mut self, at: i64, passed: i64) {
        let recent = (self.recent() + FLOOR).ln();
        let usual = *self.usual.get_or_insert(recent);
        self.value = (100.0 * (recent - usual) / FULL.ln()).clamp(0.0, 100.0);

        let seconds = seconds(passed);
        let share = |over: f64| (seconds / over).min(1.0);
        self.smooth += (recent - self.smooth) * share(STEADY_OVER);
        self.strays += ((recent - self.smooth).abs() - self.strays) * share(STEADY_OVER);

        let is_learning = self.learned < LEARN;
        if self.on_since.is_none() && self.value >= self.threshold && !is_learning {
            self.on_since = Some(at);
            self.high = at;
            // It has to prove itself steady anew.
            self.smooth = recent;
            self.strays = 1.0;
        }
        if self.value >= self.threshold * OFF {
            self.high = at;
        }
        if let Some(since) = self.on_since {
            let is_plateau = at.saturating_sub(since) >= PLATEAU && self.strays < STEADY;
            if is_plateau {
                self.usual = Some(recent);
                self.value = 0.0;
            }
            if is_plateau || at.saturating_sub(self.high) >= HOLD {
                self.on_since = None;
            }
        }
        let over = match (recent > usual, self.on_since.is_some()) {
            (false, _) => DOWN,
            (true, false) if is_learning => DOWN,
            (true, false) => UP,
            (true, true) => UP_IN_MOTION,
        };
        if let Some(usual) = &mut self.usual {
            *usual += (recent - *usual) * share(over);
        }
    }

    /// The mean size in the window without the largest: one odd frame is no motion.
    fn recent(&self) -> f64 {
        let sizes = || self.window.iter().map(|(_, bytes)| *bytes);
        let largest = sizes().fold(0.0, f64::max);
        let others = u32::try_from(self.window.len().saturating_sub(1)).unwrap_or(1);
        (sizes().sum::<f64>() - largest) / f64::from(others.max(1))
    }

    /// Nothing is known of what comes next, but the usual size stays.
    fn forget(&mut self) {
        self.window.clear();
        self.after_key = 0;
        self.on_since = None;
        self.value = 0.0;
        self.last = None;
    }

    fn reading(&self) -> Reading {
        Reading {
            is_on: self.on_since.is_some(),
            value: percent(self.value),
        }
    }
}

fn threshold(sensitivity: Sensitivity) -> f64 {
    f64::from(sensitivity.threshold()).max(LOWEST_THRESHOLD)
}

fn seconds(micros: i64) -> f64 {
    let micros = i32::try_from(micros.clamp(0, LOST)).unwrap_or_default();
    f64::from(micros) / 1_000_000.0
}

/// The whole part of a number from 0 to 100.
fn percent(value: f64) -> u8 {
    (0..=100_u8)
        .rev()
        .find(|whole| f64::from(*whole) <= value)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
