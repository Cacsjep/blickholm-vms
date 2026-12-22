//! The driver for cameras that speak ONVIF: joins `bh-onvif` (what the camera is and does) with
//! `bh-rtsp` (its video) and fulfils the contract of `bh-driver`. Beside these it may use
//! `bh-media`, `bh-model`, `bh-log` and `tokio`.
//!
//! The services without a reader in `bh-onvif` are asked through its `Camera::call`: sound,
//! metadata, outputs, inputs, PTZ and the picture. Not there yet: video inside
//! HTTPS, talk (the session of `bh-rtsp` only receives) and the memory card.

mod carried;
mod choose;
mod clock;
mod connect;
mod describe;
mod device;
mod errors;
mod events;
mod image;
mod keys;
mod lasting;
mod own;
mod parts;
mod ptz;
mod range;
mod relays;
mod search;
mod session;
mod settings;
mod streams;
#[cfg(test)]
mod tests;
mod values;

use bh_driver::{About, Answer, Call, Connected, Driver, Found, Function, Known, Probe, Search};
use bh_driver::{Step, StepState, Target};

/// One for all ONVIF cameras; it holds nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct OnvifDriver;

impl Driver for OnvifDriver {
    fn about(&self) -> About {
        About {
            id: "onvif",
            name: "ONVIF",
            makers: &[],
            can: &[
                Function::Discovery,
                Function::Settings,
                Function::Profiles,
                Function::Events,
                Function::Ptz,
                Function::Outputs,
                Function::Clock,
                Function::Sound,
                Function::Metadata,
            ],
        }
    }

    fn discover<'a>(
        &'a self,
        call: Call<'a>,
        search: Search,
        found: &'a (dyn Fn(Found) + Send + Sync),
    ) -> Answer<'a, ()> {
        Box::pin(async move {
            call.report.step(Step::Find, StepState::Running);
            match search {
                Search::Network { own } => search::network(call, own, found).await?,
                Search::Range { first, last } => range::range(call, first, last, found).await?,
            }
            call.report.step(Step::Find, StepState::Done(Vec::new()));
            Ok(())
        })
    }

    fn probe<'a>(&'a self, call: Call<'a>, target: &'a Target) -> Answer<'a, Probe> {
        Box::pin(connect::probe(call, target))
    }

    fn connect<'a>(
        &'a self,
        call: Call<'a>,
        target: &'a Target,
        known: &'a Known,
    ) -> Answer<'a, Connected> {
        Box::pin(connect::connect(call, target, known))
    }
}
