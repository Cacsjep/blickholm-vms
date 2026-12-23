//! What the numbers of a decoded picture allow: plain checks, before a byte of it is touched.

use std::ffi::CStr;

use crate::error::DecodeError;

/// The most pixels a picture may have on a side; what says more is broken or hostile.
pub const MAX_SIDE: u32 = 8192;

/// How the brightness of a pixel is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Depth {
    Eight,
    Ten,
    Twelve,
}

impl Depth {
    /// From FFmpeg's name of a pixel format. In each of these the first plane holds the
    /// brightness alone. The decoders give the byte order of the processor, and all we build for
    /// have the low byte first.
    pub(crate) fn of(format: &str) -> Option<Self> {
        match format {
            "gray" | "yuv420p" | "yuvj420p" | "yuv422p" | "yuvj422p" | "yuv444p" | "yuvj444p" => {
                Some(Self::Eight)
            }
            "gray10le" | "yuv420p10le" | "yuv422p10le" | "yuv444p10le" => Some(Self::Ten),
            "gray12le" | "yuv420p12le" | "yuv422p12le" | "yuv444p12le" => Some(Self::Twelve),
            _ => None,
        }
    }

    /// The pixel format of the brightness plane taken alone. So the colours cost nothing when the
    /// picture is made smaller, and the values keep their range.
    pub(crate) fn grey_format(self) -> &'static CStr {
        match self {
            Self::Eight => c"gray",
            Self::Ten => c"gray10le",
            Self::Twelve => c"gray12le",
        }
    }

    fn bytes(self) -> usize {
        match self {
            Self::Eight => 1,
            Self::Ten | Self::Twelve => 2,
        }
    }
}

/// A plane whose numbers fit together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Plane {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    /// Up to the last pixel; behind the last line there may be nothing.
    pub bytes: usize,
}

impl Plane {
    pub(crate) fn new(
        width: i32,
        height: i32,
        stride: i32,
        depth: Depth,
    ) -> Result<Self, DecodeError> {
        let side = |given: i32| {
            u32::try_from(given)
                .ok()
                .filter(|side| (1..=MAX_SIDE).contains(side))
                .ok_or(DecodeError::PictureSize { width, height })
        };
        let (width, height) = (side(width)?, side(height)?);
        let layout = |_| DecodeError::Layout;
        let stride = usize::try_from(stride).map_err(layout)?;
        let line = usize::try_from(width).map_err(layout)? * depth.bytes();
        let lines = usize::try_from(height).map_err(layout)?;
        if stride < line {
            return Err(DecodeError::Layout);
        }
        let bytes = stride
            .checked_mul(lines - 1)
            .and_then(|before| before.checked_add(line))
            .ok_or(DecodeError::Layout)?;
        Ok(Self {
            width,
            height,
            stride,
            bytes,
        })
    }
}

/// The size of the picture made of one with these sides: at most `widest` wide, never larger than
/// it was, in the same shape.
pub(crate) fn smaller(width: u32, height: u32, widest: u32) -> (u32, u32) {
    if width <= widest || width == 0 {
        return (width, height);
    }
    let exact = u64::from(height) * u64::from(widest);
    let rounded = (exact + u64::from(width) / 2) / u64::from(width);
    // Smaller than `height`, so it always fits.
    (widest, u32::try_from(rounded).unwrap_or(height).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plane_ends_with_its_last_pixel() {
        let plane = Plane::new(640, 360, 704, Depth::Eight).unwrap();
        assert_eq!(plane.bytes, 704 * 359 + 640);
        let plane = Plane::new(640, 360, 1280, Depth::Ten).unwrap();
        assert_eq!(plane.bytes, 1280 * 360);
        assert!(Plane::new(8192, 8192, 8192, Depth::Eight).is_ok());
    }

    #[test]
    fn numbers_that_cannot_be_are_refused() {
        for (width, height) in [
            (0, 1),
            (1, 0),
            (-1, 1),
            (1, i32::MIN),
            (8193, 1),
            (1, i32::MAX),
        ] {
            assert_eq!(
                Plane::new(width, height, i32::MAX, Depth::Eight),
                Err(DecodeError::PictureSize { width, height })
            );
        }
        for (stride, depth) in [
            (639, Depth::Eight),
            (0, Depth::Eight),
            (-640, Depth::Eight),
            (1279, Depth::Twelve),
        ] {
            assert_eq!(
                Plane::new(640, 360, stride, depth),
                Err(DecodeError::Layout)
            );
        }
    }

    #[test]
    fn a_picture_is_made_smaller_in_its_shape() {
        assert_eq!(smaller(1920, 1080, 320), (320, 180));
        assert_eq!(smaller(1280, 960, 320), (320, 240));
        assert_eq!(smaller(320, 240, 320), (320, 240));
        assert_eq!(smaller(160, 120, 320), (160, 120));
        assert_eq!(smaller(8192, 1, 1), (1, 1));
        assert_eq!(smaller(2, 8192, 1), (1, 4096));
    }

    #[test]
    fn only_formats_with_a_plane_of_brightness_are_known() {
        assert_eq!(Depth::of("yuvj420p"), Some(Depth::Eight));
        assert_eq!(Depth::of("yuv420p10le"), Some(Depth::Ten));
        for other in ["", "gbrp", "nv12", "yuv420p10be", "d3d11"] {
            assert_eq!(Depth::of(other), None, "{other}");
        }
    }
}
