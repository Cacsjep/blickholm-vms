//! What a file says of its one track: the box that describes the coding (the "sample entry") and
//! what depends on the kind of the track.

use bh_media::{Codec, Format, PictureSize, StreamConfig};

use crate::bytes::{Cursor, find, put_box, put_full, put_u16, put_u32};
use crate::decoder::{MAX_AAC_CONFIG, decoder_config, parameter_sets};
use crate::error::Mp4Error;

/// Bytes of the description before its boxes.
const PICTURE_BYTES: usize = 78;
const SOUND_BYTES: usize = 28;
const DATA_BYTES: usize = 8;

/// The rate of an `Opus` entry, whatever the microphone has.
const OPUS_RATE: u32 = 48_000;
/// The content of `metx`: plain XML, the name space, no place of a schema. The ONVIF Export File
/// Format Specification, 5.5, wants it so.
const ONVIF_XML: &[u8] = b"\0http://www.onvif.org/ver10/schema\0\0";

pub(crate) struct Track {
    /// The kind for players.
    pub handler: &'static [u8; 4],
    /// The box.
    pub entry: Vec<u8>,
    /// Of a picture, else 0.
    pub width: u16,
    pub height: u16,
    /// 1 for sound, with 8 bits behind the point.
    pub volume: u16,
}

impl Track {
    pub fn of(config: &StreamConfig) -> Result<Self, Mp4Error> {
        let mut entry = Vec::new();
        match (config.codec(), config.format()) {
            (codec @ (Codec::H264 | Codec::H265), Format::Picture(size)) => {
                let (kind, description) = if codec == Codec::H264 {
                    (b"avc1", b"avcC")
                } else {
                    (b"hvc1", b"hvcC")
                };
                let decoder = decoder_config(config)?;
                // A size has at most 16384 a side, so nothing is cut.
                let [width, height] = [size.width(), size.height()]
                    .map(|side| u16::try_from(side).unwrap_or(u16::MAX));
                put_box(&mut entry, kind, |out| {
                    put_picture(out, width, height);
                    put_box(out, description, |out| out.extend(&decoder));
                });
                Ok(Self {
                    handler: b"vide",
                    entry,
                    width,
                    height,
                    volume: 0,
                })
            }
            (codec, Format::Sound { rate, channels }) => {
                put_sound_entry(&mut entry, codec, config, rate, channels)?;
                Ok(Self {
                    handler: b"soun",
                    entry,
                    width: 0,
                    height: 0,
                    volume: 0x0100,
                })
            }
            (Codec::OnvifMetadata, Format::Data) => {
                put_box(&mut entry, b"metx", |out| {
                    put_front(out);
                    out.extend(ONVIF_XML);
                });
                Ok(Self {
                    handler: b"meta",
                    entry,
                    width: 0,
                    height: 0,
                    volume: 0,
                })
            }
            (codec, _) => Err(Mp4Error::UnsupportedCodec(codec)),
        }
    }

    /// The box that each kind of track has in `minf`.
    pub fn put_media_header(&self, out: &mut Vec<u8>) {
        match self.handler {
            b"vide" => put_full(out, b"vmhd", 1, |out| out.extend([0; 8])),
            b"soun" => put_full(out, b"smhd", 0, |out| out.extend([0; 4])),
            _ => put_full(out, b"nmhd", 0, |_| {}),
        }
    }
}

/// Every description begins so: the frames are in the first source, this file.
fn put_front(out: &mut Vec<u8>) {
    out.extend([0; 6]);
    put_u16(out, 1);
}

fn put_picture(out: &mut Vec<u8>, width: u16, height: u16) {
    put_front(out);
    out.extend([0; 16]);
    put_u16(out, width);
    put_u16(out, height);
    // 72 dots an inch, both ways.
    put_u32(out, 0x0048_0000);
    put_u32(out, 0x0048_0000);
    put_u32(out, 0);
    put_u16(out, 1);
    out.extend([0; 32]);
    put_u16(out, 24);
    put_u16(out, u16::MAX);
}

