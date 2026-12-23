//! The set-up of a decoder in the form MP4 and browsers take: `avcC` for H.264 and `hvcC` for
//! H.265 (ISO/IEC 14496-15), made from the parameter sets and turned back into them; for AAC its
//! AudioSpecificConfig.

use bh_media::{Codec, MAX_PARAMETER_SETS, StreamConfig};

use crate::bits::{Depth, h264_depth, h265_depth, unescape};
use crate::bytes::{Cursor, put_u16};
use crate::error::Mp4Error;

const AVC_SPS: u8 = 7;
const AVC_PPS: u8 = 8;
/// An AudioSpecificConfig has 2 to 20 bytes. Up to here every length in `esds` is one byte.
pub(crate) const MAX_AAC_CONFIG: usize = 100;
const HEVC_KINDS: [u8; 3] = [32, 33, 34];

/// What a browser's decoder is set up with: the content of `avcC` or `hvcC`, or the
/// AudioSpecificConfig. Empty for G.711, Opus and metadata, which need nothing.
pub fn decoder_config(config: &StreamConfig) -> Result<Vec<u8>, Mp4Error> {
    match config.codec() {
        Codec::H264 => avc(config.parameter_sets()),
        Codec::H265 => hevc(config.parameter_sets()),
        Codec::Aac => match config.parameter_sets() {
            [set] if set.len() <= MAX_AAC_CONFIG => Ok(set.clone()),
            _ => Err(Mp4Error::BadParameterSets(
                "the AudioSpecificConfig is missing or too long",
            )),
        },
        Codec::G711A | Codec::G711U | Codec::Opus | Codec::OnvifMetadata => Ok(Vec::new()),
        codec => Err(Mp4Error::UnsupportedCodec(codec)),
    }
}

/// The parameter sets in it, sorted by kind.
pub(crate) fn parameter_sets(codec: Codec, content: &[u8]) -> Result<Vec<Vec<u8>>, Mp4Error> {
    let sets = match codec {
        Codec::H264 => avc_sets(content),
        Codec::H265 => hevc_sets(content),
        codec => Err(Mp4Error::UnsupportedCodec(codec)),
    }?;
    if sets.len() > MAX_PARAMETER_SETS {
        return Err(Mp4Error::Broken("parameter sets"));
    }
    Ok(sets)
}

fn of_kind(sets: &[Vec<u8>], is: impl Fn(u8) -> bool) -> Vec<&[u8]> {
    sets.iter()
        .filter(|set| set.first().is_some_and(|header| is(*header)))
        .map(Vec::as_slice)
        .collect()
}

fn put_set(out: &mut Vec<u8>, set: &[u8]) -> Result<(), Mp4Error> {
    let length = u16::try_from(set.len())
        .map_err(|_| Mp4Error::BadParameterSets("a parameter set is over 64 KB"))?;
    put_u16(out, length);
    out.extend(set);
    Ok(())
}

fn count(sets: &[&[u8]], most: u8) -> Result<u8, Mp4Error> {
    u8::try_from(sets.len())
        .ok()
        .filter(|count| *count <= most)
        .ok_or(Mp4Error::BadParameterSets("there are too many of a kind"))
}

fn avc(sets: &[Vec<u8>]) -> Result<Vec<u8>, Mp4Error> {
    let sps = of_kind(sets, |header| header & 0x1f == AVC_SPS);
    let pps = of_kind(sets, |header| header & 0x1f == AVC_PPS);
    let Some([_, profile, compatible, level]) = sps.first().and_then(|set| set.first_chunk::<4>())
    else {
        return Err(Mp4Error::BadParameterSets(
            "the SPS is missing or too short",
        ));
    };
    if pps.is_empty() {
        return Err(Mp4Error::BadParameterSets("the PPS is missing"));
    }
    // Lengths of 4 bytes; the upper bits are reserved and set.
    let mut out = vec![1, *profile, *compatible, *level, 0xfc | 3];
    out.push(0xe0 | count(&sps, 31)?);
    for set in &sps {
        put_set(&mut out, set)?;
    }
    out.push(count(&pps, u8::MAX)?);
    for set in &pps {
        put_set(&mut out, set)?;
    }
    if !matches!(*profile, 66 | 77 | 88) {
        let depth = sps
            .first()
            .and_then(|set| h264_depth(&unescape(set)))
            .ok_or(Mp4Error::BadParameterSets("the SPS makes no sense"))?;
        out.extend(depths(depth));
        out.push(0);
    }
    Ok(out)
}

fn depths(depth: Depth) -> [u8; 3] {
    [0xfc | depth.chroma, 0xf8 | depth.luma, 0xf8 | depth.colour]
}

fn avc_sets(content: &[u8]) -> Result<Vec<Vec<u8>>, Mp4Error> {
    let mut cursor = Cursor::new(content);
    let [version, _, _, _, lengths] = cursor.array()?;
    if version != 1 || lengths & 3 != 3 {
        return Err(Mp4Error::Broken("avcC"));
    }
    let mut sets = Vec::new();
    let sps = cursor.u8()? & 0x1f;
    take_sets(&mut cursor, u16::from(sps), &mut sets)?;
    let pps = cursor.u8()?;
    take_sets(&mut cursor, u16::from(pps), &mut sets)?;
    Ok(sets)
}

