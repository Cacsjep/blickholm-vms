//! The size of the picture, read from a sequence parameter set (H.264 7.3.2.1.1, H.265 7.3.2.2).
//! `None` when the set is cut or makes no sense.

use bh_media::PictureSize;

use crate::bits::{Bits, unescape};

/// The size stands far in front of this; what follows is not even copied.
const MAX_READ: usize = 2048;

fn plain(unit: &[u8], header: usize) -> Option<Vec<u8>> {
    let body = unit.get(header..)?;
    Some(unescape(body.get(..MAX_READ).unwrap_or(body)))
}

/// Pixels a unit of cropping stands for, across and down.
fn chroma_step(format: u32) -> Option<(u64, u64)> {
    match format {
        0 | 3 => Some((1, 1)),
        1 => Some((2, 2)),
        2 => Some((2, 1)),
        _ => None,
    }
}

/// Four numbers: what is cut off left and right together, and top and bottom.
fn cropping(bits: &mut Bits<'_>) -> Option<(u64, u64)> {
    let mut pair = || Some(u64::from(bits.unsigned()?) + u64::from(bits.unsigned()?));
    Some((pair()?, pair()?))
}

fn size(width: u64, height: u64) -> Option<PictureSize> {
    PictureSize::new(u32::try_from(width).ok()?, u32::try_from(height).ok()?).ok()
}

