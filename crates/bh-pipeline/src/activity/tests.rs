use super::*;

const FRAME: i64 = 40_000;

/// A stream of 25 pictures a second with a key frame each second.
struct Series {
    activity: Activity,
    number: i64,
    /// A plain generator, so that every run is the same.
    noise: u64,
}

impl Series {
    fn new(sensitivity: u8) -> Self {
        Self {
            activity: Activity::new(Sensitivity::new(sensitivity).unwrap()),
            number: 0,
            noise: 7,
        }
    }

    /// From -1 to 1.
    fn noise(&mut self) -> f64 {
        self.noise = self.noise.wrapping_mul(6_364_136_223_846_793_005) ^ (self.noise >> 29);
        self.noise = self.noise.wrapping_add(1_442_695_040_888_963_407);
        let part = u32::try_from(self.noise >> 40).unwrap();
        f64::from(part) / f64::from(1_u32 << 23) - 1.0
    }

    /// Plays `seconds` of frames of about `bytes`, straying by a part of it. Returns for each
    /// second whether there was motion at its end.
    fn play(&mut self, seconds: i64, bytes: f64, strays: f64) -> Vec<bool> {
        self.wave(seconds, |_| bytes, strays)
    }

    fn wave(&mut self, seconds: i64, bytes: impl Fn(f64) -> f64, strays: f64) -> Vec<bool> {
        let mut found = Vec::new();
        for number in 0..seconds * 25 {
            let is_key = self.number % 25 == 0;
            let after = self.number % 25 <= 2;
            let time = f64::from(i32::try_from(number).unwrap()) / 25.0;
            let mut size = bytes(time) * (1.0 + strays * self.noise());
            if is_key {
                size = 60_000.0;
            } else if after {
                size *= 2.5;
            }
            let size = size.round() as usize;
            let reading = self.activity.size(self.number * FRAME, is_key, size);
            self.number += 1;
            if number % 25 == 24 {
                found.push(reading.is_on);
            }
        }
        found
    }

    fn value(&self) -> u8 {
        self.activity.reading().value
    }
}

fn none(found: &[bool]) -> bool {
    found.iter().all(|on| !on)
}

fn all(found: &[bool]) -> bool {
    found.iter().all(|on| *on)
}

#[test]
fn a_still_picture_is_no_motion() {
    for bytes in [60.0, 800.0, 9_000.0] {
        let mut series = Series::new(50);
        assert!(none(&series.play(300, bytes, 0.3)), "{bytes}");
        assert!(series.value() < 25, "{bytes}");
    }
}

#[test]
fn movement_is_found_and_ends() {
    let mut series = Series::new(50);
    series.play(30, 800.0, 0.2);
    // Someone walks through: the size goes up and down.
    let walk = |time: f64| 5_000.0 + 2_500.0 * (time * 1.3).sin();
    let found = series.wave(60, walk, 0.2);
    assert!(all(&found[1..]), "{found:?}");
    assert!(series.value() > 50);
    let found = series.play(30, 800.0, 0.2);
    // At once, but not before the hold time.
    assert!(found[0] && none(&found[4..]), "{found:?}");
}

#[test]
fn movement_is_found_in_the_tiny_frames_of_a_dark_scene() {
    let mut series = Series::new(50);
    assert!(none(&series.play(120, 150.0, 0.5)));
    assert!(series.value() < 25);
    let walk = |time: f64| 700.0 + 200.0 * (time * 1.3).sin();
    let found = series.wave(20, walk, 0.3);
    assert!(all(&found[1..]), "{found:?}");
}

#[test]
fn the_sensitivity_says_how_much_is_needed() {
    // Twice the size is a value of about 35.
    for (sensitivity, expected) in [(20, false), (50, false), (80, true), (100, true)] {
        let mut series = Series::new(sensitivity);
        series.play(30, 2_000.0, 0.02);
        let found = series.play(5, 4_200.0, 0.02);
        assert_eq!(found[2], expected, "{sensitivity}");
        assert!((30..45).contains(&series.value()), "{}", series.value());
    }
}

#[test]
fn another_bit_rate_becomes_the_usual_one() {
    let mut series = Series::new(50);
    series.play(60, 1_500.0, 0.1);
    let found = series.play(120, 8_000.0, 0.1);
    assert!(none(&found[60..]), "{found:?}");
    // Down again, and movement is still found there.
    assert!(none(&series.play(60, 1_500.0, 0.1)));
    assert!(series.play(5, 8_000.0, 0.1)[2]);
}

#[test]
fn the_noise_of_the_night_becomes_usual_too() {
    let mut series = Series::new(50);
    series.play(60, 1_000.0, 0.2);
    let found = series.play(240, 4_000.0, 0.3);
    assert!(none(&found[100..]), "{found:?}");
    assert!(none(&series.play(120, 1_000.0, 0.2)));
}

#[test]
fn a_lost_stretch_is_no_motion() {
    let mut series = Series::new(50);
    series.play(30, 800.0, 0.2);
    series.play(5, 6_000.0, 0.2);
    assert!(series.activity.reading().is_on);
    // A minute without a frame ends it, and the usual size is still known.
    series.number += 25 * 60;
    assert!(none(&series.play(20, 800.0, 0.2)));
    assert!(series.play(5, 6_000.0, 0.2)[2]);
    series.activity.lost();
    assert!(!series.activity.reading().is_on);
}

#[test]
fn odd_times_and_sizes_do_no_harm() {
    let mut activity = Activity::new(Sensitivity::new(100).unwrap());
    for at in [0, i64::MAX, i64::MIN, 5, 5, 5, 5, 5, 5] {
        for bytes in [0, usize::MAX] {
            let reading = activity.size(at, false, bytes);
            assert!(reading.value <= 100);
        }
    }
}
