//! The name of a local channel, which is all that callers see of the difference between the
//! systems.

use std::fmt;
use std::path::{Path, PathBuf};

#[cfg(unix)]
pub(crate) use crate::unix as system;
#[cfg(windows)]
pub(crate) use crate::win as system;

/// Where a service listens for programs on the same computer: a named pipe on Windows, a Unix
/// socket on Linux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalName(PathBuf);

impl LocalName {
    /// The channel of an installed service, such as `management`:
    /// `\\.\pipe\blickholm-vms-management` or `/run/blickholm-vms/management.sock`.
    ///
    /// In a debug build `BH_DEBUG_CHANNEL` adds a suffix. A value that is refused ends the process:
    /// with the usual name it would reach the system it was meant to stay apart from.
    pub fn for_service(service: &str) -> Self {
        #[cfg(debug_assertions)]
        let service = &debug_service(service, std::env::var_os(DEBUG_CHANNEL).as_deref())
            .unwrap_or_else(|why| {
                bh_log::error!("{why}");
                bh_log::flush();
                std::process::exit(64)
            });
        Self(system::path_for(service))
    }

    /// A channel at a path of your own, for tests and a program run by hand. On Windows it must
    /// start with `\\.\pipe\`.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(debug_assertions)]
const DEBUG_CHANNEL: &str = "BH_DEBUG_CHANNEL";

/// The service with the suffix that `BH_DEBUG_CHANNEL` holds, or why that value is refused. Only
/// debug builds have it.
#[cfg(debug_assertions)]
fn debug_service(service: &str, variable: Option<&std::ffi::OsStr>) -> Result<String, String> {
    let Some(value) = variable else {
        return Ok(service.to_owned());
    };
    let allowed = |byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-');
    match value.to_str() {
        Some(suffix) if (1..=32).contains(&suffix.len()) && suffix.bytes().all(allowed) => {
            Ok(format!("{service}-{suffix}"))
        }
        _ => Err(format!(
            "{DEBUG_CHANNEL} is {value:?}, which cannot be part of the name of the local channel. \
             Give 1 to 32 characters of a-z, 0-9 and -, or remove the variable."
        )),
    }
}

impl fmt::Display for LocalName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0.display(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_has_the_name_the_installer_knows() {
        let expected = if cfg!(windows) {
            r"\\.\pipe\blickholm-vms-management"
        } else {
            "/run/blickholm-vms/management.sock"
        };
        // Not through `for_service`, which reads the variables of whoever runs the tests.
        assert_eq!(system::path_for("management"), Path::new(expected));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_debug_build_can_have_a_channel_of_its_own() {
        let name = |variable: Option<&str>| {
            debug_service("management", variable.map(AsRef::as_ref))
                .map(|service| LocalName(system::path_for(&service)).to_string())
        };
        let expected = if cfg!(windows) {
            r"\\.\pipe\blickholm-vms-management-e2e-01"
        } else {
            "/run/blickholm-vms/management-e2e-01.sock"
        };
        assert_eq!(name(Some("e2e-01")).unwrap(), expected);
        assert_eq!(debug_service("management", None).unwrap(), "management");

        assert!(name(Some(&"a".repeat(32))).is_ok());
        let long = "a".repeat(33);
        for refused in ["", "E2E", "a b", "a_b", "../a", r"a\b", "ä", &long] {
            let why = name(Some(refused)).unwrap_err();
            assert!(why.contains("BH_DEBUG_CHANNEL"), "{why}");
        }
    }
}
