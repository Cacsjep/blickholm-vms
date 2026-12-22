//! Why settings could not be read, checked or written.

use std::fmt;
use std::io;
use std::path::PathBuf;

use bh_model::error::{ApiError, ModelError};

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
    RoleOnManagement,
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
            Self::RoleOnManagement => {
                f.write_str("A management server has no role: take \"role\" out of its settings.")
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

impl ConfigError {
    /// The code a page looks its text up by. `InFile` has the code of the problem in it.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Read { .. } => "settings.unreadable",
            Self::Write { .. } => "settings.unwritable",
            Self::TooLarge { .. } => "settings.too_large",
            Self::Parse { .. } => "settings.not_understood",
            Self::InFile { problem, .. } => problem.code(),
            Self::ZeroPort { .. } => "settings.port_zero",
            Self::Empty { .. } => "settings.empty_value",
            Self::TooLong { .. } => "settings.value_too_long",
            Self::Address(_) => "settings.bad_management_address",
            Self::RoleOnManagement => "settings.role_on_management",
        }
    }

    /// Code, values and sentence together, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        let mut answer = ApiError::new(self.code(), self.to_string());
        match self {
            Self::Read { path, source } | Self::Write { path, source } => answer
                .with("path", path.display().to_string())
                .with("reason", source.to_string()),
            Self::TooLarge { path } => answer.with("path", path.display().to_string()),
            Self::Parse { path, what } => answer
                .with("path", path.display().to_string())
                .with("reason", what),
            Self::InFile { path, problem } => {
                answer.values = problem.api_error().values;
                answer.with("path", path.display().to_string())
            }
            Self::ZeroPort { which } | Self::Empty { which } | Self::TooLong { which } => {
                answer.with("which", *which)
            }
            // `cause` is the code of the broken rule, so that a page can say that part too.
            Self::Address(problem) => {
                answer.values = problem.api_error().values;
                answer.with("cause", problem.code())
            }
            Self::RoleOnManagement => answer,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use bh_model::error::is_code;

    use super::*;

    fn path() -> PathBuf {
        PathBuf::from("settings.json")
    }

    fn address() -> ConfigError {
        ConfigError::Address(ModelError::BadPort {
            given: "vms.example:0".to_owned(),
        })
    }

    #[test]
    fn every_error_has_a_code_of_its_own() {
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        let every = [
            ConfigError::Read {
                path: path(),
                source: denied(),
            },
            ConfigError::Write {
                path: path(),
                source: denied(),
            },
            ConfigError::TooLarge { path: path() },
            ConfigError::Parse {
                path: path(),
                what: "line 1".to_owned(),
            },
            ConfigError::ZeroPort { which: "port" },
            ConfigError::Empty { which: "port" },
            ConfigError::TooLong { which: "port" },
            address(),
            ConfigError::RoleOnManagement,
        ];
        let codes: BTreeSet<&str> = every.iter().map(ConfigError::code).collect();
        assert_eq!(codes.len(), every.len());
        for code in codes {
            assert!(is_code(code), "{code}");
        }
    }

    #[test]
    fn api_error_keeps_the_cause_in_a_file() {
        let error = ConfigError::InFile {
            path: path(),
            problem: Box::new(address()),
        };
        let answer = error.api_error();
        assert_eq!(answer.code, "settings.bad_management_address");
        assert_eq!(answer.values["path"], "settings.json");
        assert_eq!(answer.values["given"], "vms.example:0");
        assert_eq!(answer.values["cause"], "address.invalid_port");
        assert_eq!(answer.error, error.to_string());
    }
}
