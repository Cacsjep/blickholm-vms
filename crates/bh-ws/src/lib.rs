//! What WebSocket (RFC 6455) is without a connection: frames as bytes, whole messages out of
//! received bytes with every rule checked, close codes and limits. Pure values: it may use the
//! standard library only. `bh-http` runs the connections and shows what a program needs of this.

mod base64;
mod decode;
mod frame;

use std::fmt;
use std::time::Duration;

pub use base64::{base64, is_key};
pub use decode::{Decoder, Event, Violation};
pub use frame::{Head, Op, Role, close_payload, mask};

/// The codes a connection is closed with. A program may also use its own, from 4000 to 4999.
pub mod code {
    /// The work is done.
    pub const NORMAL: u16 = 1000;
    /// The service stops, or the page is left.
    pub const GOING_AWAY: u16 = 1001;
    /// The other side broke a rule of the protocol.
    pub const PROTOCOL: u16 = 1002;
    /// Never sent: the other side closed without a code.
    pub const NONE: u16 = 1005;
    /// Never sent: the connection ended without a close.
    pub const BROKEN: u16 = 1006;
    /// A text was not UTF-8.
    pub const BAD_TEXT: u16 = 1007;
    /// A message was larger than the limit.
    pub const TOO_LARGE: u16 = 1009;
    /// The service failed.
    pub const FAILED: u16 = 1011;
}

/// What is sent and received. A message arrives whole, however it was cut on the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Text, such as JSON.
    Text(String),
    /// Bytes, such as a frame of video.
    Binary(Vec<u8>),
}

impl Message {
    /// How many bytes it carries.
    pub fn size(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Binary(data) => data.len(),
        }
    }
}

/// The limits of one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest message that is received, in bytes. A larger one closes the connection with
    /// [`code::TOO_LARGE`]. At first 1 MiB: whoever receives video needs more.
    pub message: usize,
    /// How many bytes may wait to be sent, at first 8 MiB. A message that is larger than this
    /// goes when nothing else waits.
    pub queue: usize,
    /// After this long without a sign of the other side it is asked for one (a ping), and after
    /// three times as long the connection is given up. At first 20 s.
    pub idle: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            message: 1024 * 1024,
            queue: 8 * 1024 * 1024,
            idle: Duration::from_secs(20),
        }
    }
}

/// Who ended a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosedBy {
    /// This side: the program closed it, or the other side broke a rule.
    Us,
    /// The other side said goodbye.
    Them,
    /// Nobody: it broke, or the other side went silent.
    Nobody,
}

/// Why a connection ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closed {
    /// One of [`code`], or a code of the program at the other end.
    pub code: u16,
    /// What was said with it, often nothing. Text from outside when the other side closed.
    pub reason: String,
    /// Who ended it.
    pub by: ClosedBy,
}

impl Closed {
    /// This side ends it.
    pub fn us(code: u16, reason: &str) -> Self {
        Self {
            code,
            reason: reason.to_owned(),
            by: ClosedBy::Us,
        }
    }

    /// It ended without a goodbye.
    pub fn broken(reason: impl Into<String>) -> Self {
        Self {
            code: code::BROKEN,
            reason: reason.into(),
            by: ClosedBy::Nobody,
        }
    }
}

impl fmt::Display for Closed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let who = match self.by {
            ClosedBy::Us => "this side closed the connection",
            ClosedBy::Them => "the other side closed the connection",
            ClosedBy::Nobody => "the connection broke",
        };
        write!(f, "{who} with code {}", self.code)?;
        if !self.reason.is_empty() {
            write!(f, ": {}", self.reason)?;
        }
        Ok(())
    }
}

impl std::error::Error for Closed {}
