//! What a browser's decoder is set up with.

use bh_media::{Codec, Format, PictureSize, StreamConfig};
use bh_model::error::ApiError;
use bh_mp4::decoder_config;
use bh_ws::base64;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Setup {
    /// As browsers name it, such as `avc1.640028` or `mp4a.40.2`; `jpeg` for single pictures.
    pub(super) codec: String,
    /// `avcC`, `hvcC` or the AudioSpecificConfig as base64.
    pub(super) description: Option<String>,
    #[serde(flatten)]
    pub(super) shape: Shape,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(super) enum Shape {
    Picture { width: u32, height: u32 },
    Sound { sample_rate: u32, channels: u8 },
    Data {},
}

pub(super) fn setup(config: &StreamConfig) -> Result<Setup, ApiError> {
    match config.format() {
        Format::Picture(size) => picture(config, size),
        Format::Sound { rate, channels } => sound(config, rate, channels),
        Format::Data => Ok(Setup {
            codec: config.codec().name().to_owned(),
            description: None,
            shape: Shape::Data {},
        }),
    }
}

fn sound(config: &StreamConfig, sample_rate: u32, channels: u8) -> Result<Setup, ApiError> {
    let (codec, description) = match config.codec() {
        Codec::Aac => {
            let given = config.parameter_sets().first();
            let named = given.and_then(|given| Some((aac_name(given)?, Some(base64(given)))));
            named.ok_or_else(no_sound)?
        }
        // The names of the codec registry of WebCodecs.
        Codec::G711A => ("alaw".to_owned(), None),
        Codec::G711U => ("ulaw".to_owned(), None),
        codec => (codec.name().to_owned(), None),
    };
    Ok(Setup {
        codec,
        description,
        shape: Shape::Sound {
            sample_rate,
            channels,
        },
    })
}

/// The object type is in the first 5 bits, or in the 6 behind them when those are full.
fn aac_name(given: &[u8]) -> Option<String> {
    let first = *given.first()?;
    let object = match first >> 3 {
        0 => return None,
        31 => 32 + (((first & 7) << 3) | (*given.get(1)? >> 5)),
        short => short,
    };
    Some(format!("mp4a.40.{object}"))
}

fn no_sound() -> ApiError {
    ApiError::new(
        "media.sound_codec",
        "The sound comes as AAC and cannot be played, because the camera does not say how it is \
         made: set G.711 or another form of AAC for the sound in the camera.",
    )
}

fn picture(config: &StreamConfig, size: PictureSize) -> Result<Setup, ApiError> {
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
        shape: Shape::Picture {
            width: size.width(),
            height: size.height(),
        },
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
    use serde_json::json;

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
        let (width, height) = (64, 48);
        assert_eq!(made.shape, Shape::Picture { width, height });
        assert_eq!(made.description.unwrap(), "AUIAHv/hAAVnQgAeAQEAAmgB");
        let made = setup(&config(Codec::Mjpeg, Vec::new())).unwrap();
        assert_eq!((made.codec.as_str(), made.description), ("jpeg", None));
        let why = setup(&config(Codec::Av1, Vec::new())).unwrap_err();
        assert_eq!(why.code, "media.codec");
    }

    #[test]
    fn sound_and_metadata_have_a_set_up_too() {
        let made = |codec, format, sets| {
            let config = StreamConfig::new(codec, format, sets).unwrap();
            setup(&config).map(|made| serde_json::to_value(made).unwrap())
        };
        let format = Format::Sound {
            rate: 16_000,
            channels: 1,
        };
        let aac = json!({
            "codec": "mp4a.40.2", "description": "FAg=", "sample_rate": 16_000, "channels": 1,
        });
        assert_eq!(made(Codec::Aac, format, vec![vec![0x14, 8]]), Ok(aac));
        let why = made(Codec::Aac, format, Vec::new()).unwrap_err();
        assert_eq!(why.code, "media.sound_codec");
        let ulaw = made(Codec::G711U, format, Vec::new()).unwrap();
        assert_eq!(
            (&ulaw["codec"], &ulaw["description"]),
            (&json!("ulaw"), &json!(null))
        );
        let data = json!({"codec": "onvif_metadata", "description": null});
        assert_eq!(
            made(Codec::OnvifMetadata, Format::Data, Vec::new()),
            Ok(data)
        );
        assert_eq!(aac_name(&[0xf9, 0x40]).unwrap(), "mp4a.40.42");
        assert_eq!(aac_name(&[]), None);
    }
}
