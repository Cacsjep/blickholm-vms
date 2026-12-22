//! From received bytes to whole messages. Knows no connection: bytes go in, events come out, and
//! every rule of the protocol for what is received is checked here.

use crate::frame::{self, Head, Op, Role, mask, may_be_sent};
use crate::{Message, code};

/// Something complete that was received.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// A whole message.
    Message(Message),
    /// The other side asks for a sign of life, which carries these bytes back.
    Ping(Vec<u8>),
    /// The other side gave one.
    Pong,
    /// The other side's goodbye, with [`code::NONE`] when it gave no code.
    Close {
        /// The code.
        code: u16,
        /// The reason, often empty.
        reason: String,
    },
}

/// A broken rule: the code and the reason the connection is closed with.
#[derive(Debug, PartialEq, Eq)]
pub struct Violation {
    /// One of [`code`].
    pub code: u16,
    /// Which rule, as a sentence.
    pub reason: &'static str,
}

fn protocol(reason: &'static str) -> Violation {
    Violation {
        code: code::PROTOCOL,
        reason,
    }
}

/// The frame that is being received.
struct Current {
    head: Head,
    /// How much of its payload is there already.
    seen: u64,
}

/// Joins what one side receives to messages.
pub struct Decoder {
    /// Which side receives.
    role: Role,
    max_message: usize,
    /// Received and not looked at yet. Holds one read and the start of a head at most.
    input: Vec<u8>,
    current: Option<Current>,
    /// The message whose parts are being joined: whether it is text, and its bytes.
    message: Option<(bool, Vec<u8>)>,
    /// The payload of the ping, pong or close that is being received.
    control: Vec<u8>,
}

impl Decoder {
    /// `role` is the side that receives, `max_message` its limit in bytes.
    pub fn new(role: Role, max_message: usize) -> Self {
        Self {
            role,
            max_message,
            input: Vec::new(),
            current: None,
            message: None,
            control: Vec::new(),
        }
    }

    /// Takes received bytes. [`Decoder::event`] is asked until it has nothing before more come.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.input.extend_from_slice(bytes);
    }

    /// The next complete thing; `None` when more bytes are needed. After an error the connection
    /// is over.
    pub fn event(&mut self) -> Result<Option<Event>, Violation> {
        let mut input = std::mem::take(&mut self.input);
        let mut rest = input.as_slice();
        let found = loop {
            let step = self.step(&mut rest)?;
            match step {
                Step::More => break None,
                Step::Goes => {}
                Step::Done(event) => break Some(event),
            }
        };
        let used = input.len().saturating_sub(rest.len());
        input.drain(..used);
        self.input = input;
        Ok(found)
    }

    fn step(&mut self, input: &mut &[u8]) -> Result<Step, Violation> {
        let mut current = match self.current.take() {
            Some(current) => current,
            None => {
                let Some((head, size)) = frame::parse(input).map_err(protocol)? else {
                    return Ok(Step::More);
                };
                self.begin(&head)?;
                *input = input.get(size..).unwrap_or_default();
                Current { head, seen: 0 }
            }
        };
        let missing = current.head.len.saturating_sub(current.seen);
        let size = usize::try_from(missing).map_or(input.len(), |missing| missing.min(input.len()));
        let (part, rest) = input.split_at_checked(size).unwrap_or((*input, &[]));
        *input = rest;

        let target = match &mut self.message {
            _ if current.head.op.is_control() => &mut self.control,
            Some((_, bytes)) => bytes,
            None => return Err(protocol("A part came without its message.")),
        };
        let start = target.len();
        target.extend_from_slice(part);
        if let (Some(key), Some(new)) = (current.head.mask, target.get_mut(start..)) {
            mask(new, key, current.seen);
        }
        current.seen = current.seen.saturating_add(part.len() as u64);
        if current.seen < current.head.len {
            self.current = Some(current);
            return Ok(Step::More);
        }
        self.end(&current.head)
    }

    /// Checks a new frame against what was received before, ahead of its payload.
    fn begin(&mut self, head: &Head) -> Result<(), Violation> {
        match (self.role, head.mask) {
            (Role::Server, None) => return Err(protocol("A client must mask its frames.")),
            (Role::Client, Some(_)) => {
                return Err(protocol("A server must not mask its frames."));
            }
            _ => {}
        }
        let held = match (head.op, &self.message) {
            (Op::Close | Op::Ping | Op::Pong, _) => {
                self.control.clear();
                return Ok(());
            }
            (Op::Continue, Some((_, bytes))) => bytes.len(),
            (Op::Text | Op::Binary, None) => {
                self.message = Some((head.op == Op::Text, Vec::new()));
                0
            }
            (Op::Continue, None) => {
                return Err(protocol("A message goes on that never began."));
            }
            (Op::Text | Op::Binary, Some(_)) => {
                return Err(protocol("A message began inside another one."));
            }
        };
        let room = self.max_message.saturating_sub(held);
        if usize::try_from(head.len).map_or(true, |len| len > room) {
            return Err(Violation {
                code: code::TOO_LARGE,
                reason: "The message is larger than this connection takes.",
            });
        }
        Ok(())
    }

    /// The payload of a frame is complete.
    fn end(&mut self, head: &Head) -> Result<Step, Violation> {
        let event = match head.op {
            Op::Ping => Event::Ping(std::mem::take(&mut self.control)),
            Op::Pong => Event::Pong,
            Op::Close => goodbye(&self.control)?,
            Op::Continue | Op::Text | Op::Binary if !head.last => return Ok(Step::Goes),
            Op::Continue | Op::Text | Op::Binary => match self.message.take() {
                Some((true, bytes)) => Event::Message(Message::Text(
                    String::from_utf8(bytes).map_err(|_| BAD_TEXT)?,
                )),
                Some((false, bytes)) => Event::Message(Message::Binary(bytes)),
                None => return Ok(Step::Goes),
            },
        };
        Ok(Step::Done(event))
    }
}