pub(crate) fn h264_size(unit: &[u8]) -> Option<PictureSize> {
    let plain = plain(unit, 1)?;
    let mut bits = Bits::new(&plain);
    let profile = bits.number(8)?;
    bits.skip(16)?;
    bits.unsigned()?;
    let mut chroma = 1;
    if matches!(
        profile,
        44 | 83 | 86 | 100 | 110 | 118 | 122 | 128 | 134 | 135 | 138 | 139 | 244
    ) {
        chroma = bits.unsigned()?;
        if chroma == 3 {
            bits.bit()?;
        }
        bits.unsigned()?;
        bits.unsigned()?;
        bits.bit()?;
        if bits.bit()? {
            for list in 0..if chroma == 3 { 12 } else { 8 } {
                if bits.bit()? {
                    scaling_list(&mut bits, if list < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    bits.unsigned()?;
    match bits.unsigned()? {
        0 => {
            bits.unsigned()?;
        }
        1 => {
            bits.bit()?;
            bits.signed()?;
            bits.signed()?;
            for _ in 0..bits.unsigned().filter(|count| *count < 256)? {
                bits.signed()?;
            }
        }
        _ => {}
    }
    bits.unsigned()?;
    bits.bit()?;
    let across = (u64::from(bits.unsigned()?) + 1) * 16;
    let down = (u64::from(bits.unsigned()?) + 1) * 16;
    let fields = if bits.bit()? {
        1
    } else {
        bits.bit()?;
        2
    };
    bits.bit()?;
    let (mut left_out, mut above) = (0, 0);
    if bits.bit()? {
        let (x, y) = chroma_step(chroma)?;
        let (cut_x, cut_y) = cropping(&mut bits)?;
        (left_out, above) = (cut_x * x, cut_y * y * fields);
    }
    size(
        across.checked_sub(left_out)?,
        (down * fields).checked_sub(above)?,
    )
}

fn scaling_list(bits: &mut Bits<'_>, entries: usize) -> Option<()> {
    let (mut last, mut next) = (8, 8);
    for _ in 0..entries {
        if next != 0 {
            next = (last + bits.signed()?).rem_euclid(256);
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

pub(crate) fn h265_size(unit: &[u8]) -> Option<PictureSize> {
    let plain = plain(unit, 2)?;
    let mut bits = Bits::new(&plain);
    bits.skip(4)?;
    let layers = bits.number(3)?;
    bits.skip(1)?;
    // Profile (88 bits) and level (8 bits), then the same for each further layer that has them.
    bits.skip(96)?;
    let mut further = 0;
    for _ in 0..layers {
        further += if bits.bit()? { 88 } else { 0 };
        further += if bits.bit()? { 8 } else { 0 };
    }
    if layers > 0 {
        for _ in layers..8 {
            bits.skip(2)?;
        }
    }
    bits.skip(further)?;
    bits.unsigned()?;
    let chroma = bits.unsigned()?;
    if chroma == 3 {
        bits.bit()?;
    }
    let (width, height) = (u64::from(bits.unsigned()?), u64::from(bits.unsigned()?));
    let (mut cut_x, mut cut_y) = (0, 0);
    if bits.bit()? {
        let (x, y) = chroma_step(chroma)?;
        (cut_x, cut_y) = cropping(&mut bits)?;
        (cut_x, cut_y) = (cut_x * x, cut_y * y);
    }
    size(width.checked_sub(cut_x)?, height.checked_sub(cut_y)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{H265_SPS, Writer, h264_sps};

    fn shown(size: Option<PictureSize>) -> String {
        size.unwrap().to_string()
    }

    #[test]
    fn h264_sizes() {
        // The parameter set in the example of RFC 6184, 8.2.1.
        let example = [0x67, 0x42, 0x00, 0x0a, 0x96, 0x53, 0x05, 0x89, 0x88];
        assert_eq!(shown(h264_size(&example)), "176 x 144");
        assert_eq!(shown(h264_size(&h264_sps(1920, 1080))), "1920 x 1080");
        assert_eq!(shown(h264_size(&h264_sps(640, 360))), "640 x 360");
    }

    #[test]
    fn h264_with_scaling_lists_and_fields() {
        let mut writer = Writer::new(&[0x67]);
        writer.bits(100, 8).bits(0, 16).ue(0).ue(1).ue(0).ue(0);
        // Scaling lists: the first goes on for 16 entries, the second ends at once.
        writer.bits(0, 1).bits(1, 1).bits(1, 1);
        for _ in 0..16 {
            writer.ue(1);
        }
        writer.bits(1, 1).ue(16).bits(0, 6);
        writer.ue(0).ue(2).ue(1).bits(0, 1);
        // 120 x 34 blocks, in fields: 1920 x 1088, 2 x 2 x 2 lines cut off.
        writer.ue(119).ue(33).bits(0, 1).bits(0, 1).bits(1, 1);
        writer.bits(1, 1).ue(0).ue(0).ue(0).ue(2);
        assert_eq!(shown(h264_size(&writer.unit())), "1920 x 1080");
    }

    #[test]
    fn h265_sizes() {
        assert_eq!(shown(h265_size(&H265_SPS)), "1280 x 720");
        let mut writer = Writer::new(&[0x42, 0x01]);
        // Two further layers, the first with profile and level, the second with its level.
        writer.bits(0, 4).bits(2, 3).bits(1, 1);
        writer.zeros(96).bits(0b1101, 4).zeros(12).zeros(104).ue(0);
        writer.ue(1).ue(1920).ue(1088).bits(1, 1);
        writer.ue(0).ue(0).ue(0).ue(4);
        assert_eq!(shown(h265_size(&writer.unit())), "1920 x 1080");
    }

    #[test]
    fn cut_and_senseless_sets_have_no_size() {
        type Read = fn(&[u8]) -> Option<PictureSize>;
        for (whole, read) in [
            (h264_sps(1920, 1080), h264_size as Read),
            (H265_SPS.to_vec(), h265_size as Read),
        ] {
            for end in 0..whole.len() / 2 {
                assert_eq!(read(&whole[..end]), None, "{end}");
            }
            for at in 0..whole.len() {
                for value in [0, 0xff, 0x55] {
                    let mut other = whole.clone();
                    other[at] = value;
                    let _ = read(&other);
                }
            }
            assert_eq!(read(&[0; 5000]), None);
            let _ = read(&[0xff; 5000]);
        }
    }
}
