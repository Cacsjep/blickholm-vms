//! Which stream of which camera, with which login, and how long to wait.

use std::time::Duration;

use bh_driver::{At, CONNECT_LIMIT, DriverError, Fault, Login, STEP_LIMIT, SignIn, Step};
use bh_rtsp_wire::url::RtspUrl;

use crate::transport::Transport;

/// How long each wait may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Finding the name and opening the connection.
    pub connect: Duration,
    /// Each answer of the camera.
    pub answer: Duration,
    /// A running stream that sends nothing for so long is over.
    pub silence: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connect: CONNECT_LIMIT,
            answer: STEP_LIMIT,
            silence: STEP_LIMIT,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Target {
    pub url: RtspUrl,
    pub login: Option<Login>,
    /// The way this device was signed in to before. When it is stronger than what the camera
    /// offers now, the password is not sent: the error is `Fault::AuthWeaker`.
    pub before: Option<SignIn>,
    pub transport: Transport,
    pub limits: Limits,
    /// Every error names this place.
    pub at: At,
    /// What errors call the stream.
    pub stream: String,
}

impl Target {
    /// A failed sign-in is named so, in whatever step the camera asked for it.
    pub(crate) fn error(&self, fault: Fault, step: Step) -> DriverError {
        let step = if fault.code().starts_with("driver.auth.") {
            Step::SignIn
        } else {
            step
        };
        DriverError::new(fault, step, &self.at)
    }
}
