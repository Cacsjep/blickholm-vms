//! The pictures in the tray and on the window: the mark, and in the tray the state of the service
//! as a dot and the kind of server as a small sign beside it. Drawn in code at the size asked for.

use std::sync::LazyLock;

use bh_model::service::{RecordingRole, ServiceKind};

use crate::mark;
use crate::state::State;

/// Pixels as RGBA, row by row, of a square.
pub(crate) struct Picture {
    pub(crate) rgba: Vec<u8>,
    pub(crate) side: u32,
}

/// What the tray icon shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) state: State,
    pub(crate) service: ServiceKind,
    /// Unknown before the first answer of a recording server.
    pub(crate) role: Option<RecordingRole>,
    /// Whether the taskbar is light.
    pub(crate) is_light: bool,
}

type Colour = [u8; 3];

/// The square is 1 wide and 1 high. The mark lies at the left, the dot and the sign at the right.
const MARK_X: f32 = 0.02;
const DOT: (f32, f32) = (0.79, 0.79);
const SIGN: (f32, f32) = (0.79, 0.21);
const RADIUS: f32 = 0.2;
/// The gap around dot and sign, in which the mark is cut away.
const GAP: f32 = 0.07;

/// Each pixel is looked at in this many rows and columns of points.
const POINTS: u8 = 4;

/// The tray icon, `side` pixels wide and high.
pub(crate) fn tray(shown: Shown, side: u32) -> Picture {
    let mark_colour = if shown.is_light {
        [0x1c, 0x1c, 0x1e]
    } else {
        [0xff; 3]
    };
    let dot_colour = state_colour(shown.state, shown.is_light);
    draw(side, |x, y| {
        let from = |middle: (f32, f32)| (x - middle.0, y - middle.1);
        let (dot, sign) = (from(DOT), from(SIGN));
        let (to_dot, to_sign) = (dot.0.hypot(dot.1), sign.0.hypot(sign.1));
        if to_dot <= RADIUS {
            return Some(dot_colour);
        }
        if to_sign <= RADIUS {
            let is_covered = sign_covers(shown, sign.0 / RADIUS, sign.1 / RADIUS);
            return is_covered.then_some(mark_colour);
        }
        if to_dot.min(to_sign) <= RADIUS + GAP {
            return None;
        }
        let at = ((x - MARK_X) * mark::HEIGHT, y * mark::HEIGHT);
        mark::covers(at).then_some(mark_colour)
    })
}

/// The signs for the kinds of server, each in a circle of radius 1 around 0,0; y grows downwards.
/// The one place to change them.
fn sign_covers(shown: Shown, x: f32, y: f32) -> bool {
    let is_ring = x.hypot(y) >= 0.55;
    match (shown.service, shown.role) {
        (ServiceKind::Management, _) => is_ring,
        (ServiceKind::Recording, Some(RecordingRole::Failover)) => is_ring || x <= 0.0,
        (ServiceKind::Recording, _) => true,
    }
}

/// `--green`, `--orange`, `--red` and `--sec` of `web/kit/design/tokens.css`, which are the tones
/// ok, warn, bad and none of a badge; of its dark theme for a dark taskbar, else of its light one.
fn state_colour(state: State, is_light: bool) -> Colour {
    match (state, is_light) {
        (State::Running, false) => [0x5e, 0xd8, 0x8a],
        (State::Running, true) => [0x1a, 0x7f, 0x4b],
        (State::Working, false) => [0xff, 0x9f, 0x0a],
        (State::Working, true) => [0xa8, 0x4e, 0x00],
        (State::Problem, false) => [0xff, 0x69, 0x61],
        (State::Problem, true) => [0xc4, 0x00, 0x1a],
        (State::Unreachable, false) => [0xa1, 0xa1, 0xa8],
        (State::Unreachable, true) => [0x63, 0x63, 0x68],
    }
}

/// The master file of the icon on a square; below its side, the radius of its corners, its colour.
const FAVICON: &str = include_str!("../../../web/brand/favicon.svg");
const TILE: f32 = 128.0;
const TILE_CORNER: f32 = 24.0;
const TILE_COLOUR: Colour = [0x05, 0x05, 0x07];
/// Where the mark lies on the square, as the master file says.
static TILE_MARK: LazyLock<(f32, f32)> = LazyLock::new(|| translation(FAVICON).unwrap_or_default());

