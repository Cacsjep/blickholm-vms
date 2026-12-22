//! A stream that is ready or runs, and who takes its frames.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use bh_media::{Frame, StreamConfig};

use super::call::{Answer, Call};
use crate::fault::{DriverError, Fault};

/// How the frames travel. The first two are encrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    /// RTSP over TLS.
    Tls,
    /// RTSP through HTTPS.
    Https,
    Tcp,
    Udp,
    /// RTSP through HTTP, not encrypted.
    Http,
}

impl fmt::Display for Transport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Tls => "TLS",
            Self::Https => "HTTPS",
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
            Self::Http => "HTTP",
        })
    }
}

/// Where the frames of a session go. Its methods return at once, whatever the receiver does.
pub trait Sink: Send + Sync {
    /// After a refusal the driver goes on with the next key frame.
    fn frame(&self, frame: Arc<Frame>) -> Take;

    /// The session is over, ready or running, for a reason of its own. It comes once and is the
    /// last call; `pause` and dropping the session do not cause it.
    fn ended(&self, reason: DriverError);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Take {
    Taken,
    Refused,
}

/// A stream of a device, ready to start. Dropping it ends it in the device too, as far as that
/// can be done without waiting.
pub trait Session: Send + Sync {
    /// Asks for a key frame at once, too.
    fn start<'a>(&'a mut self, call: Call<'a>) -> Answer<'a, Running>;

    /// Ready again after it, on the way `start_facts` then names.
    fn pause<'a>(&'a mut self, call: Call<'a>) -> Answer<'a, ()>;

    /// Asks for a key frame now. The answer is how it was asked, not that one came.
    fn key_frame<'a>(&'a mut self, call: Call<'a>) -> Answer<'a, KeyFrameWay>;

    fn start_facts(&self) -> StartFacts;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub transport: Transport,
    /// Why `transport` is not the one the session was prepared for, such as
    /// `Fault::StreamUdpBlocked`. It stays with each later start.
    pub changed: Option<Fault>,
    /// Codec and size as the device announced them. Each frame carries its own.
    pub config: Arc<StreamConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyFrameWay {
    /// ONVIF `SetSynchronizationPoint`.
    Onvif,
    /// An RTCP picture loss message.
    Rtcp,
    /// `Renew-Stream` in an RTSP `SET_PARAMETER`.
    RenewStream,
}

impl fmt::Display for KeyFrameWay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Onvif => "ONVIF",
            Self::Rtcp => "RTCP",
            Self::RenewStream => "Renew-Stream",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartFacts {
    pub way: StartWay,
    pub last: Option<Duration>,
    /// The median of the last 20 starts.
    pub usual: Option<Duration>,
}

/// What a start has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartWay {
    /// Only PLAY.
    Play,
    /// Only PLAY, but each pause sets the session up anew.
    Setup,
    /// Everything: the device keeps no ready session.
    Cold,
}

/// The measured times from "start" to the first frame that can be decoded.
#[derive(Debug, Clone, Default)]
pub struct StartTimes(VecDeque<Duration>);

impl StartTimes {
    const KEPT: usize = 20;

    pub fn add(&mut self, time: Duration) {
        if self.0.len() == Self::KEPT {
            self.0.pop_front();
        }
        self.0.push_back(time);
    }

    pub fn facts(&self, way: StartWay) -> StartFacts {
        let mut sorted: Vec<Duration> = self.0.iter().copied().collect();
        sorted.sort_unstable();
        StartFacts {
            way,
            last: self.0.back().copied(),
            usual: sorted.get(sorted.len() / 2).copied(),
        }
    }
}
