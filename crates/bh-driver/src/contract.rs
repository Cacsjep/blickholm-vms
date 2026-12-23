//! The two traits every driver has. What a device can do beyond them it hands out itself.

pub mod call;
pub mod connect;
pub mod describe;
pub mod discover;
pub mod optional;
pub mod session;
pub mod settings;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use call::{Answer, Call};
use connect::{Connected, Known, Probe, Target};
use describe::{Description, Health};
use discover::{About, Found, Search};
use optional::{Clock, Events, Outputs, Ptz, Recordings, Talk};
use session::{Session, Sink, Transport};
use settings::Settings;

/// One kind of device. It holds no device: the same driver serves all of them.
pub trait Driver: Send + Sync {
    fn about(&self) -> About;

    /// Hands over each device as soon as it is found, until the time limit of the call.
    /// A driver without `Function::Discovery` cannot search and answers `Fault::DiscoverBlocked`.
    fn discover<'a>(
        &'a self,
        call: Call<'a>,
        search: Search,
        found: &'a (dyn Fn(Found) + Send + Sync),
    ) -> Answer<'a, ()>;

    /// Whether a device of this driver answers. A login is tried at most once.
    fn probe<'a>(&'a self, call: Call<'a>, target: &'a Target) -> Answer<'a, Probe>;

    /// Signs in. The strongest way comes first, and the next one only when the device does not
    /// offer the one before, never because a password was refused.
    fn connect<'a>(
        &'a self,
        call: Call<'a>,
        target: &'a Target,
        known: &'a Known,
    ) -> Answer<'a, Connected>;
}

/// A device that is signed in to. The recording server makes one change at a time on it.
pub trait Device: Send + Sync {
    fn describe<'a>(&'a self, call: Call<'a>) -> Answer<'a, Description>;

    fn health<'a>(&'a self, call: Call<'a>) -> Answer<'a, Health>;

    /// Makes a stream ready: signed in and set up, kept alive, nothing sent. `transports` are
    /// tried in their order. What goes wrong with the session later goes to the sink.
    fn prepare<'a>(
        &'a self,
        call: Call<'a>,
        stream: &'a str,
        transports: &'a [Transport],
        sink: Arc<dyn Sink>,
    ) -> Answer<'a, Box<dyn Session>>;

    fn settings(&self) -> Option<&dyn Settings> {
        None
    }

    fn events(&self) -> Option<&dyn Events> {
        None
    }

    fn ptz(&self) -> Option<&dyn Ptz> {
        None
    }

    fn outputs(&self) -> Option<&dyn Outputs> {
        None
    }

    fn clock(&self) -> Option<&dyn Clock> {
        None
    }

    fn recordings(&self) -> Option<&dyn Recordings> {
        None
    }

    fn talk(&self) -> Option<&dyn Talk> {
        None
    }
}
