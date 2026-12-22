//! The pictures: a chequered block of 48 x 48 pixels that wanders over a grey ground. H.264
//! baseline, written without an encoder. What is coloured is stored as plain samples (I_PCM):
//!
//! - A key frame (IDR) holds the block and a rim of plain grey right of it and under it. All other
//!   macroblocks are predicted from their neighbours, and the rim keeps that grey.
//! - A frame between (P) repeats the one before; only where the block was and is now it holds
//!   samples. So it has some 10 bytes while nothing moves, and thousands when the block does.

use std::time::{Duration, Instant};

use bh_rtp::testing::{H264_PPS, Writer, h264_sps};
use bh_rtsp::testing::camera::{Pictures, Show};

pub const WIDTH: u32 = 320;
pub const HEIGHT: u32 = 240;

/// 10 pictures a second, a key frame each second.
const EVERY: Duration = Duration::from_millis(100);
const GOP: u32 = 10;

/// In macroblocks of 16 x 16 pixels, as everything below.
const ACROSS: u32 = WIDTH / 16;
const DOWN: u32 = HEIGHT / 16;
const BLOCK: u32 = 3;

const GREY: u32 = 128;
/// Of the block: Cb and Cr, a red.
const COLOURS: [u32; 2] = [90, 200];

pub(crate) struct Film {
    began: Instant,
    motion_every: Option<Duration>,
}

impl Film {
    pub fn new(motion_every: Option<Duration>) -> Self {
        Self {
            began: Instant::now(),
            motion_every,
        }
    }
}

impl Pictures for Film {
    fn sets(&self) -> [Vec<u8>; 2] {
        [h264_sps(WIDTH, HEIGHT), H264_PPS.to_vec()]
    }

    fn every(&self) -> Duration {
        EVERY
    }

    /// Each viewer has a block of its own, but all see it move at the same time.
    fn begin(&self) -> Box<dyn Show> {
        let (began, every) = (self.began, self.motion_every);
        let moves = move || match every {
            Some(every) => began.elapsed().as_millis() / every.as_millis().max(1) % 2 == 1,
            None => true,
        };
        Box::new(Wandering {
            moves: Box::new(moves),
            steps: 0,
            since_key: 0,
            odd_key: false,
        })
    }
}

struct Wandering {
    moves: Box<dyn Fn() -> bool + Send>,
    /// How often the block moved.
    steps: u32,
    /// Pictures since the last key frame, that one included. 0: there was none.
    since_key: u32,
    odd_key: bool,
}

impl Show for Wandering {
    fn next(&mut self, key_asked: bool) -> Vec<u8> {
        let before = Block::after(self.steps);
        self.steps = self.steps.wrapping_add(u32::from((self.moves)()));
        let block = Block::after(self.steps);
        if key_asked || self.since_key == 0 || self.since_key >= GOP {
            self.since_key = 1;
            self.odd_key = !self.odd_key;
            return key_frame(block, self.odd_key);
        }
        let number = self.since_key;
        self.since_key += 1;
        frame_between(before, block, number)
    }
}

/// Where the block is, and how bright.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Block {
    x: u32,
    y: u32,
    dark: u32,
}

impl Block {
    /// Row by row, to the right and back, then from the top again.
    fn after(steps: u32) -> Self {
        let places = ACROSS - BLOCK + 1;
        let (row, along) = (steps / places, steps % places);
        Self {
            x: if row.is_multiple_of(2) {
                along
            } else {
                places - 1 - along
            },
            y: row % (DOWN - BLOCK + 1),
            dark: 40 + steps % 128,
        }
    }

    fn covers(self, x: u32, y: u32) -> bool {
        (self.x..self.x + BLOCK).contains(&x) && (self.y..self.y + BLOCK).contains(&y)
    }

    /// Right of the block or under it.
    fn is_rim(self, x: u32, y: u32) -> bool {
        let covers =
            |x: Option<u32>, y: Option<u32>| x.zip(y).is_some_and(|(x, y)| self.covers(x, y));
        !self.covers(x, y)
            && (covers(x.checked_sub(1), Some(y)) || covers(Some(x), y.checked_sub(1)))
    }

    fn is_plain(self, x: u32, y: u32) -> bool {
        self.covers(x, y) || self.is_rim(x, y)
    }
}

fn macroblocks() -> impl Iterator<Item = (u32, u32)> {
    (0..DOWN).flat_map(|y| (0..ACROSS).map(move |x| (x, y)))
}

