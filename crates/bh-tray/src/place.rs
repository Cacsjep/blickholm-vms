//! Where the window opens: beside the tray icon, whole on its screen.

/// A rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

/// Between the window and the icon or the edge of the screen.
const GAP: f64 = 8.0;

/// The upper left corner of a window of this size, centred on the icon: above it when the icon is
/// in the lower half of the screen, otherwise below it.
pub(crate) fn beside(icon: Area, width: f64, height: f64, screen: Area) -> (f64, f64) {
    let x = icon.x + (icon.width - width) / 2.0;
    let is_low = icon.y + icon.height / 2.0 > screen.y + screen.height / 2.0;
    let y = if is_low {
        icon.y - height - GAP
    } else {
        icon.y + icon.height + GAP
    };
    (
        inside(x, width, screen.x, screen.width),
        inside(y, height, screen.y, screen.height),
    )
}

/// Moves a stretch onto the screen. One that is longer than the screen begins at its beginning, so
/// that the title bar can be reached.
fn inside(start: f64, length: f64, screen: f64, screen_length: f64) -> f64 {
    start
        .min(screen + screen_length - length - GAP)
        .max(screen + GAP)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn above_a_taskbar_at_the_bottom_and_below_one_at_the_top() {
        let screen = area(0.0, 0.0, 1920.0, 1080.0);
        let low = area(1700.0, 1040.0, 24.0, 40.0);
        assert_eq!(beside(low, 420.0, 640.0, screen), (1492.0, 392.0));
        let high = area(1000.0, 0.0, 24.0, 40.0);
        assert_eq!(beside(high, 420.0, 640.0, screen), (802.0, 48.0));
    }

    #[test]
    fn it_stays_on_its_screen() {
        // A second screen left of the first one.
        let screen = area(-1280.0, 0.0, 1280.0, 600.0);
        let icon = area(-20.0, 560.0, 20.0, 40.0);
        assert_eq!(beside(icon, 420.0, 640.0, screen), (-428.0, 8.0));
    }
}
