//! What is not as safe or as quick as it could be. A warning stops nothing; the device carries
//! it until its reason is gone.

use bh_model::error::ApiError;

use super::answer;
use super::value::{Shown, Values};
use crate::contract::call::At;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// Basic sign-in without encryption.
    OpenPassword {
        user: String,
    },
    OpenControl {
        reason: String,
    },
    OpenVideo {
        reason: String,
    },
    /// More than 4 s from one to the next.
    KeyFramesFar {
        stream: String,
        seconds: u32,
    },
}

impl Warning {
    pub fn code(&self) -> &'static str {
        match self {
            Self::OpenPassword { .. } => "driver.open.password",
            Self::OpenControl { .. } => "driver.open.control",
            Self::OpenVideo { .. } => "driver.open.video",
            Self::KeyFramesFar { .. } => "driver.stream.key_frames_far",
        }
    }

    pub(super) fn template(&self) -> &'static str {
        match self {
            Self::OpenPassword { .. } => {
                "The password of {user} goes to the device unprotected: anybody in the network \
                 can read it. Switch on HTTPS or digest there."
            }
            Self::OpenControl { .. } => {
                "Settings and commands are not encrypted, because {reason}. Switch on HTTPS there."
            }
            Self::OpenVideo { .. } => "The video is not encrypted, because {reason}.",
            Self::KeyFramesFar { .. } => {
                "Key frames of {stream} are {seconds} s apart, so jumps and starts take longer. \
                 Set 1 s, or turn off the dynamic distance."
            }
        }
    }

    pub(super) fn values(&self) -> Values {
        match self {
            Self::OpenPassword { user } => vec![("user", user.shown())],
            Self::OpenControl { reason } | Self::OpenVideo { reason } => {
                vec![("reason", reason.shown())]
            }
            Self::KeyFramesFar { stream, seconds } => {
                vec![("stream", stream.shown()), ("seconds", seconds.shown())]
            }
        }
    }

    /// Code, values and sentence, as an interface sends them.
    pub fn api_error(&self, at: &At) -> ApiError {
        answer(self.code(), self.template(), self.values(), None, at)
    }
}
