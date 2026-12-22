//! What goes with every question to a driver: about which device, how long it may take, and who
//! is told how far it is.

use std::fmt;
use std::pin::Pin;
use std::time::Duration;

use crate::fault::DriverError;

/// Dropping it cancels the call; a driver leaves no task behind.
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, DriverError>> + Send + 'a>>;

/// For opening the connection, and again for its encryption.
pub const CONNECT_LIMIT: Duration = Duration::from_secs(5);
/// For every other step, and for a running stream that is silent.
pub const STEP_LIMIT: Duration = Duration::from_secs(10);

/// How long to wait for the first key frame of a stream with this distance between them.
pub fn first_frame_limit(between_key_frames: Duration) -> Duration {
    between_key_frames.saturating_mul(2).max(STEP_LIMIT)
}

/// Where a call happens. Every error names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct At {
    /// The name of the recording server that asks.
    pub server: String,
    /// The id of the driver.
    pub driver: String,
    /// Host name or IP address of the device, without a login. The network while searching.
    pub address: String,
    /// The device's name, once it has one.
    pub device: Option<String>,
    /// Where the log of this server is found.
    pub log: String,
}

#[derive(Clone, Copy)]
pub struct Call<'a> {
    pub at: &'a At,
    /// For the whole call. The driver ends it with a `Timeout` fault that names the step.
    pub limit: Duration,
    pub report: &'a dyn Report,
}

/// Is told each step. It returns at once.
pub trait Report: Send + Sync {
    fn step(&self, step: Step, state: StepState);
}

/// The steps the page shows while a device is added or connected again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Find,
    Secure,
    Identify,
    SignIn,
    ReadDevice,
    ReadStreams,
    SetUp,
    FirstFrame,
    /// Everything after these: a running stream, a changed setting, an event.
    InUse,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Self::Find => "find",
            Self::Secure => "secure",
            Self::Identify => "identify",
            Self::SignIn => "sign_in",
            Self::ReadDevice => "read_device",
            Self::ReadStreams => "read_streams",
            Self::SetUp => "set_up",
            Self::FirstFrame => "first_frame",
            Self::InUse => "in_use",
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A step that failed is not reported here: the call ends with its error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepState {
    Running,
    /// What was found, by name, for the text of this step.
    Done(Vec<(&'static str, String)>),
    /// Done in a lesser way, and why, such as without a stream profile of our own.
    Notice(DriverError),
}