/// The names of the parts are those of the standard (H.264, 7.3.3 and 7.3.5).
fn key_frame(block: Block, odd: bool) -> Vec<u8> {
    let mut slice = Writer::new(&[0x65]);
    // first_mb_in_slice, slice_type (I), pic_parameter_set_id, frame_num
    slice.ue(0).ue(7).ue(0).bits(0, 4);
    // idr_pic_id: two key frames in a row have different ones. Then dec_ref_pic_marking.
    slice.ue(u32::from(odd)).bits(0, 2);
    // slice_qp_delta, disable_deblocking_filter_idc
    slice.ue(0).ue(1);
    for (x, y) in macroblocks() {
        if block.is_plain(x, y) {
            samples(slice.ue(25), block, x, y);
            continue;
        }
        // I_16x16 with the mean of the neighbours and nothing added: mb_type,
        // intra_chroma_pred_mode, mb_qp_delta.
        slice.ue(3).ue(0).ue(0);
        // coeff_token for "no coefficients". Its form depends on how many the neighbours have:
        // 16 in one of plain samples, else none.
        let left = x.checked_sub(1).map(|x| block.is_plain(x, y));
        let above = y.checked_sub(1).map(|y| block.is_plain(x, y));
        if left == Some(true) || above == Some(true) {
            slice.bits(3, 6);
        } else {
            slice.bits(1, 1);
        }
    }
    slice.unit()
}

/// `number` counts from the key frame, which is 0.
fn frame_between(before: Block, block: Block, number: u32) -> Vec<u8> {
    let mut slice = Writer::new(&[0x41]);
    // first_mb_in_slice, slice_type (P), pic_parameter_set_id, frame_num
    slice.ue(0).ue(5).ue(0).bits(number, 4);
    // num_ref_idx_active_override, ref_pic_list_modification, adaptive_ref_pic_marking_mode
    slice.bits(0, 3);
    // slice_qp_delta, disable_deblocking_filter_idc
    slice.ue(0).ue(1);
    let mut skipped = 0;
    for (x, y) in macroblocks() {
        if before != block && (before.covers(x, y) || block.covers(x, y)) {
            samples(slice.ue(skipped).ue(30), block, x, y);
            skipped = 0;
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        slice.ue(skipped);
    }
    slice.unit()
}

/// The 256 samples of brightness and twice 64 of colour of one macroblock (I_PCM).
fn samples(slice: &mut Writer, block: Block, x: u32, y: u32) {
    slice.align();
    let is_block = block.covers(x, y);
    for at in 0..256 {
        let light = (at % 16 / 8 + at / 16 / 8) % 2 == 1;
        let sample = match (is_block, light) {
            (false, _) => GREY,
            (true, true) => 235,
            (true, false) => block.dark,
        };
        slice.bits(sample, 8);
    }
    for colour in COLOURS {
        for _ in 0..64 {
            slice.bits(if is_block { colour } else { GREY }, 8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_small_while_nothing_moves() {
        let mut show = Wandering {
            moves: Box::new(|| false),
            steps: 0,
            since_key: 0,
            odd_key: false,
        };
        let still: Vec<_> = (0..GOP).map(|_| show.next(false)).collect();
        assert_eq!(still[0][0], 0x65);
        assert!(
            still[1..]
                .iter()
                .all(|unit| unit[0] == 0x41 && unit.len() < 20)
        );
        assert_eq!(show.next(false)[0], 0x65);
        assert_eq!(show.next(true)[0], 0x65);

        show.moves = Box::new(|| true);
        // Over the end of the way and back to its beginning.
        for number in 0..700 {
            let unit = show.next(false);
            let is_key = unit[0] == 0x65;
            assert_eq!(is_key, number % GOP == GOP - 1, "{number}");
            // Macroblocks of plain samples, 384 bytes each. Between key frames: where the block was
            // and is. In a key frame: the block and its rim, of which nothing is left in the
            // corner at the bottom right.
            let fewest = if is_key { 9 } else { 12 };
            let size = unit.len();
            assert!((fewest * 384..8_000).contains(&size), "{number}: {size}");
        }
    }

    #[test]
    fn the_block_stays_in_the_picture() {
        for steps in 0..1_000 {
            let block = Block::after(steps);
            let covered = macroblocks().filter(|(x, y)| block.covers(*x, *y));
            assert_eq!(covered.count(), 9, "{steps}");
        }
    }

    /// The same stream was decoded with FFmpeg and with Chrome; this keeps its shortest frame.
    #[test]
    fn a_still_frame_is_what_was_decoded() {
        let block = Block::after(0);
        let frame = frame_between(block, block, 1);
        assert_eq!(frame, [0x41, 0x9a, 0x22, 0x80, 0x25, 0xb0]);
    }
}
