//! The mark of the maker, read from its master file and drawn without a change of its shape.

use std::sync::LazyLock;

/// The master file. Its picture is 78 wide and `HEIGHT` high, and each shape has a line of `LINE`
/// around it, half of it outside, with round corners.
const MASTER: &str = include_str!("../../../web/brand/blickholm-diamond-white.svg");
pub(crate) const HEIGHT: f32 = 113.0;
const LINE: f32 = 2.0;

type Point = (f32, f32);

static SHAPES: LazyLock<Vec<Vec<Point>>> = LazyLock::new(|| polygons(MASTER));

/// Whether the mark covers this point of its picture.
pub(crate) fn covers(point: Point) -> bool {
    SHAPES.iter().any(|shape| {
        let mut is_inside = false;
        let next = shape.iter().cycle().skip(1);
        for (&from, &to) in shape.iter().zip(next) {
            if distance(point, from, to) <= LINE / 2.0 {
                return true;
            }
            // A ray to the right crosses the edge of a shape an odd number of times from inside.
            if (from.1 > point.1) != (to.1 > point.1) {
                let along = (point.1 - from.1) / (to.1 - from.1);
                if point.0 < from.0 + along * (to.0 - from.0) {
                    is_inside = !is_inside;
                }
            }
        }
        is_inside
    })
}

/// From a point to the nearest one of a stretch.
fn distance(point: Point, from: Point, to: Point) -> f32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = dx * dx + dy * dy;
    let along = if length > 0.0 {
        (((point.0 - from.0) * dx + (point.1 - from.1) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point.0 - from.0 - along * dx).hypot(point.1 - from.1 - along * dy)
}

/// The points of every polygon of an SVG of this simple form.
fn polygons(svg: &str) -> Vec<Vec<Point>> {
    svg.split("<polygon points=\"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"'))
        .map(|(points, _)| points.split_whitespace().filter_map(point).collect())
        .collect()
}

fn point(text: &str) -> Option<Point> {
    let (x, y) = text.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_master_has_four_hexagons_in_the_expected_frame() {
        let found = polygons(MASTER);
        assert_eq!(found.len(), 4);
        assert!(found.iter().all(|shape| shape.len() == 6));
        assert_eq!(found[0][0], (39.0, 1.3));
        assert!(MASTER.contains(&format!("viewBox=\"0 0 78 {HEIGHT}\"")));
        assert!(MASTER.contains(&format!("stroke-width=\"{LINE}\"")));
    }

    #[test]
    fn the_hexagons_are_covered_and_the_space_between_them_is_not() {
        for middle in [(39.0, 21.3), (18.7, 56.5), (59.3, 56.5), (39.0, 91.7)] {
            assert!(covers(middle), "{middle:?}");
        }
        for free in [(0.5, 0.5), (39.0, 56.5), (77.0, 112.0), (77.5, 10.0)] {
            assert!(!covers(free), "{free:?}");
        }
        // The line reaches one unit beyond the shape.
        assert!(covers((57.2, 21.3)));
        assert!(!covers((57.5, 21.3)));
    }
}
