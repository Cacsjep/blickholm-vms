use super::*;

const WIDTH: usize = 640;
const HEIGHT: usize = 360;
/// The lines are longer than the picture, as a decoder leaves them.
const STRIDE: usize = 672;

const USUAL: Settings = Settings {
    sensitivity: 50,
    threshold: 50,
};

/// A picture of one brightness; what lies behind the lines is bright.
fn picture(brightness: u8) -> Vec<u8> {
    let mut data = vec![255; STRIDE * HEIGHT];
    for line in data.chunks_mut(STRIDE) {
        line[..WIDTH].fill(brightness);
    }
    data
}

fn grey(data: &[u8]) -> Grey<'_> {
    Grey {
        data,
        width: WIDTH,
        height: HEIGHT,
        stride: STRIDE,
    }
}

/// Paints cells, each of 10 x 10 pixels.
fn paint(data: &mut [u8], columns: std::ops::Range<usize>, rows: std::ops::Range<usize>, to: u8) {
    for y in rows.start * 10..rows.end * 10 {
        data[y * STRIDE + columns.start * 10..y * STRIDE + columns.end * 10].fill(to);
    }
}

fn compare(before: &[u8], now: &[u8], settings: Settings) -> Seen {
    let mut detector = Detector::default();
    assert_eq!(detector.feed(grey(before), settings), Seen::NOTHING);
    detector.feed(grey(now), settings)
}

#[test]
fn the_cells_that_changed_are_marked_where_they_are() {
    let before = picture(100);
    let mut now = before.clone();
    paint(&mut now, 3..5, 7..8, 160);
    paint(&mut now, 63..64, 35..36, 20);
    let seen = compare(&before, &now, USUAL);
    assert_eq!(seen.cells.count(), 3);
    for (column, row) in [(3, 7), (4, 7), (63, 35)] {
        assert!(seen.cells.has(column, row));
    }
    assert!(!seen.cells.has(5, 7) && !seen.cells.has(64, 34));
    // Cell 7 * 64 + 3 and the one after it.
    assert_eq!(seen.cells.0[56], 0b1_1000);
    assert!(seen.value > 0 && !seen.is_motion);
}

#[test]
fn a_still_picture_is_nothing_and_a_new_one_everything() {
    let (dark, bright) = (picture(40), picture(200));
    assert_eq!(compare(&dark, &dark, USUAL), Seen::NOTHING);
    let seen = compare(&dark, &bright, USUAL);
    assert_eq!((seen.value, seen.is_motion), (100, true));
    assert_eq!(seen.cells.count(), 2_304);
}

#[test]
fn sensitivity_is_the_difference_that_counts() {
    let before = picture(100);
    for (sensitivity, needed) in [(100, 3), (75, 6), (50, 12), (25, 24), (1, 48)] {
        let settings = Settings {
            sensitivity,
            threshold: 1,
        };
        let is_seen = |by: u8| {
            let mut now = before.clone();
            paint(&mut now, 0..1, 0..1, 100 + by);
            compare(&before, &now, settings).is_motion
        };
        assert!(is_seen(needed + 1), "{sensitivity}");
        assert!(!is_seen(needed - 1), "{sensitivity}");
    }
    // Numbers there are not are the nearest ones.
    assert_eq!((needed(0), needed(255)), (needed(1), needed(100)));
}

#[test]
fn noise_is_no_motion_even_at_the_finest() {
    let mut random = 7_u32;
    let mut noisy = || {
        let mut data = picture(90);
        for pixel in &mut data {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // Up to 5 steps up or down in each pixel.
            *pixel = pixel.saturating_add((random >> 16) as u8 % 11) - 5;
        }
        data
    };
    let settings = Settings {
        sensitivity: 100,
        threshold: 1,
    };
    assert_eq!(compare(&noisy(), &noisy(), settings), Seen::NOTHING);
}

#[test]
fn the_first_cells_count_the_most() {
    let expected = [
        (0, 0),
        (1, 10),
        (2, 17),
        (5, 28),
        (10, 37),
        (23, 49),
        (58, 64),
        (115, 74),
        (230, 85),
        (576, 100),
        (2_304, 100),
    ];
    for (cells, shown) in expected {
        assert!(
            value(cells).abs_diff(shown) <= 1,
            "{cells}: {}",
            value(cells)
        );
    }
    assert_eq!((value(0), value(576), value(2_304)), (0, 100, 100));
    assert!((1..=576).all(|cells| value(cells) >= value(cells - 1)));
}

#[test]
fn threshold_is_the_value_from_which_it_is_motion() {
    let before = picture(100);
    let mut now = before.clone();
    paint(&mut now, 10..15, 10..14, 180);
    let found = compare(&before, &now, USUAL).value;
    for (threshold, is_motion) in [(found, true), (found + 1, false), (1, true), (100, false)] {
        let settings = Settings { threshold, ..USUAL };
        assert_eq!(compare(&before, &now, settings).is_motion, is_motion);
    }
}

#[test]
fn what_does_not_follow_is_not_compared() {
    let (dark, bright) = (picture(40), picture(200));
    let mut detector = Detector::default();
    detector.feed(grey(&dark), USUAL);
    detector.forget();
    assert_eq!(detector.feed(grey(&bright), USUAL), Seen::NOTHING);
    let smaller = Grey {
        width: 320,
        height: 180,
        ..grey(&dark)
    };
    assert_eq!(detector.feed(smaller, USUAL), Seen::NOTHING);
}

#[test]
fn odd_sizes_and_missing_bytes_do_no_harm() {
    let (dark, bright) = (vec![0; 100], vec![200; 100]);
    let small = |data| Grey {
        data,
        width: 10,
        height: 10,
        stride: 10,
    };
    let mut detector = Detector::default();
    detector.feed(small(&dark), USUAL);
    assert_eq!(detector.feed(small(&bright), USUAL).value, 100);
    let broken = [
        Grey {
            height: 11,
            ..small(&dark)
        },
        Grey {
            stride: 9,
            ..small(&dark)
        },
        Grey {
            width: 0,
            ..small(&dark)
        },
        Grey {
            height: usize::MAX,
            stride: usize::MAX,
            ..small(&dark)
        },
    ];
    for grey in broken {
        assert_eq!(detector.feed(grey, USUAL), Seen::NOTHING);
    }
}