const BAD_TEXT: Violation = Violation {
    code: code::BAD_TEXT,
    reason: "A text is not UTF-8.",
};

enum Step {
    /// More bytes are needed.
    More,
    /// A frame ended, and its message goes on.
    Goes,
    Done(Event),
}

fn goodbye(payload: &[u8]) -> Result<Event, Violation> {
    let Some((code, reason)) = payload.split_first_chunk::<2>() else {
        if payload.is_empty() {
            return Ok(Event::Close {
                code: code::NONE,
                reason: String::new(),
            });
        }
        return Err(protocol("A close has half a code."));
    };
    let code = u16::from_be_bytes(*code);
    if !may_be_sent(code) {
        return Err(protocol("A close has a code that is never sent."));
    }
    let reason = std::str::from_utf8(reason).map_err(|_| BAD_TEXT)?;
    Ok(Event::Close {
        code,
        reason: reason.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything these bytes mean to a side with a limit of 1000 bytes, fed in parts.
    fn read(role: Role, bytes: &[u8], part: usize) -> Result<Vec<Event>, u16> {
        let mut decoder = Decoder::new(role, 1000);
        let mut events = Vec::new();
        for part in bytes.chunks(part) {
            decoder.feed(part);
            while let Some(event) = decoder.event().map_err(|broken| broken.code)? {
                events.push(event);
            }
            assert!(decoder.input.len() < 14, "{}", decoder.input.len());
        }
        Ok(events)
    }

    fn frame(first: u8, payload: &[u8]) -> Vec<u8> {
        let head = Head {
            last: first & 0x80 != 0,
            op: frame::parse(&[first | 0x80, 0]).unwrap().unwrap().0.op,
            mask: None,
            len: payload.len() as u64,
        };
        let mut bytes = head.to_bytes();
        bytes.extend_from_slice(payload);
        bytes
    }

    fn text(text: &str) -> Event {
        Event::Message(Message::Text(text.to_owned()))
    }

    #[test]
    fn messages_of_the_rfc_arrive_in_any_parts() {
        let masked = [
            0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58,
        ];
        // In two parts with a ping between them, then an empty text.
        let parts = [
            &[0x01, 0x03][..],
            b"Hel",
            &[0x89, 0x01],
            b"?",
            &[0x80, 0x02],
            b"lo",
            &[0x81, 0x00],
        ]
        .concat();
        for part in 1..20 {
            assert_eq!(read(Role::Server, &masked, part), Ok(vec![text("Hello")]));
            assert_eq!(
                read(Role::Client, &parts, part),
                Ok(vec![Event::Ping(b"?".to_vec()), text("Hello"), text("")])
            );
        }
    }

    #[test]
    fn the_limit_counts_all_parts() {
        let fits = [frame(0x02, &[1; 600]), frame(0x80, &[1; 400])].concat();
        assert_eq!(
            read(Role::Client, &fits, 64),
            Ok(vec![Event::Message(Message::Binary(vec![1; 1000]))])
        );
        let over = [frame(0x02, &[1; 600]), frame(0x80, &[1; 401])].concat();
        assert_eq!(read(Role::Client, &over, 64), Err(code::TOO_LARGE));
        // The head alone is enough: nothing of 2^62 bytes is waited for.
        let huge = [0x82, 0x7f, 0x40, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(read(Role::Client, &huge, 64), Err(code::TOO_LARGE));
    }

    #[test]
    fn every_violation_has_its_code() {
        let cases = [
            (Role::Server, frame(0x81, b"a"), code::PROTOCOL),
            (
                Role::Client,
                vec![0x81, 0x81, 1, 2, 3, 4, 5],
                code::PROTOCOL,
            ),
            (Role::Client, frame(0x80, b"a"), code::PROTOCOL),
            (
                Role::Client,
                [frame(0x01, b"a"), frame(0x81, b"b")].concat(),
                code::PROTOCOL,
            ),
            (Role::Client, vec![0xc1, 0x00], code::PROTOCOL),
            (Role::Client, vec![0x09, 0x00], code::PROTOCOL),
            (Role::Client, frame(0x81, b"\xff"), code::BAD_TEXT),
            (Role::Client, frame(0x88, b"\x03"), code::PROTOCOL),
            (Role::Client, frame(0x88, b"\x03\xed"), code::PROTOCOL),
            (Role::Client, frame(0x88, b"\x03\xe8\xff"), code::BAD_TEXT),
        ];
        for (role, bytes, expected) in cases {
            assert_eq!(read(role, &bytes, 3), Err(expected), "{bytes:?}");
        }
    }

    #[test]
    fn a_character_may_be_cut_between_parts() {
        let bytes = [frame(0x01, b"\xc3"), frame(0x80, b"\xbc")].concat();
        assert_eq!(read(Role::Client, &bytes, 9), Ok(vec![text("ü")]));
    }

    #[test]
    fn a_goodbye_carries_code_and_reason() {
        let close = |code, reason: &str| Event::Close {
            code,
            reason: reason.to_owned(),
        };
        for (payload, expected) in [
            (&b""[..], close(code::NONE, "")),
            (&b"\x03\xe8"[..], close(1000, "")),
            (&b"\x0f\xa0bye"[..], close(4000, "bye")),
        ] {
            let read = read(Role::Client, &frame(0x88, payload), 64);
            assert_eq!(read, Ok(vec![expected]));
        }
    }
}
