//! Why a service did not run, or how it failed.

use std::{fmt, io};

/// Its `Display` is for the reader: what happened and what to do.
#[derive(Debug)]
pub enum ServiceError {
    /// `Mode::Service` in a program the Windows service manager did not start. Holds the name of
    /// the service.
    NotUnderServiceManager(&'static str),
    /// The Windows service manager refused something; the text is its reason.
    ServiceManager(String),
    /// The async runtime could not be made.
    Runtime(io::Error),
    /// Ctrl+C and the stop of the system cannot be received.
    Signals(io::Error),
    /// The service returned this sentence as its error.
    Failed(String),
    /// The service panicked with this message.
    Panicked(String),
    /// The service did not return in time after it was told to stop.
    StopTimeout,
}

impl ServiceError {
    /// Whether the service had been started. If so, the error is in the log already.
    pub(crate) fn is_after_start(&self) -> bool {
        match self {
            Self::Failed(_) | Self::Panicked(_) | Self::StopTimeout => true,
            Self::NotUnderServiceManager(_)
            | Self::ServiceManager(_)
            | Self::Runtime(_)
            | Self::Signals(_) => false,
        }
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUnderServiceManager(name) => write!(
                f,
                "The option --service is only for the Windows service manager: leave it out to \
                 run the program in this console, or type \"sc start {name}\" as administrator to \
                 start the installed service."
            ),
            Self::ServiceManager(why) => write!(
                f,
                "The Windows service manager did not accept the service ({why}): start it again, \
                 and install it again if that does not help."
            ),
            Self::Runtime(why) => write!(
                f,
                "The service could not start its threads ({why}): check the free memory of this \
                 computer and start it again."
            ),
            Self::Signals(why) => write!(
                f,
                "The service could not start because it cannot receive the signal to stop \
                 ({why}): start it again."
            ),
            Self::Failed(why) => write!(f, "The service ended with an error: {why}"),
            Self::Panicked(why) => write!(
                f,
                "The service ended because of a fault in the program ({why}): please report it \
                 with the log file."
            ),
            Self::StopTimeout => write!(
                f,
                "The service did not finish its work in time after it was told to stop and was \
                 ended: look in the log for what it was doing."
            ),
        }
    }
}

impl std::error::Error for ServiceError {}

#[cfg(test)]
mod tests {
    use super::ServiceError;

    #[test]
    fn the_wrong_start_says_what_to_type() {
        let text = ServiceError::NotUnderServiceManager("BlickholmManagement").to_string();
        assert!(text.contains("--service"), "{text}");
        assert!(text.contains("sc start BlickholmManagement"), "{text}");
    }

    #[test]
    fn the_sentence_of_the_service_is_kept() {
        let text = ServiceError::Failed("Port 8443 is in use.".to_owned()).to_string();
        assert!(text.ends_with("Port 8443 is in use."), "{text}");
    }
}
