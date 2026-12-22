//! ONVIF metadata in RTP (ONVIF Streaming 5.2.1.1): XML documents, cut into packets wherever it
//! fits; the marker is on the last packet of each.

use bh_media::UtcMicros;

use crate::plain::{Piece, Unpack};
use crate::rtp::Packet;

/// More than a camera has to say about one moment.
const MAX_DOCUMENT: usize = 1024 * 1024;

#[derive(Default)]
pub(crate) struct Metadata {
    open: Option<Piece>,
    /// The beginning of this document is missing.
    skips: bool,
}

impl Unpack for Metadata {
    fn unpack(
        &mut self,
        packet: &Packet<'_>,
        arrival: UtcMicros,
        unsure: bool,
        out: &mut Vec<Piece>,
    ) -> u32 {
        let mut thrown_away = 0;
        if unsure {
            thrown_away += u32::from(self.open.take().is_some());
            self.skips = true;
        } else if self
            .open
            .as_ref()
            .is_some_and(|open| open.timestamp != packet.timestamp)
        {
            // A camera without markers: a new time is a new document.
            out.extend(self.open.take());
        }
        if self.skips {
            let begins = begins_document(packet.payload);
            self.skips = !begins && !packet.marker;
            if !begins {
                return thrown_away;
            }
        }
        let mut piece = self.open.take().unwrap_or_else(|| Piece {
            timestamp: packet.timestamp,
            arrival,
            bytes: Vec::new(),
        });
        if piece.bytes.len() + packet.payload.len() > MAX_DOCUMENT {
            self.skips = !packet.marker;
            return thrown_away + 1;
        }
        piece.bytes.extend(packet.payload);
        if !packet.marker {
            self.open = Some(piece);
        } else if !piece.bytes.is_empty() {
            out.push(piece);
        }
        thrown_away
    }

    fn restart(&mut self) {
        *self = Self::default();
    }
}

/// `<?xml`, or `<tt:MetadataStream` with any prefix.
fn begins_document(bytes: &[u8]) -> bool {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = text.trim_ascii_start();
    let end = text
        .iter()
        .position(|byte| byte.is_ascii_whitespace() || *byte == b'>')
        .unwrap_or(text.len());
    let word = text.get(..end).unwrap_or_default();
    word == b"<?xml" || (word.starts_with(b"<") && word.ends_with(b"MetadataStream"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Stream(Metadata);

    impl Stream {
        fn feed(&mut self, time: u32, marker: bool, unsure: bool, text: &str) -> Vec<String> {
            let packet = Packet {
                marker,
                payload_type: 98,
                sequence: 0,
                timestamp: time,
                source: 7,
                payload: text.as_bytes(),
            };
            let arrival = UtcMicros::new(1).unwrap();
            let mut out = Vec::new();
            self.0.unpack(&packet, arrival, unsure, &mut out);
            out.into_iter()
                .map(|piece| String::from_utf8(piece.bytes).unwrap())
                .collect()
        }
    }

    #[test]
    fn documents_are_joined() {
        let mut stream = Stream::default();
        assert!(
            stream
                .feed(1, false, true, "<tt:MetadataStream a=''>")
                .is_empty()
        );
        let whole = stream.feed(1, true, false, "<b/></tt:MetadataStream>");
        assert_eq!(whole, ["<tt:MetadataStream a=''><b/></tt:MetadataStream>"]);
        assert_eq!(stream.feed(2, true, false, "<x/>"), ["<x/>"]);
        // Without a marker the next time ends it.
        assert!(stream.feed(3, false, false, "<y>").is_empty());
        assert_eq!(stream.feed(4, true, false, "<z/>"), ["<y>", "<z/>"]);
    }

    #[test]
    fn a_document_without_its_beginning_is_left_out() {
        let mut stream = Stream::default();
        assert!(stream.feed(1, false, true, "b/>").is_empty());
        assert!(stream.feed(1, true, false, "</a>").is_empty());
        assert_eq!(stream.feed(2, true, false, "<c/>"), ["<c/>"]);
        // The end of one and the beginning of the next are missing, then a whole one comes.
        stream.feed(3, false, false, "<d>");
        assert!(stream.feed(4, true, true, "</e>").is_empty());
        assert_eq!(stream.feed(5, true, true, "<?xml ?>"), ["<?xml ?>"]);
    }

    #[test]
    fn a_document_has_an_upper_end() {
        let mut stream = Stream::default();
        let half = "x".repeat(MAX_DOCUMENT / 2 + 1);
        stream.feed(1, false, true, "<?xml ?>");
        assert!(stream.feed(1, false, false, &half).is_empty());
        assert!(stream.feed(1, false, false, &half).is_empty());
        assert!(stream.0.open.is_none());
        assert!(stream.feed(1, true, false, "end").is_empty());
        assert_eq!(stream.feed(2, true, false, "<f/>"), ["<f/>"]);
    }
}
