//! What goes over the pipes between the recording server and a worker. A message is a head of 10
//! bytes and what it announces, numbers big-endian: kind, flags, number of the stream (4), length
//! (4). Both programs are of one version; the form is in the first message all the same, for a
//! worker that an update left behind.

use std::io::{self, Read, Write};
use std::sync::Arc;

use bh_media::{Codec, Format, Frame, MAX_FRAME_BYTES, PictureSize, StreamConfig, UtcMicros};
use bh_model::error::ApiError;
use bh_motion::{CELL_BYTES, Cells, Seen, Settings};

const FORM: u8 = 1;
const HEAD: usize = 10;
/// A frame and its time.
const MOST_TO_WORKER: usize = MAX_FRAME_BYTES + 8;
/// An error with all its values.
const MOST_FROM_WORKER: usize = 64 * 1024;

const SETTINGS: u8 = 1;
const CONFIG: u8 = 2;
const FRAME: u8 = 3;
const FORGET: u8 = 4;
const CLOSE: u8 = 5;

const HELLO: u8 = 11;
const BUSY: u8 = 12;
const DONE: u8 = 13;
const SEEN: u8 = 14;
const REFUSED: u8 = 15;

const KEY: u8 = 1;
const COMPARE: u8 = 1 << 1;
const YES: u8 = 1;

/// What the server says about a stream.
#[derive(Debug, Clone)]
pub(crate) enum Order {
    Settings(Settings),
    /// How the frames that follow are decoded.
    Config(Arc<StreamConfig>),
    Frame {
        frame: Arc<Frame>,
        /// The next picture is compared with the one compared last. The others are decoded only
        /// because this one needs them.
        compare: bool,
    },
    /// What follows does not go on from what was before.
    Forget,
    Close,
}

impl Order {
    pub fn write(&self, stream: u32, output: &mut dyn Write) -> io::Result<()> {
        match self {
            Self::Settings(settings) => {
                let numbers = [settings.sensitivity, settings.threshold];
                put(output, SETTINGS, 0, stream, &[&numbers])
            }
            Self::Config(config) => put(output, CONFIG, 0, stream, &[&config_bytes(config)?]),
            Self::Frame { frame, compare } => {
                let key = if frame.is_key_frame() { KEY } else { 0 };
                let compare = if *compare { COMPARE } else { 0 };
                let at = frame.arrival().get().to_be_bytes();
                put(
                    output,
                    FRAME,
                    key | compare,
                    stream,
                    &[&at, frame.payload()],
                )
            }
            Self::Forget => put(output, FORGET, 0, stream, &[]),
            Self::Close => put(output, CLOSE, 0, stream, &[]),
        }
    }
}

/// The same as the worker reads it.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard<'a> {
    Settings(Settings),
    Config(StreamConfig),
    Frame {
        at: UtcMicros,
        is_key: bool,
        compare: bool,
        payload: &'a [u8],
    },
    Forget,
    Close,
}

impl<'a> Heard<'a> {
    /// Waits for the next message and the number of its stream. `None`: the server is gone or
    /// wants the worker to end. `space` is used again and again.
    pub fn read(input: &mut dyn Read, space: &'a mut Vec<u8>) -> io::Result<Option<(u32, Self)>> {
        let Some(head) = Head::read(input, MOST_TO_WORKER, space)? else {
            return Ok(None);
        };
        let body = space.as_slice();
        let heard = match head.kind {
            SETTINGS => {
                let [sensitivity, threshold]: [u8; 2] = body.try_into().map_err(|_| broken())?;
                Self::Settings(Settings {
                    sensitivity,
                    threshold,
                })
            }
            CONFIG => Self::Config(read_config(body)?),
            FRAME => {
                let (at, payload) = split(body)?;
                Self::Frame {
                    at: UtcMicros::new(i64::from_be_bytes(at)).map_err(|_| broken())?,
                    is_key: head.flags & KEY != 0,
                    compare: head.flags & COMPARE != 0,
                    payload,
                }
            }
            FORGET => Self::Forget,
            CLOSE => Self::Close,
            _ => return Err(broken()),
        };
        Ok(Some((head.stream, heard)))
    }
}

/// What the worker says.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "the cells make it large; one at a time lives, on the stack, and a box would cost an allocation per picture"
)]
pub enum Told {
    /// The first message: whether it can decode, or why not.
    Hello(Result<(), ApiError>),
    /// It begins with a frame of this stream: when it dies now, this one did it.
    Busy(u32),
    /// It is through with that frame.
    Done(u32),
    /// What the picture shows that came with the frame of this time, or a little before it.
    Seen(u32, UtcMicros, Seen),
    /// This stream cannot be decoded, and why. A later picture of it takes that back.
    Refused(u32, ApiError),
}