fn take_sets(cursor: &mut Cursor<'_>, count: u16, sets: &mut Vec<Vec<u8>>) -> Result<(), Mp4Error> {
    for _ in 0..count {
        let length = cursor.u16()?;
        sets.push(cursor.slice(usize::from(length))?.to_vec());
    }
    Ok(())
}

fn hevc(sets: &[Vec<u8>]) -> Result<Vec<u8>, Mp4Error> {
    let kinds = HEVC_KINDS.map(|kind| (kind, of_kind(sets, |header| (header >> 1) & 0x3f == kind)));
    if kinds.iter().any(|(_, found)| found.is_empty()) {
        return Err(Mp4Error::BadParameterSets(
            "one of VPS, SPS and PPS is missing",
        ));
    }
    let short = Mp4Error::BadParameterSets("the SPS makes no sense");
    let plain = kinds
        .iter()
        .find(|(kind, _)| *kind == 33)
        .and_then(|(_, found)| found.first())
        .map(|set| unescape(set))
        .unwrap_or_default();
    // Two bytes of unit header, one with the layers, twelve with profile and level.
    let mut cursor = Cursor::new(&plain);
    let Ok([_, _, about]) = cursor.array::<3>() else {
        return Err(short);
    };
    let Ok(profile) = cursor.array::<12>() else {
        return Err(short);
    };
    let layers = (about >> 1) & 7;
    let depth = h265_depth(&plain, layers).ok_or(short)?;

    let mut out = vec![1];
    out.extend(profile);
    // Nothing is said about parts that can be decoded side by side.
    out.extend([0xf0, 0, 0xfc]);
    out.extend(depths(depth));
    // Mean frame rate not given; layers in time, whether they nest, lengths of 4 bytes.
    out.extend([0, 0, (((layers + 1) & 7) << 3) | ((about & 1) << 2) | 3]);
    out.push(3);
    for (kind, found) in &kinds {
        // The first bit: all sets of this kind are here, none in the frames.
        out.push(0x80 | kind);
        put_u16(&mut out, u16::from(count(found, u8::MAX)?));
        for set in found {
            put_set(&mut out, set)?;
        }
    }
    Ok(out)
}

fn hevc_sets(content: &[u8]) -> Result<Vec<Vec<u8>>, Mp4Error> {
    let mut cursor = Cursor::new(content);
    let version = cursor.u8()?;
    cursor.slice(20)?;
    let lengths = cursor.u8()?;
    if version != 1 || lengths & 3 != 3 {
        return Err(Mp4Error::Broken("hvcC"));
    }
    let mut sets = Vec::new();
    for _ in 0..cursor.u8()? {
        cursor.u8()?;
        let count = cursor.u16()?;
        take_sets(&mut cursor, count, &mut sets)?;
    }
    Ok(sets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{H264_PPS, H264_SPS, H265_PPS, H265_SPS, H265_VPS, config, h264, h265};

    #[test]
    fn h264_is_written_as_the_standard_says() {
        let mut expected = vec![1, 0x64, 0, 0x1f, 0xff, 0xe1, 0, 26];
        expected.extend(H264_SPS);
        expected.extend([1, 0, 6]);
        expected.extend(H264_PPS);
        expected.extend([0xfd, 0xf8, 0xf8, 0]);
        assert_eq!(decoder_config(&h264()).unwrap(), expected);
    }

    #[test]
    fn h265_is_written_as_the_standard_says() {
        let written = decoder_config(&h265()).unwrap();
        let expected = [
            1, 0x01, 0x60, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 0x5d, 0xf0, 0, 0xfc, 0xfd, 0xf8, 0xf8, 0,
            0, 0x0f, 3, 0xa0, 0, 1, 0, 6,
        ];
        assert_eq!(&written[..expected.len()], expected);
    }

    #[test]
    fn the_sets_come_back() {
        for config in [h264(), h265()] {
            let written = decoder_config(&config).unwrap();
            let sets = parameter_sets(config.codec(), &written).unwrap();
            assert_eq!(sets, config.parameter_sets());
            for end in 0..written.len().min(40) {
                assert!(parameter_sets(config.codec(), &written[..end]).is_err());
            }
        }
    }

    #[test]
    fn missing_and_short_sets_are_refused() {
        let (cut, no_body): (&[u8], &[u8]) = (&[0x67, 0x64], &[0x67, 0x64, 0, 0x1f]);
        let cut_h265: &[u8] = &[0x42, 1, 1, 1];
        for (codec, sets) in [
            (Codec::H264, vec![]),
            (Codec::H264, vec![H264_SPS]),
            (Codec::H264, vec![cut, H264_PPS]),
            (Codec::H264, vec![no_body, H264_PPS]),
            (Codec::H265, vec![H265_SPS, H265_PPS]),
            (Codec::H265, vec![H265_VPS, cut_h265, H265_PPS]),
        ] {
            assert!(
                matches!(
                    decoder_config(&config(codec, &sets)),
                    Err(Mp4Error::BadParameterSets(_))
                ),
                "{sets:?}"
            );
        }
        assert_eq!(
            decoder_config(&config(Codec::Av1, &[])),
            Err(Mp4Error::UnsupportedCodec(Codec::Av1))
        );
    }
}