fn put_sound(out: &mut Vec<u8>, channels: u8, rate: u16) {
    put_front(out);
    out.extend([0; 8]);
    put_u16(out, u16::from(channels));
    // Bits of a sample once it is decoded.
    put_u16(out, 16);
    out.extend([0; 4]);
    put_u32(out, u32::from(rate) << 16);
}

fn put_sound_entry(
    entry: &mut Vec<u8>,
    codec: Codec,
    config: &StreamConfig,
    rate: u32,
    channels: u8,
) -> Result<(), Mp4Error> {
    let bad = Mp4Error::BadSound { rate, channels };
    // The field has 16 bits before the point.
    let shown = if codec == Codec::Opus {
        OPUS_RATE
    } else {
        rate
    };
    let shown = u16::try_from(shown).map_err(|_| bad.clone())?;
    match codec {
        Codec::G711A => put_box(entry, b"alaw", |out| put_sound(out, channels, shown)),
        Codec::G711U => put_box(entry, b"ulaw", |out| put_sound(out, channels, shown)),
        Codec::Aac => {
            let decoder = decoder_config(config)?;
            let length = u8::try_from(decoder.len()).map_err(|_| bad)?;
            put_box(entry, b"mp4a", |out| {
                put_sound(out, channels, shown);
                put_full(out, b"esds", 0, |out| {
                    // ISO/IEC 14496-1: the stream, its decoder (AAC, sound), the set-up of it,
                    // and that MP4 has the times. Each has a kind and the length of the rest.
                    out.extend([3, 23 + length, 0, 0, 0, 4, 15 + length, 0x40, 0x15]);
                    out.extend([0; 11]);
                    out.extend([5, length]);
                    out.extend(&decoder);
                    out.extend([6, 1, 2]);
                });
            });
        }
        Codec::Opus => {
            // More channels need a map of them, which a camera does not send.
            if channels > 2 {
                return Err(bad);
            }
            put_box(entry, b"Opus", |out| {
                put_sound(out, channels, shown);
                put_box(out, b"dOps", |out| {
                    out.extend([0, channels]);
                    // How much a decoder leaves out at the start is not known in the middle of a
                    // stream.
                    put_u16(out, 0);
                    put_u32(out, rate);
                    out.extend([0; 3]);
                });
            });
        }
        codec => return Err(Mp4Error::UnsupportedCodec(codec)),
    }
    Ok(())
}

/// Reads the description back into what it was made of.
pub(crate) fn read_entry(kind: [u8; 4], content: &[u8]) -> Result<StreamConfig, Mp4Error> {
    let codec = match &kind {
        b"avc1" => Codec::H264,
        b"hvc1" => Codec::H265,
        b"alaw" => Codec::G711A,
        b"ulaw" => Codec::G711U,
        b"mp4a" => Codec::Aac,
        b"Opus" => Codec::Opus,
        b"metx" => Codec::OnvifMetadata,
        _ => return Err(Mp4Error::NotOurs),
    };
    let front = match codec {
        Codec::H264 | Codec::H265 => PICTURE_BYTES,
        Codec::OnvifMetadata => DATA_BYTES,
        _ => SOUND_BYTES,
    };
    let (front, rest) = content.split_at_checked(front).ok_or(Mp4Error::Cut)?;
    let mut front = Cursor::new(front);
    let (format, sets) = match codec {
        Codec::H264 | Codec::H265 => {
            front.slice(24)?;
            let size = PictureSize::new(u32::from(front.u16()?), u32::from(front.u16()?))?;
            let description = if codec == Codec::H264 {
                b"avcC"
            } else {
                b"hvcC"
            };
            let sets = parameter_sets(codec, find(rest, description)?)?;
            (Format::Picture(size), sets)
        }
        Codec::OnvifMetadata if rest == ONVIF_XML => (Format::Data, Vec::new()),
        Codec::OnvifMetadata => return Err(Mp4Error::NotOurs),
        _ => {
            front.slice(16)?;
            let channels = u8::try_from(front.u16()?).map_err(|_| Mp4Error::Broken("sound"))?;
            front.slice(6)?;
            let mut rate = front.u32()? >> 16;
            let mut sets = Vec::new();
            if codec == Codec::Aac {
                sets.push(aac_config(find(rest, b"esds")?)?);
            } else if codec == Codec::Opus {
                let mut about = Cursor::new(find(rest, b"dOps")?);
                about.slice(4)?;
                rate = about.u32()?;
            }
            (Format::Sound { rate, channels }, sets)
        }
    };
    Ok(StreamConfig::new(codec, format, sets)?)
}

