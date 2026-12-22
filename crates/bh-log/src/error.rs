//! What can go wrong when the log is set up.

use std::fmt;
use std::io;
use std::path::PathBuf;

#[derive(Debug)]
pub enum LogError {
    /// `init` was called a second time.
    AlreadyStarted,
    /// The folder for the log files could not be created.
    Folder { path: PathBuf, source: io::Error },
    /// The log file could not be opened.
    Open { path: PathBuf, source: io::Error },
    /// A level name that is none of the four.
    UnknownLevel(String),
}

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LogError::AlreadyStarted => f.write_str(
                "The log was already started, so call init only once when the program starts.",
            ),
            LogError::Folder { path, source } => write!(
                f,
                "The log folder {} could not be created ({source}), so check the path and its \
                 permissions.",
                path.display()
            ),
            LogError::Open { path, source } => write!(
                f,
                "The log file {} could not be opened ({source}), so check the permissions of \
                 the file and its folder.",
                path.display()
            ),
            LogError::UnknownLevel(name) => write!(
                f,
                "{name:?} is not a log level, so use error, warn, info or debug."
            ),
        }
    }
}

impl std::error::Error for LogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LogError::Folder { source, .. } | LogError::Open { source, .. } => Some(source),
            LogError::AlreadyStarted | LogError::UnknownLevel(_) => None,
        }
    }
}