/// The numbers of the first `translate(x y)` of an SVG.
fn translation(svg: &str) -> Option<(f32, f32)> {
    let (_, rest) = svg.split_once("translate(")?;
    let (numbers, _) = rest.split_once(')')?;
    let (x, y) = numbers.split_once([' ', ','])?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// The icon of the window: the mark in white on a black square with round corners.
pub(crate) fn window(side: u32) -> Picture {
    draw(side, |x, y| {
        let (x, y) = (x * TILE, y * TILE);
        if mark::covers((x - TILE_MARK.0, y - TILE_MARK.1)) {
            return Some([0xff; 3]);
        }
        let beyond = |at: f32| ((at - TILE / 2.0).abs() - (TILE / 2.0 - TILE_CORNER)).max(0.0);
        (beyond(x).hypot(beyond(y)) <= TILE_CORNER).then_some(TILE_COLOUR)
    })
}

/// Draws a square from the colour at each point, or none. A pixel is the mean of its points.
fn draw(side: u32, colour_at: impl Fn(f32, f32) -> Option<Colour>) -> Picture {
    let place = |pixel: u32, point: u8| {
        (pixel as f32 + (f32::from(point) + 0.5) / f32::from(POINTS)) / side as f32
    };
    let count = u32::from(POINTS) * u32::from(POINTS);
    let mut rgba = Vec::new();
    for (row, column) in (0..side).flat_map(|row| (0..side).map(move |column| (row, column))) {
        let (mut red, mut green, mut blue, mut covered) = (0, 0, 0, 0);
        for (down, right) in (0..POINTS).flat_map(|down| (0..POINTS).map(move |r| (down, r))) {
            if let Some([r, g, b]) = colour_at(place(column, right), place(row, down)) {
                red += u32::from(r);
                green += u32::from(g);
                blue += u32::from(b);
                covered += 1;
            }
        }
        // The colour of the covered part; how much is covered is the last value.
        let mean = |sum: u32| (sum / covered.max(1)) as u8;
        rgba.extend([
            mean(red),
            mean(green),
            mean(blue),
            (covered * 255 / count) as u8,
        ]);
    }
    Picture { rgba, side }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOWN: Shown = Shown {
        state: State::Running,
        service: ServiceKind::Management,
        role: None,
        is_light: false,
    };

    fn at(picture: &Picture, x: f32, y: f32) -> [u8; 4] {
        let pixel = |part: f32| (part * picture.side as f32) as usize;
        let start = (pixel(y) * picture.side as usize + pixel(x)) * 4;
        picture.rgba[start..start + 4].try_into().unwrap()
    }

    #[test]
    fn every_size_has_its_pixels() {
        for side in [16, 20, 24, 32, 48] {
            for picture in [tray(SHOWN, side), window(side)] {
                assert_eq!(picture.side, side);
                assert_eq!(picture.rgba.len(), (side * side * 4) as usize);
            }
        }
    }

    #[test]
    fn mark_dot_and_gap_lie_where_they_belong() {
        for (is_light, mark, dot) in [
            (false, [0xff, 0xff, 0xff, 0xff], [0x5e, 0xd8, 0x8a, 0xff]),
            (true, [0x1c, 0x1c, 0x1e, 0xff], [0x1a, 0x7f, 0x4b, 0xff]),
        ] {
            let picture = tray(Shown { is_light, ..SHOWN }, 48);
            // The middle of the left hexagon.
            assert_eq!(at(&picture, 0.185, 0.5), mark);
            assert_eq!(at(&picture, DOT.0, DOT.1), dot);
            assert_eq!(at(&picture, DOT.0 - RADIUS - GAP / 2.0, DOT.1)[3], 0);
            assert_eq!(at(&picture, 0.0, 0.0)[3], 0);
        }
    }

    #[test]
    fn each_kind_of_server_has_its_sign() {
        let covered = |service, role| {
            let shown = Shown {
                service,
                role,
                ..SHOWN
            };
            // Left and right of the middle, and at the edge.
            [-0.3, 0.3, 0.8].map(|x| sign_covers(shown, x, 0.0))
        };
        assert_eq!(covered(ServiceKind::Management, None), [false, false, true]);
        let recording = |role| covered(ServiceKind::Recording, role);
        assert_eq!(recording(None), [true; 3]);
        assert_eq!(recording(Some(RecordingRole::Active)), [true; 3]);
        assert_eq!(
            recording(Some(RecordingRole::Failover)),
            [true, false, true]
        );
    }

    #[test]
    fn the_window_icon_is_the_favicon() {
        for part in ["viewBox=\"0 0 128 128\"", "rx=\"24\" fill=\"#050507\""] {
            assert!(FAVICON.contains(part), "{part}");
        }
        assert!(translation(FAVICON).is_some());
        assert_eq!(
            translation("<g transform=\"translate(3 7.5)\">"),
            Some((3.0, 7.5))
        );
        let picture = window(48);
        assert_eq!(at(&picture, 0.0, 0.0)[3], 0);
        assert_eq!(at(&picture, 0.1, 0.5), [0x05, 0x05, 0x07, 0xff]);
        assert_eq!(at(&picture, 0.5, 0.225), [0xff; 4]);
    }
}