/// The AudioSpecificConfig in an `esds` of ours.
fn aac_config(content: &[u8]) -> Result<Vec<u8>, Mp4Error> {
    let broken = Mp4Error::Broken("esds");
    let mut cursor = Cursor::new(content);
    cursor.slice(4)?;
    let [3, whole, 0, 0, 0, 4, decoder, 0x40, 0x15] = cursor.array()? else {
        return Err(broken);
    };
    cursor.slice(11)?;
    let [5, length] = cursor.array()? else {
        return Err(broken);
    };
    let config = cursor.slice(usize::from(length))?.to_vec();
    let fits = usize::from(length) <= MAX_AAC_CONFIG
        && [whole.checked_sub(23), decoder.checked_sub(15)] == [Some(length); 2]
        && cursor.array::<3>()? == [6, 1, 2]
        && cursor.is_empty();
    if fits { Ok(config) } else { Err(broken) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{metadata, sound};

    #[test]
    fn each_description_is_as_its_standard_says() {
        let entry = |config: &StreamConfig| Track::of(config).unwrap().entry;
        // G.711, mono, 8000 a second.
        let mut expected = vec![0, 0, 0, 36];
        expected.extend(b"ulaw");
        expected.extend([0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
        expected.extend([0, 1, 0, 16, 0, 0, 0, 0, 0x1f, 0x40, 0, 0]);
        assert_eq!(entry(&sound(Codec::G711U, 8_000, 1, &[])), expected);

        // AAC-LC, mono, 16000 a second: 0x1408.
        let aac = entry(&sound(Codec::Aac, 16_000, 1, &[&[0x14, 0x08]]));
        let mut expected = vec![0, 0, 0, 39];
        expected.extend(b"esds");
        expected.extend([0, 0, 0, 0, 3, 25, 0, 0, 0, 4, 17, 0x40, 0x15]);
        expected.extend([0; 11]);
        expected.extend([5, 2, 0x14, 0x08, 6, 1, 2]);
        assert_eq!(aac[36..], expected);

        let opus = entry(&sound(Codec::Opus, 48_000, 2, &[]));
        let mut expected = vec![0, 0, 0, 19];
        expected.extend(b"dOps");
        expected.extend([0, 2, 0, 0, 0, 0, 0xbb, 0x80, 0, 0, 0]);
        assert_eq!(opus[36..], expected);

        let xml = entry(&metadata());
        assert_eq!(&xml[4..8], b"metx");
        assert_eq!(
            &xml[8..],
            [&[0_u8, 0, 0, 0, 0, 0, 0, 1][..], ONVIF_XML].concat()
        );
    }

    #[test]
    fn what_has_no_place_in_the_file_is_refused() {
        let long = [0x14; MAX_AAC_CONFIG + 1];
        for config in [
            sound(Codec::G711A, 96_000, 1, &[]),
            sound(Codec::Opus, 48_000, 3, &[]),
            sound(Codec::Aac, 16_000, 1, &[]),
            sound(Codec::Aac, 16_000, 1, &[&long]),
        ] {
            assert!(Track::of(&config).is_err(), "{config:?}");
        }
    }
}