impl Told {
    pub fn write(&self, output: &mut dyn Write) -> io::Result<()> {
        match self {
            Self::Hello(can) => {
                let flags = if can.is_ok() { YES } else { 0 };
                let why = match can {
                    Ok(()) => Vec::new(),
                    Err(why) => serde_json::to_vec(why)?,
                };
                put(output, HELLO, flags, 0, &[&[FORM], &why])
            }
            Self::Busy(stream) => put(output, BUSY, 0, *stream, &[]),
            Self::Done(stream) => put(output, DONE, 0, *stream, &[]),
            Self::Seen(stream, at, seen) => {
                let flags = if seen.is_motion { YES } else { 0 };
                let at = at.get().to_be_bytes();
                put(
                    output,
                    SEEN,
                    flags,
                    *stream,
                    &[&at, &[seen.value], &seen.cells.0],
                )
            }
            Self::Refused(stream, why) => {
                put(output, REFUSED, 0, *stream, &[&serde_json::to_vec(why)?])
            }
        }
    }

    /// `None`: the worker ended.
    pub(crate) fn read(input: &mut dyn Read, space: &mut Vec<u8>) -> io::Result<Option<Self>> {
        let Some(head) = Head::read(input, MOST_FROM_WORKER, space)? else {
            return Ok(None);
        };
        let body = space.as_slice();
        let is_yes = head.flags & YES != 0;
        let told = match head.kind {
            HELLO => match body.split_first() {
                Some((&FORM, _)) if is_yes => Self::Hello(Ok(())),
                Some((&FORM, why)) => Self::Hello(Err(serde_json::from_slice(why)?)),
                _ => return Err(broken()),
            },
            BUSY => Self::Busy(head.stream),
            DONE => Self::Done(head.stream),
            SEEN => {
                let (at, rest) = split(body)?;
                let ([value], cells) = split(rest)?;
                let cells: [u8; CELL_BYTES] = cells.try_into().map_err(|_| broken())?;
                let seen = Seen {
                    value: value.min(100),
                    is_motion: is_yes,
                    cells: Cells(cells),
                };
                let at = UtcMicros::new(i64::from_be_bytes(at)).map_err(|_| broken())?;
                Self::Seen(head.stream, at, seen)
            }
            REFUSED => Self::Refused(head.stream, serde_json::from_slice(body)?),
            _ => return Err(broken()),
        };
        Ok(Some(told))
    }
}

struct Head {
    kind: u8,
    flags: u8,
    stream: u32,
}

impl Head {
    /// Reads the head, and what it announces into `space`.
    fn read(input: &mut dyn Read, most: usize, space: &mut Vec<u8>) -> io::Result<Option<Self>> {
        let mut head = [0; HEAD];
        if let Err(error) = input.read_exact(&mut head) {
            return match error.kind() {
                io::ErrorKind::UnexpectedEof => Ok(None),
                _ => Err(error),
            };
        }
        let [kind, flags, rest @ ..] = head;
        let (stream, length) = split(&rest)?;
        let length: [u8; 4] = length.try_into().map_err(|_| broken())?;
        let length = u32::from_be_bytes(length);
        let bytes = usize::try_from(length).map_err(|_| broken())?;
        if bytes > most {
            return Err(broken());
        }
        // The space grows with what arrives, not with what is announced.
        space.clear();
        if input.take(u64::from(length)).read_to_end(space)? < bytes {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(Some(Self {
            kind,
            flags,
            stream: u32::from_be_bytes(stream),
        }))
    }
}

fn put(
    output: &mut dyn Write,
    kind: u8,
    flags: u8,
    stream: u32,
    parts: &[&[u8]],
) -> io::Result<()> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let length = u32::try_from(length).map_err(|_| broken())?;
    let mut head = Vec::with_capacity(HEAD);
    head.extend([kind, flags]);
    head.extend(stream.to_be_bytes());
    head.extend(length.to_be_bytes());
    output.write_all(&head)?;
    parts.iter().try_for_each(|part| output.write_all(part))
}

fn split<const N: usize>(bytes: &[u8]) -> io::Result<([u8; N], &[u8])> {
    let (first, rest) = bytes.split_first_chunk().ok_or_else(broken)?;
    Ok((*first, rest))
}

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "a message of another form")
}

