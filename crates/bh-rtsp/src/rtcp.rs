//! The few RTCP packets we send (RFC 3550, RFC 4585). Those of the camera are left unread: they
//! hold its clock, which is never used.

const NAME: &[u8; 13] = b"blickholm-vms";

/// We only have to differ from the camera, the one other source in the session.
fn own(source: u32) -> u32 {
    source.wrapping_add(1)
}

/// "Still here": a receiver report without numbers, and the name that must go with it.
pub(crate) fn report(source: u32) -> Vec<u8> {
    let own = own(source).to_be_bytes();
    let mut packet = vec![0x80, 201, 0, 1];
    packet.extend(own);
    // The name with its two bytes in front and one or more zeros behind fills 4 words.
    packet.extend([0x81, 202, 0, 5]);
    packet.extend(own);
    packet.extend([1, 13]);
    packet.extend(NAME);
    packet.push(0);
    packet
}

/// Asks for a key frame: "picture loss".
pub(crate) fn picture_loss(source: u32) -> Vec<u8> {
    let mut packet = report(source);
    packet.extend([0x81, 206, 0, 2]);
    packet.extend(own(source).to_be_bytes());
    packet.extend(source.to_be_bytes());
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_length_is_that_of_its_packet() {
        let bytes = picture_loss(u32::MAX);
        let mut rest = bytes.as_slice();
        let mut kinds = Vec::new();
        while let [first, kind, high, low, ..] = rest {
            assert_eq!(first >> 6, 2);
            kinds.push(*kind);
            let words = usize::from(u16::from_be_bytes([*high, *low])) + 1;
            assert_eq!(rest[4..8], [0; 4]);
            rest = &rest[words * 4..];
        }
        assert!(rest.is_empty());
        assert_eq!(kinds, [201, 202, 206]);
        assert!(bytes.ends_with(&[0xff; 4]));
    }
}
