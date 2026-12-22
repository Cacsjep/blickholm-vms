//! The front of a segment: `ftyp` and `moov`, which describe one video stream without any frame,
//! and a box of ours with the start of the segment.

use bh_media::{Codec, Format, MAX_PARAMETER_SET_BYTES, PictureSize, StreamConfig, UtcMicros};

use crate::bytes::{Cursor, find, put_box, put_full, put_own, put_u16, put_u32, put_u64};
use crate::decoder::{decoder_config, parameter_sets};
use crate::error::Mp4Error;

/// More than any header has: the parameter sets and room for the rest.
pub const MAX_HEADER_BYTES: usize = MAX_PARAMETER_SET_BYTES + 4096;

const NAME: &[u8; 16] = b"BlickholmSegHead";
const FORM: u8 = 1;
const CONTINUES: u8 = 1;
const CLOCK_SET: u8 = 1 << 1;

/// Units a second of all times in the file.
const TIMESCALE: u32 = 1_000_000;
/// Seconds from 1904, where MP4 begins to count, to 1970.
const SINCE_1904: u64 = 2_082_844_800;
/// Bytes of the picture's description before its boxes.
const PICTURE_BYTES: usize = 78;

const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

/// What a segment says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentHead {
    /// Time 0 in the file.
    pub start: UtcMicros,
    /// It begins without a start point: its first pictures need the segment before.
    pub continues: bool,
    /// The clock of the server was set just before it.
    pub clock_set: bool,
}

pub fn write_header(config: &StreamConfig, head: &SegmentHead) -> Result<Vec<u8>, Mp4Error> {
    let (entry, description): (&[u8; 4], &[u8; 4]) = match config.codec() {
        Codec::H264 => (b"avc1", b"avcC"),
        Codec::H265 => (b"hvc1", b"hvcC"),
        codec => return Err(Mp4Error::UnsupportedCodec(codec)),
    };
    let decoder = decoder_config(config)?;
    let Format::Picture(size) = config.format() else {
        return Err(Mp4Error::UnsupportedCodec(config.codec()));
    };
    // A size has at most 16384 a side, so nothing is cut.
    let [width, height] =
        [size.width(), size.height()].map(|side| u16::try_from(side).unwrap_or(u16::MAX));
    let seconds = u64::try_from(head.start.get() / 1_000_000).unwrap_or_default() + SINCE_1904;

    let mut out = Vec::with_capacity(1024 + decoder.len());
    put_box(&mut out, b"ftyp", |out| {
        out.extend(b"iso6");
        put_u32(out, 1);
        out.extend(b"iso6iso5mp41");
    });
    put_box(&mut out, b"moov", |out| {
        put_full(out, b"mvhd", 0x0100_0000, |out| {
            put_u64(out, seconds);
            put_u64(out, seconds);
            put_u32(out, TIMESCALE);
            put_u64(out, 0);
            put_u32(out, 0x1_0000);
            put_u16(out, 0x0100);
            out.extend([0; 10]);
            put_matrix(out);
            out.extend([0; 24]);
            put_u32(out, 2);
        });
        put_box(out, b"trak", |out| {
            // Enabled and part of the film.
            put_full(out, b"tkhd", 3, |out| {
                out.extend([0; 8]);
                put_u32(out, 1);
                out.extend([0; 24]);
                put_matrix(out);
                put_u32(out, u32::from(width) << 16);
                put_u32(out, u32::from(height) << 16);
            });
            put_box(out, b"mdia", |out| {
                put_full(out, b"mdhd", 0, |out| {
                    out.extend([0; 8]);
                    put_u32(out, TIMESCALE);
                    put_u32(out, 0);
                    // No language.
                    put_u32(out, 0x55c4_0000);
                });
                put_full(out, b"hdlr", 0, |out| {
                    out.extend([0; 4]);
                    out.extend(b"vide");
                    out.extend([0; 12]);
                    out.extend(b"Blickholm VMS\0");
                });
                put_box(out, b"minf", |out| {
                    put_full(out, b"vmhd", 1, |out| out.extend([0; 8]));
                    put_box(out, b"dinf", |out| {
                        put_full(out, b"dref", 0, |out| {
                            put_u32(out, 1);
                            // The frames are in this file.
                            put_full(out, b"url ", 1, |_| {});
                        });
                    });
                    put_box(out, b"stbl", |out| {
                        put_full(out, b"stsd", 0, |out| {
                            put_u32(out, 1);
                            put_box(out, entry, |out| {
                                put_picture(out, width, height);
                                put_box(out, description, |out| out.extend(&decoder));
                            });
                        });
                        // No frames here: they are in the fragments.
                        put_full(out, b"stts", 0, |out| put_u32(out, 0));
                        put_full(out, b"stsc", 0, |out| put_u32(out, 0));
                        put_full(out, b"stsz", 0, |out| put_u64(out, 0));
                        put_full(out, b"stco", 0, |out| put_u32(out, 0));
                    });
                });
            });
        });
        put_box(out, b"mvex", |out| {
            put_full(out, b"trex", 0, |out| {
                put_u32(out, 1);
                put_u32(out, 1);
                out.extend([0; 12]);
            });
        });
    });
    put_own(&mut out, NAME, |out| {
        out.push(FORM);
        out.push(
            if head.continues { CONTINUES } else { 0 } | if head.clock_set { CLOCK_SET } else { 0 },
        );
        out.extend(head.start.get().to_be_bytes());
    });
    Ok(out)
}