fn config_bytes(config: &StreamConfig) -> io::Result<Vec<u8>> {
    let Format::Picture(size) = config.format() else {
        return Err(broken());
    };
    let mut bytes = Vec::new();
    bytes.extend(size.width().to_be_bytes());
    bytes.extend(size.height().to_be_bytes());
    let name = config.codec().name().as_bytes();
    for part in std::iter::once(name).chain(config.parameter_sets().iter().map(Vec::as_slice)) {
        let length = u32::try_from(part.len()).map_err(|_| broken())?;
        bytes.extend(length.to_be_bytes());
        bytes.extend(part);
    }
    Ok(bytes)
}

fn read_config(bytes: &[u8]) -> io::Result<StreamConfig> {
    let (width, rest) = split(bytes)?;
    let (height, mut rest) = split(rest)?;
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let (length, behind) = split(rest)?;
        let length = usize::try_from(u32::from_be_bytes(length)).map_err(|_| broken())?;
        let (part, behind) = behind.split_at_checked(length).ok_or_else(broken)?;
        parts.push(part.to_vec());
        rest = behind;
    }
    let mut parts = parts.into_iter();
    let name = parts.next().ok_or_else(broken)?;
    let codec = Codec::from_name(&String::from_utf8_lossy(&name)).map_err(|_| broken())?;
    let size = PictureSize::new(u32::from_be_bytes(width), u32::from_be_bytes(height))
        .map_err(|_| broken())?;
    StreamConfig::new(codec, Format::Picture(size), parts.collect()).map_err(|_| broken())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{config, frame};

    fn written(order: &Order) -> Vec<u8> {
        let mut bytes = Vec::new();
        order.write(7, &mut bytes).unwrap();
        bytes
    }

    #[test]
    fn what_the_server_says_arrives_as_it_was() {
        let settings = Settings {
            sensitivity: 80,
            threshold: 20,
        };
        let frame = frame(3, true);
        let orders = [
            (Order::Settings(settings), Heard::Settings(settings)),
            (
                Order::Config(config(1)),
                Heard::Config((*config(1)).clone()),
            ),
            (
                Order::Frame {
                    frame: frame.clone(),
                    compare: true,
                },
                Heard::Frame {
                    at: frame.arrival(),
                    is_key: true,
                    compare: true,
                    payload: frame.payload(),
                },
            ),
            (Order::Forget, Heard::Forget),
            (Order::Close, Heard::Close),
        ];
        let mut space = Vec::new();
        for (order, expected) in orders {
            let bytes = written(&order);
            let heard = Heard::read(&mut bytes.as_slice(), &mut space).unwrap();
            assert_eq!(heard, Some((7, expected)));
        }
        assert_eq!(Heard::read(&mut [].as_slice(), &mut space).unwrap(), None);
    }

    #[test]
    fn what_the_worker_says_arrives_as_it_was() {
        let mut cells = Cells::NONE;
        cells.0[5] = 9;
        let seen = Seen {
            value: 62,
            is_motion: true,
            cells,
        };
        for told in [
            Told::Hello(Ok(())),
            Told::Hello(Err(ApiError::new("a.b", "No.").with("c", "d"))),
            Told::Busy(1),
            Told::Done(1),
            Told::Seen(9, UtcMicros::new(1_900_000_000_000_000).unwrap(), seen),
            Told::Refused(3, ApiError::new("a.b", "No.")),
        ] {
            let mut bytes = Vec::new();
            told.write(&mut bytes).unwrap();
            let read = Told::read(&mut bytes.as_slice(), &mut Vec::new());
            assert_eq!(read.unwrap(), Some(told));
        }
    }

    #[test]
    fn broken_messages_are_errors_and_no_panic() {
        let good = written(&Order::Config(config(1)));
        let mut space = Vec::new();
        for at in 0..good.len() {
            for value in [0, 1, 11, 0x7f, 0xff] {
                let mut bytes = good.clone();
                bytes[at] = value;
                let _ = Heard::read(&mut bytes.as_slice(), &mut space);
                let _ = Told::read(&mut bytes.as_slice(), &mut space);
            }
        }
        // 4 GB announced.
        let huge = [FRAME, 0, 0, 0, 0, 1, 255, 255, 255, 255];
        assert!(Heard::read(&mut huge.as_slice(), &mut space).is_err());
        assert!(space.capacity() < 1_000_000);
    }
}
