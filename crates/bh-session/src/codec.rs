//! What a browser's decoder is set up with.

use bh_media::{Codec, Format, StreamConfig};
use bh_model::error::ApiError;
use bh_mp4::decoder_config;
use bh_ws::base64;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Setup {
    pub(super) codec: String,
    pub(super) description: Option<String>,
    pub(super) width: u32,
    pub(super) height: u32,
}

pub(super) fn setup(config: &StreamConfig) -> Result<Setup, ApiError> {
    let Format::Picture(size) = config.format() else {
        return Err(unsupported(config.codec(), "it is no video"));
    };
    let (codec, description) = match config.codec() {
        Codec::Mjpeg => ("jpeg".to_owned(), None),
        codec => {
            let record =
                decoder_config(config).map_err(|why| unsupported(codec, &why.to_string()))?;
            let name = match codec {
                Codec::H264 => avc_name(&record),
                Codec::H265 => hevc_name(&record),
                _ => None,
            };
            let name = name.ok_or_else(|| unsupported(codec, "its set-up makes no sense"))?;
            (name, Some(base64(&record)))
        }
    };
    Ok(Setup {
        codec,
        description,
        width: size.width(),
        height: size.height(),
    })
}

/// `avc1.` with profile, constraints and level, the bytes 1 to 3 of `avcC`.
fn avc_name(record: &[u8]) -> Option<String> {
    let [_, profile, constraints, level] = record.first_chunk::<4>()?;
    Some(format!("avc1.{profile:02x}{constraints:02x}{level:02x}"))
}

/// As ISO/IEC 14496-15 annex E writes it, such as `hvc1.1.6.L93.90`.
fn hevc_name(record: &[u8]) -> Option<String> {
    let [_, profile, a, b, c, d, constraints @ .., level] = record.first_chunk::<13>()?;
    let space = ["", "A", "B", "C"].get(usize::from(profile >> 6))?;
    let tier = if profile & 0x20 == 0 { 'L' } else { 'H' };
    // The flags are read from the other end.
    let compatible = u32::from_be_bytes([*a, *b, *c, *d]).reverse_bits();
    let mut name = format!(
        "hvc1.{space}{}.{compatible:X}.{tier}{level}",
        profile & 0x1f
    );
    let used = constraints.iter().rposition(|byte| *byte != 0);
    for byte in constraints.iter().take(used.map_or(0, |last| last + 1)) {
        name.push_str(&format!(".{byte:X}"));
    }
    Some(name)
}

fn unsupported(codec: Codec, reason: &str) -> ApiError {
    let sentence = format!(
        "The video comes as {codec} and cannot be shown ({reason}): set H.264 or H.265 for this \
         stream in the camera."
    );
    ApiError::new("media.codec", sentence)
        .with("codec", codec.to_string())
        .with("reason", reason)
}

#[cfg(test)]
mod tests {
    use bh_media::PictureSize;

    use super::*;

    fn config(codec: Codec, sets: Vec<Vec<u8>>) -> StreamConfig {
        let size = PictureSize::new(64, 48).unwrap();
        StreamConfig::new(codec, Format::Picture(size), sets).unwrap()
    }

    #[test]
    fn a_codec_has_the_name_browsers_know() {
        assert_eq!(avc_name(&[1, 0x64, 0, 0x28, 0xff]).unwrap(), "avc1.640028");
        let main = [1, 1, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 93, 0xf0];
        assert_eq!(hevc_name(&main).unwrap(), "hvc1.1.6.L93.90");
        let high = [1, 0x22, 0x20, 0, 0, 0, 0xb0, 0, 1, 0, 0, 0, 153];
        assert_eq!(hevc_name(&high).unwrap(), "hvc1.2.4.H153.B0.0.1");
        assert_eq!(hevc_name(&main[..12]), None);
    }

    #[test]
    fn a_stream_becomes_a_set_up() {
        let sets = vec![vec![0x67, 66, 0, 30, 1], vec![0x68, 1]];
        let made = setup(&config(Codec::H264, sets)).unwrap();
        assert_eq!(made.codec, "avc1.42001e");
        assert_eq!((made.width, made.height), (64, 48));
        assert_eq!(made.description.unwrap(), "AUIAHv/hAAVnQgAeAQEAAmgB");
        let made = setup(&config(Codec::Mjpeg, Vec::new())).unwrap();
        assert_eq!((made.codec.as_str(), made.description), ("jpeg", None));
        let why = setup(&config(Codec::Av1, Vec::new())).unwrap_err();
        assert_eq!(why.code, "media.codec");
    }
}
