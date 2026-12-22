//! H.264 in RTP (RFC 6184): single units, several in one packet (STAP-A), one in several packets
//! (FU-A). The interleaved forms are not taken: no camera is asked for them.

use bh_media::StartPoint;

use crate::units::{Builder, Kind, SetKind};

pub(crate) fn kind(unit: &[u8]) -> Kind {
    let slice = |start| Kind::Slice {
        start,
        // `first_mb_in_slice` is 0, which is a single 1.
        first: unit.get(1).is_some_and(|byte| byte & 0x80 != 0),
    };
    match unit.first().map(|byte| byte & 0x1f) {
        Some(1 | 2) => slice(StartPoint::No),
        Some(5) => slice(StartPoint::Clean),
        Some(7) => Kind::Set(SetKind::Sequence),
        Some(8) => Kind::Set(SetKind::Picture),
        _ => Kind::Other,
    }
}

pub(crate) fn unpack(payload: &[u8], builder: &mut Builder) {
    let [first, rest @ ..] = payload else { return };
    match first & 0x1f {
        1..=23 => builder.whole(payload),
        24 => several(rest, builder),
        28 => {
            let [piece, rest @ ..] = rest else {
                return builder.spoil();
            };
            if piece & 0x80 != 0 {
                builder.begin(&[(first & 0xe0) | (piece & 0x1f)]);
            }
            builder.more(rest);
            if piece & 0x40 != 0 {
                builder.end();
            }
        }
        _ => builder.spoil(),
    }
}

/// Units with their length in 2 bytes before each. H.265 has the same.
pub(crate) fn several(mut rest: &[u8], builder: &mut Builder) {
    while !rest.is_empty() {
        let unit = rest.split_first_chunk::<2>().and_then(|(length, behind)| {
            behind.split_at_checked(usize::from(u16::from_be_bytes(*length)))
        });
        let Some((unit, behind)) = unit else {
            return builder.spoil();
        };
        builder.whole(unit);
        rest = behind;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpacked(packets: &[&[u8]]) -> Option<Vec<u8>> {
        let mut builder = Builder::default();
        for packet in packets {
            unpack(packet, &mut builder);
        }
        builder.bytes().map(<[u8]>::to_vec)
    }

    #[test]
    fn all_three_forms_give_units() {
        let single: &[u8] = &[0x41, 9];
        let several: &[u8] = &[0x78, 0, 2, 0x67, 1, 0, 1, 0x68];
        let pieces: [&[u8]; 3] = [&[0x7c, 0x85, 1, 2], &[0x7c, 0x05, 3], &[0x7c, 0x45, 4]];
        assert_eq!(unpacked(&[single]).unwrap(), [0, 0, 0, 2, 0x41, 9]);
        assert_eq!(
            unpacked(&[several]).unwrap(),
            [0, 0, 0, 2, 0x67, 1, 0, 0, 0, 1, 0x68]
        );
        assert_eq!(unpacked(&pieces).unwrap(), [0, 0, 0, 5, 0x65, 1, 2, 3, 4]);
        assert!(unpacked(&[&[]]).unwrap().is_empty());
    }

    #[test]
    fn pieces_give_the_unit_they_are_of() {
        let unit: Vec<u8> = (0..100).map(|byte| byte | 0x61).collect();
        for most in [10, 99, 100] {
            let payloads = crate::testing::h264_payloads(&unit, most);
            assert!(payloads.iter().all(|payload| payload.len() <= most));
            let payloads: Vec<&[u8]> = payloads.iter().map(Vec::as_slice).collect();
            assert_eq!(unpacked(&payloads).unwrap()[4..], unit, "{most}");
        }
    }

    #[test]
    fn broken_packets_spoil_the_picture() {
        let broken: [&[&[u8]]; 9] = [
            &[&[0x78, 0]],
            &[&[0x78, 0, 0]],
            &[&[0x78, 0, 9, 1]],
            &[&[0x7c]],
            &[&[0x7c, 0x05, 3]],
            &[&[0x7c, 0x85, 1], &[0x7c, 0x85, 1], &[0x7c, 0x45, 1]],
            &[&[0x00, 1]],
            &[&[0x19, 1]],
            &[&[0x1f, 1]],
        ];
        for packets in broken {
            assert_eq!(unpacked(packets), None, "{packets:?}");
        }
    }

    #[test]
    fn kinds() {
        let slice = |start, first| Kind::Slice { start, first };
        assert_eq!(kind(&[0x65, 0x88]), slice(StartPoint::Clean, true));
        assert_eq!(kind(&[0x41, 0x9a]), slice(StartPoint::No, true));
        assert_eq!(kind(&[0x41, 0x40]), slice(StartPoint::No, false));
        assert_eq!(kind(&[0x67]), Kind::Set(SetKind::Sequence));
        assert_eq!(kind(&[0x06, 1]), Kind::Other);
        assert_eq!(kind(&[]), Kind::Other);
    }
}