fn put_matrix(out: &mut Vec<u8>) {
    for number in MATRIX {
        put_u32(out, number);
    }
}

fn put_picture(out: &mut Vec<u8>, width: u16, height: u16) {
    out.extend([0; 6]);
    put_u16(out, 1);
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

/// Reads the front of a file; `bytes` may go on behind it. The last number is its length: where
/// the first entry begins.
pub fn read_header(bytes: &[u8]) -> Result<(StreamConfig, SegmentHead, usize), Mp4Error> {
    let mut cursor = Cursor::new(bytes);
    cursor.expect_box(b"ftyp")?;
    let moov = cursor.expect_box(b"moov")?;
    let mut own = Cursor::new(cursor.expect_own(NAME)?);
    if own.u8()? != FORM {
        return Err(Mp4Error::NotOurs);
    }
    let marks = own.u8()?;
    let head = SegmentHead {
        start: UtcMicros::new(own.i64()?)?,
        continues: marks & CONTINUES != 0,
        clock_set: marks & CLOCK_SET != 0,
    };
    let length = bytes.len().saturating_sub(cursor.left());

    let mut inner = moov;
    for kind in [b"trak", b"mdia", b"minf", b"stbl", b"stsd"] {
        inner = find(inner, kind)?;
    }
    let mut stsd = Cursor::new(inner);
    stsd.slice(8)?;
    let (kind, picture) = stsd.next_box()?;
    let (codec, description) = match &kind {
        b"avc1" => (Codec::H264, b"avcC"),
        b"hvc1" => (Codec::H265, b"hvcC"),
        _ => return Err(Mp4Error::NotOurs),
    };
    let (picture, boxes) = picture
        .split_at_checked(PICTURE_BYTES)
        .ok_or(Mp4Error::Cut)?;
    let mut picture = Cursor::new(picture);
    picture.slice(24)?;
    let size = PictureSize::new(u32::from(picture.u16()?), u32::from(picture.u16()?))?;
    let sets = parameter_sets(codec, find(boxes, description)?)?;
    let config = StreamConfig::new(codec, Format::Picture(size), sets)?;
    Ok((config, head, length))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{config, h264, h265, utc};

    fn head(continues: bool, clock_set: bool) -> SegmentHead {
        SegmentHead {
            start: utc(1_900_000_000_123_456),
            continues,
            clock_set,
        }
    }

    #[test]
    fn a_header_comes_back_as_it_was() {
        for config in [h264(), h265()] {
            for (continues, clock_set) in [(false, false), (true, false), (false, true)] {
                let head = head(continues, clock_set);
                let mut written = write_header(&config, &head).unwrap();
                let length = written.len();
                assert!(length <= MAX_HEADER_BYTES);
                written.extend([1, 2, 3]);
                let read = read_header(&written).unwrap();
                assert_eq!(read, ((*config).clone(), head, length));
            }
        }
    }

    #[test]
    fn other_codecs_are_refused() {
        assert_eq!(
            write_header(&config(Codec::Mjpeg, &[]), &head(false, false)),
            Err(Mp4Error::UnsupportedCodec(Codec::Mjpeg))
        );
    }

    #[test]
    fn hostile_headers_are_refused_without_a_panic() {
        for config in [h264(), h265()] {
            let good = write_header(&config, &head(false, false)).unwrap();
            for end in 0..good.len() {
                assert!(read_header(&good[..end]).is_err(), "{end}");
            }
            for at in 0..good.len() {
                for value in [0, 1, 0x7f, 0xff] {
                    let mut bytes = good.clone();
                    bytes[at] = value;
                    let _ = read_header(&bytes);
                }
            }
        }
        assert!(read_header(&[0; 4096]).is_err());
    }
}
