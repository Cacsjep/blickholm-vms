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
    pub fn for_service(service: &str) -> Self {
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
        assert_eq!(LocalName::for_service("management").to_string(), expected);
    }
}
