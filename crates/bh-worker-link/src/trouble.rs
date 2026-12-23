//! Why no pictures are looked at, for the reader. What the worker says itself goes on as it is.

use std::fmt;

use bh_model::error::ApiError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// The worker does not start.
    NoWorker { path: String, reason: String },
    /// It has no libraries to decode with.
    NoLibraries(ApiError),
    /// It ended by itself.
    Ended { reason: String },
    /// It does not answer any more.
    Silent,
    /// It cannot decode this stream.
    Refused { stream: String, why: ApiError },
    /// It ended twice while it decoded this stream.
    Aside { stream: String },
}

impl Trouble {
    pub fn code(&self) -> &str {
        match self {
            Self::NoWorker { .. } => "motion.no_worker",
            Self::NoLibraries(why) | Self::Refused { why, .. } => &why.code,
            Self::Ended { .. } => "motion.worker_ended",
            Self::Silent => "motion.worker_silent",
            Self::Aside { .. } => "motion.stream_aside",
        }
    }

    pub fn api_error(&self) -> ApiError {
        let answer = ApiError::new(self.code(), self.to_string());
        match self {
            Self::NoWorker { path, reason } => answer
                .with("path", path.clone())
                .with("reason", reason.clone()),
            Self::NoLibraries(why) => why.clone(),
            Self::Ended { reason } => answer.with("reason", reason.clone()),
            Self::Silent => answer,
            Self::Refused { stream, why } => why.clone().with("stream", stream.clone()),
            Self::Aside { stream } => answer.with("stream", stream.clone()),
        }
    }

    /// Seconds until the next worker is started, after so many that did not last.
    pub fn pause(&self, failures: u32) -> u32 {
        match (self, failures) {
            // Only a person heals it.
            (Self::NoWorker { .. } | Self::NoLibraries(_), _) => 300,
            (_, 0) => 1,
            (_, 1) => 2,
            (_, 2) => 5,
            (_, 3) => 15,
            _ => 60,
        }
    }
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoWorker { path, reason } => write!(
                f,
                "The program that looks at the pictures does not start ({path}: {reason}): \
                 install the recording server again."
            ),
            Self::NoLibraries(why) => f.write_str(&why.error),
            Self::Ended { reason } => write!(
                f,
                "The program that looks at the pictures ended by itself ({reason}). It is started \
                 again; when that repeats, look into the log of the recording server."
            ),
            Self::Silent => f.write_str(
                "The program that looks at the pictures did not answer any more and is started \
                 again. When that repeats, the computer has too much to do: look at its load.",
            ),
            Self::Refused { why, .. } => f.write_str(&why.error),
            Self::Aside { stream } => write!(
                f,
                "The stream {stream} ended the program that looks at the pictures twice, so it is \
                 not decoded any more: change its codec or its size in the camera, or restart the \
                 recording server to try it again."
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use bh_model::error::is_code;

    use super::*;

    #[test]
    fn every_trouble_has_a_code_and_a_sentence() {
        let text = || "x".to_owned();
        for trouble in [
            Trouble::NoWorker {
                path: text(),
                reason: text(),
            },
            Trouble::NoLibraries(ApiError::new("a.b", "No.")),
            Trouble::Ended { reason: text() },
            Trouble::Silent,
            Trouble::Refused {
                stream: text(),
                why: ApiError::new("a.b", "No."),
            },
            Trouble::Aside { stream: text() },
        ] {
            let answer = trouble.api_error();
            assert!(is_code(&answer.code), "{}", answer.code);
            assert!(answer.error.ends_with('.') && !answer.error.contains("  "));
            assert!(trouble.pause(0) <= trouble.pause(9));
        }
    }
}
