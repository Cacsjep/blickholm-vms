//! The mean brightness of each cell.

use crate::{CELLS, COLUMNS, Grey, ROWS};

/// Parts of a step of brightness.
pub const UNIT: u16 = 16;

/// In [`UNIT`]s, row by row.
pub type Means = Vec<u16>;

/// `None` for a picture without pixels, or whose bytes are fewer than it says.
pub fn means(grey: Grey<'_>) -> Option<Means> {
    let Grey {
        data,
        width,
        height,
        stride,
    } = grey;
    if width == 0 || height == 0 || stride < width {
        return None;
    }
    let mut means = Vec::with_capacity(CELLS);
    for row in 0..ROWS {
        let lines = part(row, ROWS, height)?;
        let mut sums = [0_u64; COLUMNS];
        for line in lines.clone() {
            let start = line.checked_mul(stride)?;
            let pixels = data.get(start..start.checked_add(width)?)?;
            for (column, sum) in sums.iter_mut().enumerate() {
                let cell = pixels.get(part(column, COLUMNS, width)?)?;
                *sum += cell.iter().map(|pixel| u64::from(*pixel)).sum::<u64>();
            }
        }
        for (column, sum) in sums.into_iter().enumerate() {
            let pixels = part(column, COLUMNS, width)?
                .len()
                .checked_mul(lines.len())?;
            let pixels = u64::try_from(pixels).ok()?;
            // At most 255 * 16.
            let mean = sum.checked_mul(u64::from(UNIT))?.checked_div(pixels)?;
            means.push(u16::try_from(mean).ok()?);
        }
    }
    Some(means)
}

/// The pixels of one of `of` parts of a side. A side with fewer pixels than parts gives some of
/// them to several.
fn part(number: usize, of: usize, side: usize) -> Option<std::ops::Range<usize>> {
    let start = number.checked_mul(side)? / of;
    let end = number.checked_add(1)?.checked_mul(side)? / of;
    Some(start..end.max(start + 1))
}
