//! RTSP 1.0 messages (RFC 2326) and the packets between them, as bytes. What comes in is read
//! piece by piece: nothing is assumed about where one read of the connection ends.

use std::fmt;
use std::ops::Range;

const MAX_LINE: usize = 8 * 1024;
const MAX_HEAD: usize = 64 * 1024;
const MAX_HEADERS: usize = 100;
const MAX_BODY: usize = 256 * 1024;
/// Free room for one read of the connection.
const READ: usize = 16 * 1024;
const MAX_SHOWN: usize = 100;

/// A request without a body. Control characters in a value would end its line and are left out.
pub(crate) fn request(method: &str, uri: &str, cseq: u32, headers: &[(&str, &str)]) -> Vec<u8> {
    let mut text = format!("{method} {uri} RTSP/1.0\r\nCSeq: {cseq}\r\n");
    for (name, value) in headers {
        text.push_str(name);
        text.push_str(": ");
        text.extend(value.chars().filter(|c| !c.is_control()));
        text.push_str("\r\n");
    }
    text.push_str("User-Agent: Blickholm VMS\r\n\r\n");
    text.into_bytes()
}

/// A packet on a channel of the connection. `None` when it is too long for one.
pub(crate) fn packet(channel: u8, data: &[u8]) -> Option<Vec<u8>> {
    let mut packet = vec![b'$', channel];
    packet.extend(u16::try_from(data.len()).ok()?.to_be_bytes());
    packet.extend(data);
    Some(packet)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start {
    Answer {
        status: u16,
        reason: String,
    },
    /// Cameras may ask us something, too.
    Question {
        method: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub start: Start,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Message {
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.headers
            .iter()
            .filter(move |(given, _)| given.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(given, _)| given.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn cseq(&self) -> Option<u32> {
        self.header("CSeq")?.parse().ok()
    }

    /// 0 for a question.
    pub fn status(&self) -> u16 {
        match self.start {
            Start::Answer { status, .. } => status,
            Start::Question { .. } => 0,
        }
    }

    pub fn reason(&self) -> &str {
        match &self.start {
            Start::Answer { reason, .. } => reason,
            Start::Question { .. } => "",
        }
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Incoming {
    Message(Message),
    /// Its bytes are those of [`Decoder::bytes`], until the next read.
    Packet {
        channel: u8,
        at: Range<usize>,
    },
}

/// The other side does not keep to the protocol. The connection is of no more use.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Broken {
    NotRtsp { found: String },
    TooLarge(&'static str),
    BadLength { given: String },
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRtsp { found } => f.write_str(found),
            Self::TooLarge(what) => write!(f, "{what} is too large"),
            Self::BadLength { given } => write!(f, "Content-Length: {given}"),
        }
    }
}

fn shown(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.get(..4 * MAX_SHOWN).unwrap_or(bytes))
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(MAX_SHOWN)
        .collect()
}

/// Cuts what comes in into messages and packets.
#[derive(Default)]
pub(crate) struct Decoder {
    buffer: Vec<u8>,
    /// Where the first message not yet given out begins, or its body when `head` is set.
    at: usize,
    /// Where the first line of it begins that is not yet complete.
    line: usize,
    /// A message whose body of this length is still coming.
    head: Option<(Message, usize)>,
}

impl Decoder {
    /// Where the next bytes go. To be asked for only after [`Decoder::take`] gave `None`.
    pub fn room(&mut self) -> &mut Vec<u8> {
        self.buffer.drain(..self.at);
        self.line = self.line.saturating_sub(self.at);
        self.at = 0;
        self.buffer.reserve(READ);
        &mut self.buffer
    }

    pub fn bytes(&self, at: Range<usize>) -> &[u8] {
        self.buffer.get(at).unwrap_or_default()
    }

    /// `None`: more bytes are needed.
    pub fn take(&mut self) -> Result<Option<Incoming>, Broken> {
        if self.head.is_some() {
            return Ok(self.body());
        }
        // Some cameras send an empty line too many.
        while let Some(b'\r' | b'\n') = self.buffer.get(self.at) {
            self.at += 1;
        }
        self.line = self.line.max(self.at);
        match self.buffer.get(self.at) {
            None => Ok(None),
            Some(b'$') => Ok(self.packet()),
            Some(first) if first.is_ascii_uppercase() => self.message(),
            Some(_) => Err(Broken::NotRtsp {
                found: shown(self.rest()),
            }),
        }
    }

    fn rest(&self) -> &[u8] {
        self.buffer.get(self.at..).unwrap_or_default()
    }

    fn packet(&mut self) -> Option<Incoming> {
        let [_, channel, high, low] = *self.rest().first_chunk::<4>()?;
        let from = self.at + 4;
        let to = from + usize::from(u16::from_be_bytes([high, low]));
        if to > self.buffer.len() {
            return None;
        }
        self.at = to;
        Some(Incoming::Packet {
            channel,
            at: from..to,
        })
    }

    fn message(&mut self) -> Result<Option<Incoming>, Broken> {
        loop {
            let rest = self.buffer.get(self.line..).unwrap_or_default();
            let end = rest.iter().position(|byte| *byte == b'\n');
            if end.unwrap_or(rest.len()) > MAX_LINE {
                return Err(Broken::TooLarge("a line"));
            }
            let Some(end) = end else { return Ok(None) };
            let empty = matches!(rest.get(..end), Some([] | [b'\r']));
            self.line += end + 1;
            if self.line - self.at > MAX_HEAD {
                return Err(Broken::TooLarge("the head"));
            }
            if empty {
                break;
            }
        }
        let head = self.buffer.get(self.at..self.line).unwrap_or_default();
        let message = read_head(head, "RTSP/1.")?;
        let length = body_length(&message)?;
        self.head = Some((message, length));
        self.at = self.line;
        Ok(self.body())
    }

    fn body(&mut self) -> Option<Incoming> {
        let (_, length) = self.head.as_ref()?;
        let end = self.at + length;
        let body = self.buffer.get(self.at..end)?.to_vec();
        let (message, _) = self.head.take()?;
        self.at = end;
        Some(Incoming::Message(Message { body, ..message }))
    }
}

/// The head of an HTTP answer and what stands behind it. `None`: more bytes are needed.
pub(crate) fn http_head(bytes: &[u8]) -> Result<Option<(Message, &[u8])>, Broken> {
    let end = bytes.windows(4).position(|four| four == b"\r\n\r\n");
    if end.unwrap_or(bytes.len()) > MAX_HEAD {
        return Err(Broken::TooLarge("the head"));
    }
    match end.and_then(|end| bytes.split_at_checked(end + 4)) {
        Some((head, rest)) => Ok(Some((read_head(head, "HTTP/1.")?, rest))),
        None => Ok(None),
    }
}

/// The message without its body.
fn read_head(head: &[u8], protocol: &str) -> Result<Message, Broken> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.lines();
    let start = read_start(lines.next().unwrap_or_default(), protocol)?;
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        if line.starts_with([' ', '\t']) {
            // The value of the line before goes on.
            if let Some((_, value)) = headers.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((name, value)) = line.split_once(':') {
            if headers.len() == MAX_HEADERS {
                return Err(Broken::TooLarge("the number of headers"));
            }
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    Ok(Message {
        start,
        headers,
        body: Vec::new(),
    })
}

fn body_length(message: &Message) -> Result<usize, Broken> {
    let length = match message.header("Content-Length") {
        None => 0,
        Some(given) => given.parse().map_err(|_| Broken::BadLength {
            given: shown(given.as_bytes()),
        })?,
    };
    if length > MAX_BODY {
        return Err(Broken::TooLarge("the body"));
    }
    Ok(length)
}

fn read_start(line: &str, protocol: &str) -> Result<Start, Broken> {
    let mut words = line.trim_end().splitn(3, ' ');
    let mut word = || words.next().unwrap_or_default();
    let (first, second, third) = (word(), word(), word());
    if first.starts_with(protocol) {
        if let Some(status) = second
            .parse::<u16>()
            .ok()
            .filter(|s| (100..600).contains(s))
        {
            return Ok(Start::Answer {
                status,
                reason: third.to_owned(),
            });
        }
    } else if third.starts_with(protocol) {
        return Ok(Start::Question {
            method: first.to_owned(),
        });
    }
    Err(Broken::NotRtsp {
        found: shown(line.as_bytes()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(decoder: &mut Decoder, bytes: &[u8]) -> Result<Vec<Incoming>, Broken> {
        decoder.room().extend(bytes);
        let mut found = Vec::new();
        while let Some(incoming) = decoder.take()? {
            found.push(incoming);
        }
        Ok(found)
    }

    fn read(bytes: &[u8]) -> Result<Vec<Incoming>, Broken> {
        feed(&mut Decoder::default(), bytes)
    }

    fn message(bytes: &[u8]) -> Message {
        match read(bytes).unwrap().remove(0) {
            Incoming::Message(message) => message,
            other => panic!("{other:?}"),
        }
    }

    const STREAM: &[u8] =
        b"$\x00\x00\x03abc\r\nRTSP/1.0 200 OK\r\nCSeq: 7\r\nContent-Length: 4\r\n\r\n\
        $\r\n\n$\x01\x00\x00OPTIONS rtsp://a/ RTSP/1.0\nCSeq:1\n\n$\x00\x00\x01z";

    #[test]
    fn a_request_is_written() {
        let bytes = request("PLAY", "rtsp://a/", 3, &[("Session", "1\r\nX: y")]);
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            "PLAY rtsp://a/ RTSP/1.0\r\nCSeq: 3\r\nSession: 1X: y\r\n\
             User-Agent: Blickholm VMS\r\n\r\n"
        );
        assert_eq!(packet(1, b"ab").unwrap(), b"$\x01\x00\x02ab");
        assert_eq!(packet(1, &[0; 65_536]), None);
    }

    #[test]
    fn messages_and_packets_are_told_apart_wherever_a_read_ends() {
        for step in [1, 2, 3, 7, STREAM.len()] {
            let mut decoder = Decoder::default();
            let mut seen = Vec::new();
            for piece in STREAM.chunks(step) {
                decoder.room().extend(piece);
                while let Some(incoming) = decoder.take().unwrap() {
                    seen.push(match incoming {
                        Incoming::Message(message) => {
                            (message.status(), message.cseq(), message.body)
                        }
                        Incoming::Packet { channel, at } => {
                            (channel.into(), None, decoder.bytes(at).to_vec())
                        }
                    });
                }
            }
            assert_eq!(
                seen,
                [
                    (0, None, b"abc".to_vec()),
                    (200, Some(7), b"$\r\n\n".to_vec()),
                    (1, None, vec![]),
                    (0, Some(1), vec![]),
                    (0, None, b"z".to_vec()),
                ],
                "{step}"
            );
        }
    }

    #[test]
    fn odd_heads_are_taken() {
        let odd = message(
            b"RTSP/1.0 401\r\nwww-authenticate: Basic\r\n realm=\"a\"\r\nno header\r\n\
              WWW-Authenticate:Digest\r\n\r\n",
        );
        assert_eq!((odd.status(), odd.reason(), odd.cseq()), (401, "", None));
        let all: Vec<&str> = odd.all("WWW-Authenticate").collect();
        assert_eq!(all, ["Basic realm=\"a\"", "Digest"]);
        assert!(!odd.is_success());
    }

    #[test]
    fn the_head_of_an_http_answer() {
        let text = b"HTTP/1.0 200 OK\r\nContent-Length: 99999999\r\n\r\nRTSP";
        let (message, rest) = http_head(text).unwrap().unwrap();
        assert!(message.is_success());
        assert_eq!(rest, b"RTSP");
        assert_eq!(http_head(&text[..20]), Ok(None));
        assert!(http_head(b"RTSP/1.0 200 OK\r\n\r\n").is_err());
        assert!(http_head(&[b'a'; MAX_HEAD + 1]).is_err());
    }

    #[test]
    fn what_is_not_rtsp_is_refused() {
        for bytes in [
            &b"HTTP/1.1 400 Bad Request\r\n\r\n"[..],
            b"\x15\x03\x01\x00\x02",
            b"RTSP/1.0 abc OK\r\n\r\n",
            b"RTSP/1.0 99999 OK\r\n\r\n",
            b"RTSP/2.0 200 OK\r\n\r\n",
            b"HELLO\r\n\r\n",
        ] {
            assert!(matches!(read(bytes), Err(Broken::NotRtsp { .. })));
        }
        for length in ["-1", "x", "99999999999999999999999"] {
            let text = format!("RTSP/1.0 200 OK\r\nContent-Length: {length}\r\n\r\n");
            assert!(matches!(
                read(text.as_bytes()),
                Err(Broken::BadLength { .. })
            ));
        }
    }

    #[test]
    fn everything_has_an_upper_end() {
        let head = |more: &str| format!("RTSP/1.0 200 OK\r\n{more}\r\n\r\n");
        for text in [
            head(&format!("Content-Length: {}", MAX_BODY + 1)),
            head(&"a: b\r\n".repeat(MAX_HEADERS + 1)),
            head(&format!("a: {}", "b".repeat(MAX_LINE))),
            head(&format!("{}\r\n", "b".repeat(1000)).repeat(66)),
            // A line that never ends.
            "R".repeat(MAX_LINE + 1),
        ] {
            assert!(matches!(read(text.as_bytes()), Err(Broken::TooLarge(_))));
        }
    }

    #[test]
    fn cut_and_changed_input_ends_without_a_panic() {
        // The same row of numbers every time.
        let mut seed = 1_u32;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % below
        };
        for _ in 0..5_000 {
            let mut bytes = STREAM.to_vec();
            for _ in 0..random(4) + 1 {
                let at = random(bytes.len());
                bytes[at] = random(256) as u8;
            }
            bytes.truncate(random(bytes.len()) + 1);
            let mut decoder = Decoder::default();
            for piece in bytes.chunks(random(20) + 1) {
                if feed(&mut decoder, piece).is_err() {
                    break;
                }
            }
        }
    }
}
