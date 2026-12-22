//! What a change of the settings means, and how a refused one is answered.

use bh_config::{ConfigError, Settings};
use bh_http::Response;

/// What came of [`crate::Node::change_settings`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The settings as they are now, in the file and in the node.
    pub settings: Settings,
    /// Whether a part of them only counts after a restart.
    pub restart_needed: bool,
}

/// Only the port is taken once, at the start. Who uses the database or the management server
/// reads the settings again and connects anew.
pub(crate) fn needs_restart(port_in_use: u16, settings: &Settings) -> bool {
    settings.port != port_in_use
}

/// The answer to somebody whose settings were not taken: 400 when a value is wrong, 500 when the
/// file could not be written.
pub fn settings_refused(problem: &ConfigError) -> Response {
    Response::from_error(status(problem), problem.api_error())
}

fn status(problem: &ConfigError) -> u16 {
    match problem {
        ConfigError::Read { .. } | ConfigError::Write { .. } => 500,
        ConfigError::InFile { problem, .. } => status(problem),
        _ => 400,
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;

    use bh_model::service::ServiceKind;

    use super::*;

    #[test]
    fn only_another_port_needs_a_restart() {
        let mut settings = Settings::defaults(ServiceKind::Management);
        let port = settings.port;
        settings.database = Some(bh_config::Database::default());
        settings.management = Some(bh_config::Management::default());
        assert!(!needs_restart(port, &settings));
        settings.port = 7500;
        assert!(needs_restart(port, &settings));
    }

    #[test]
    fn a_wrong_value_is_400_and_a_broken_disk_is_500() {
        let path = PathBuf::from("settings.json");
        let value = ConfigError::Empty { which: "x" };
        assert_eq!(settings_refused(&value).status(), 400);
        let write = ConfigError::Write {
            path: path.clone(),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        };
        let inside = ConfigError::InFile {
            path,
            problem: Box::new(write),
        };
        assert_eq!(settings_refused(&inside).status(), 500);
    }
}
