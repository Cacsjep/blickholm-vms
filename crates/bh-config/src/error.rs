//! Why settings could not be read, checked or written.

use std::fmt;
use std::io;
use std::path::PathBuf;

use bh_model::error::ModelError;

#[derive(Debug)]
pub enum ConfigError {
    Read {
        path: PathBuf,
        source: io::Error,
    },
    Write {
        path: PathBuf,
        source: io::Error,
    },
    TooLarge {
        path: PathBuf,
    },
    /// `what` never repeats a value of the wrong type, which could be the password.
    Parse {
        path: PathBuf,
        what: String,
    },
    /// A rule was broken by what `path` holds or was about to hold.
    InFile {
        path: PathBuf,
        problem: Box<ConfigError>,
    },
    ZeroPort {
        which: &'static str,
    },
    Empty {
        which: &'static str,
    },
    TooLong {
        which: &'static str,
    },
    Address(ModelError),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(
                f,
                "The settings file {} cannot be read: {source}. Check that the file and its \
                 permissions are in order.",
                path.display()
            ),
            Self::Write { path, source } => write!(
                f,
                "The settings file {} cannot be written: {source}. Check the permissions of its \
                 folder and the free space on the disk.",
                path.display()
            ),
            Self::TooLarge { path } => write!(
                f,
                "The settings file {} would be or is larger than 64 KiB, which no settings need. \
                 Remove what does not belong there.",
                path.display()
            ),
            Self::Parse { path, what } => write!(
                f,
                "The settings file {} cannot be understood: {what}. Correct the file.",
                path.display()
            ),
            Self::InFile { path, problem } => {
                write!(f, "In the settings file {}: {problem}", path.display())
            }
            Self::ZeroPort { which } => write!(
                f,
                "The {which} is 0: give a number from 1 to 65535 in the settings."
            ),
            Self::Empty { which } => write!(f, "The {which} is empty: fill it in."),
            Self::TooLong { which } => write!(
                f,
                "The {which} is too long: use no more than 255 characters."
            ),
            Self::Address(problem) => {
                write!(
                    f,
                    "The address of the management server is wrong. {problem}"
                )
            }
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } | Self::Write { source, .. } => Some(source),
            Self::InFile { problem, .. } => Some(problem.as_ref()),
            Self::Address(problem) => Some(problem),
            _ => None,
        }
    }
}
