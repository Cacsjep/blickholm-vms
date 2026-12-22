//! H.265 in RTP (RFC 7798): single units, several in one packet (AP), one in several packets
//! (FU). Order numbers (`sprop-max-don-diff` above 0) are not taken: cameras do not use them.

use bh_media::StartPoint;

use crate::h264::several;
use crate::units::{Builder, Kind, SetKind};

pub(crate) fn kind(unit: &[u8]) -> Kind {
    let slice = |start| Kind::Slice {
        start,
        first: unit.get(2).is_some_and(|byte| byte & 0x80 != 0),
    };
    match unit.first().map(|byte| (byte >> 1) & 0x3f) {
        // BLA and IDR.
        Some(16..=20) => slice(StartPoint::Clean),
        // CRA.
        Some(21) => slice(StartPoint::Open),
        Some(0..=31) => slice(StartPoint::No),
        Some(32) => Kind::Set(SetKind::Video),
        Some(33) => Kind::Set(SetKind::Sequence),
        Some(34) => Kind::Set(SetKind::Picture),
        _ => Kind::Other,
    }
}

pub(crate) fn unpack(payload: &[u8], builder: &mut Builder) {
    if payload.is_empty() {
        return;
    }
    let [first, second, rest @ ..] = payload else {
        return builder.spoil();
    };
    match (first >> 1) & 0x3f {
        0..=47 => builder.whole(payload),
        48 => several(rest, builder),
        49 => {
            let [piece, rest @ ..] = rest else {
                return builder.spoil();
            };
            if piece & 0x80 != 0 {
                builder.begin(&[(first & 0x81) | ((piece & 0x3f) << 1), *second]);
            }
            builder.more(rest);
            if piece & 0x40 != 0 {
                builder.end();
            }
        }
        _ => builder.spoil(),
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
        let several: &[u8] = &[0x60, 1, 0, 2, 0x40, 1, 0, 3, 0x42, 1, 9];
        // An IDR picture (type 19) in three pieces.
        let pieces: [&[u8]; 3] = [
            &[0x62, 1, 0x93, 5],
            &[0x62, 1, 0x13, 6],
            &[0x62, 1, 0x53, 7],
        ];
        assert_eq!(unpacked(&[&[2, 1, 8]]).unwrap(), [0, 0, 0, 3, 2, 1, 8]);
        assert_eq!(
            unpacked(&[several]).unwrap(),
            [0, 0, 0, 2, 0x40, 1, 0, 0, 0, 3, 0x42, 1, 9]
        );
        assert_eq!(unpacked(&pieces).unwrap(), [0, 0, 0, 5, 0x26, 1, 5, 6, 7]);
    }

    #[test]
    fn broken_packets_spoil_the_picture() {
        let broken: [&[&[u8]]; 6] = [
            &[&[0x26]],
            &[&[0x60, 1, 0]],
            &[&[0x60, 1, 0, 9, 1]],
            &[&[0x62, 1]],
            &[&[0x62, 1, 0x13, 6]],
            &[&[0x64, 1, 1]],
        ];
        for packets in broken {
            assert_eq!(unpacked(packets), None, "{packets:?}");
        }
    }

    #[test]
    fn kinds() {
        let slice = |start, first| Kind::Slice { start, first };
        assert_eq!(kind(&[0x26, 1, 0x80]), slice(StartPoint::Clean, true));
        assert_eq!(kind(&[0x2a, 1, 0x80]), slice(StartPoint::Open, true));
        assert_eq!(kind(&[0x02, 1, 0x10]), slice(StartPoint::No, false));
        assert_eq!(kind(&[0x2c, 1]), slice(StartPoint::No, false));
        assert_eq!(kind(&[0x40, 1]), Kind::Set(SetKind::Video));
        assert_eq!(kind(&[0x4e, 1]), Kind::Other);
    }
}
