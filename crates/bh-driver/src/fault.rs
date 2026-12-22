//! What can go wrong with a device: the full list, and the error that carries one of it.

#[macro_use]
mod table;
mod list;
#[cfg(test)]
mod tests;
mod value;
mod warning;

use std::fmt;

use bh_model::error::ApiError;

pub use list::Fault;
pub use warning::Warning;

use crate::contract::call::{At, Step};
use value::{Shown, Values, fill};

const MAX_DETAIL_CHARS: usize = 4096;

/// When the recording server tries again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Again {
    /// After 1, 2, 5, 10, then every 30 s, with a random part.
    Quick,
    /// Every 5 min.
    Slow,
    /// Only after a change, or when a person asks.
    No,
    /// `No` while adding. For a device that worked before: after 1, 10, then every 30 min,
    /// because faster tries may lock the account.
    Careful,
    /// Once, when the lock is over.
    AfterLock,
    /// At once; at the third time in 10 min the stream is no longer kept ready.
    AtOnceThenCold,
    WhenSessionFree,
    /// At once, with the next way of transport.
    NextTransport,
    /// A key frame is asked for, then `Quick`.
    KeyFrameThenQuick,
    /// Nothing ended, so nothing is tried.
    StaysConnected,
    QuickThenSlow,
}

/// A fault, where it happened, and what the device really answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverError(Box<Inner>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Inner {
    fault: Fault,
    step: Step,
    at: At,
    detail: String,
}

impl DriverError {
    pub fn new(fault: Fault, step: Step, at: &At) -> Self {
        Self(Box::new(Inner {
            fault,
            step,
            at: at.clone(),
            detail: String::new(),
        }))
    }

    /// The raw answer, for the log only. It is cut to 4096 characters and goes through
    /// `scrub`, which does not know every form of a login: the driver takes those out first.
    pub fn with_detail(mut self, raw: &str) -> Self {
        let start: String = raw.chars().take(MAX_DETAIL_CHARS).collect();
        self.0.detail = bh_log::scrub(&start);
        self
    }

    pub fn fault(&self) -> &Fault {
        &self.0.fault
    }

    pub fn step(&self) -> Step {
        self.0.step
    }

    pub fn detail(&self) -> &str {
        &self.0.detail
    }

    /// Code, values and sentence, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        let Inner {
            fault, step, at, ..
        } = &*self.0;
        answer(
            fault.code(),
            fault.template(),
            fault.values(),
            Some(*step),
            at,
        )
    }
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.api_error().error)
    }
}

impl std::error::Error for DriverError {}

/// Address, device and step always go along; what else is known of the place only when the
/// sentence names it.
fn answer(code: &str, template: &str, mut values: Values, step: Option<Step>, at: &At) -> ApiError {
    values.push(("address", at.address.shown()));
    values.push(("device", at.device.shown()));
    values.extend(step.map(|step| ("step", step.name().to_owned())));
    for (name, value) in [
        ("server", &at.server),
        ("driver", &at.driver),
        ("log", &at.log),
    ] {
        if template.contains(&format!("{{{name}}}")) {
            values.push((name, value.shown()));
        }
    }
    let sentence = fill(template, &values);
    values
        .into_iter()
        .fold(ApiError::new(code, sentence), |answer, (name, value)| {
            answer.with(name, value)
        })
}
