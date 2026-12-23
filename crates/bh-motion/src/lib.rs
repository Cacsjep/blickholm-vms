//! Finds motion in grey pictures: which cells of a grid changed since the picture before, and how
//! much that is. Plain code without I/O; it may use nothing but the standard library.
//!
//! Who decodes the pictures, how often one is looked at, and how long motion lasts after the last
//! change is decided elsewhere.

mod grid;

use grid::{Means, means};

pub const COLUMNS: usize = 64;
pub const ROWS: usize = 36;
pub const CELLS: usize = COLUMNS * ROWS;
pub const CELL_BYTES: usize = CELLS / 8;

/// The brightness of a picture, line by line.
#[derive(Debug, Clone, Copy)]
pub struct Grey<'a> {
    pub data: &'a [u8],
    pub width: usize,
    pub height: usize,
    /// Bytes from one line to the next.
    pub stride: usize,
}

/// Both from 1 to 100; what lies outside counts as the nearest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// How little a cell must change to count.
    pub sensitivity: u8,
    /// The value from which on it is motion.
    pub threshold: u8,
}

/// One bit for each cell, row by row from the top left. Cell `n` is bit `n % 8` of byte `n / 8`,
/// the lowest bit first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Cells(pub [u8; CELL_BYTES]);

impl Cells {
    pub const NONE: Self = Self([0; CELL_BYTES]);

    pub fn count(&self) -> u32 {
        self.0.iter().map(|byte| byte.count_ones()).sum()
    }

    pub fn has(&self, column: usize, row: usize) -> bool {
        if column >= COLUMNS || row >= ROWS {
            return false;
        }
        let number = row * COLUMNS + column;
        self.0
            .get(number / 8)
            .is_some_and(|byte| (byte >> (number % 8)) & 1 == 1)
    }
}

/// Not 288 numbers.
impl std::fmt::Debug for Cells {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cells({} of {CELLS})", self.count())
    }
}

/// What one picture shows against the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    /// How much changed, from 0 to 100.
    pub value: u8,
    pub is_motion: bool,
    pub cells: Cells,
}

impl Seen {
    pub const NOTHING: Self = Self {
        value: 0,
        is_motion: false,
        cells: Cells::NONE,
    };
}

/// The detector of one stream.
#[derive(Default)]
pub struct Detector {
    before: Option<Before>,
}

struct Before {
    width: usize,
    height: usize,
    means: Means,
}

impl Detector {
    /// The next picture. The first one, and the first of another size, show no motion, because
    /// there is nothing to compare with.
    pub fn feed(&mut self, grey: Grey<'_>, settings: Settings) -> Seen {
        let Some(means) = means(grey) else {
            self.before = None;
            return Seen::NOTHING;
        };
        let now = Before {
            width: grey.width,
            height: grey.height,
            means,
        };
        let before = self.before.replace(now);
        let (Some(before), Some(now)) = (before, &self.before) else {
            return Seen::NOTHING;
        };
        if (before.width, before.height) != (now.width, now.height) {
            return Seen::NOTHING;
        }
        let needed = needed(settings.sensitivity);
        let mut cells = Cells::NONE;
        for (byte, (now, before)) in cells
            .0
            .iter_mut()
            .zip(now.means.chunks(8).zip(before.means.chunks(8)))
        {
            for (bit, (now, before)) in now.iter().zip(before).enumerate() {
                *byte |= u8::from(now.abs_diff(*before) >= needed) << bit;
            }
        }
        let value = value(cells.count());
        Seen {
            value,
            is_motion: value >= settings.threshold.clamp(1, 100),
            cells,
        }
    }

    /// What comes next does not follow, as after a break of the stream.
    pub fn forget(&mut self) {
        self.before = None;
    }
}

/// The smallest and the largest difference that can be asked for, in steps of brightness from 0 to
/// 255. The mean of a cell strays by less than the smallest one from the noise of a sensor and
/// from what the encoder makes of a still picture.
const FINEST: f64 = 3.0;
const COARSEST: f64 = 48.0;

/// How much the mean of a cell has to differ, in the unit of [`Means`]. Each step of sensitivity
/// is the same part finer: 100 is 3 steps of brightness, 75 is 6, 50 is 12, 25 is 24, 1 is 48.
fn needed(sensitivity: u8) -> u16 {
    let coarse = f64::from(100 - sensitivity.clamp(1, 100)) / 99.0;
    let steps = FINEST * (COARSEST / FINEST).powf(coarse);
    let wanted = steps * f64::from(grid::UNIT);
    // From 48 to 768, so nothing is cut but the part behind the point.
    wanted.round() as u16
}

/// So many changed cells, a quarter of the picture, and more are the value 100.
const FULL: u32 = 576;

/// The value of a number of changed cells: `100 * ln(1 + cells) / ln(1 + 576)`. People see a
/// small thing that moves in a large picture, so the first cells count the most:
///
/// | cells | 0 | 1 | 2 | 5 | 10 | 23 (1 %) | 58 (2.5 %) | 115 (5 %) | 230 (10 %) | 576 (25 %) |
/// | value | 0 | 10 | 17 | 28 | 37 | 49 | 64 | 74 | 85 | 100 |
fn value(cells: u32) -> u8 {
    let share = f64::from(cells.min(FULL)).ln_1p() / f64::from(FULL).ln_1p();
    (share * 100.0) as u8
}

#[cfg(test)]
mod tests;
