//! Where a service keeps its files.

use std::path::{Path, PathBuf};

use bh_model::service::ServiceKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub settings_file: PathBuf,
    pub certificate_folder: PathBuf,
    pub log_folder: PathBuf,
    pub data_folder: PathBuf,
}

/// The places of a service on this computer. `BH_DATA_DIR` moves all of them into one folder, for
/// running by hand and for tests.
pub fn places(kind: ServiceKind) -> Places {
    // Set but empty means not set: otherwise the files would land in the current folder.
    let root = std::env::var_os("BH_DATA_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    places_in(kind, root.as_deref(), system::places)
}

fn places_in(kind: ServiceKind, root: Option<&Path>, installed: fn(&str) -> Places) -> Places {
    let service = short_name(kind);
    match root {
        Some(root) => all_under(&root.join(service)),
        None => installed(service),
    }
}

fn short_name(kind: ServiceKind) -> &'static str {
    match kind {
        ServiceKind::Management => "management",
        ServiceKind::Recording => "recording",
    }
}

/// The layout in which everything of a service lies in one folder.
fn all_under(folder: &Path) -> Places {
    Places {
        settings_file: folder.join("settings.json"),
        certificate_folder: folder.join("certificate"),
        log_folder: folder.join("log"),
        data_folder: folder.join("data"),
    }
}

#[cfg(windows)]
mod system {
    use std::path::PathBuf;

    use super::{Places, all_under};

    pub(super) fn places(service: &str) -> Places {
        // Windows sets the variable for every process; the fallback is its usual value.
        let base = std::env::var_os("ProgramData")
            .filter(|value| !value.is_empty())
            .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from);
        all_under(&base.join("Blickholm VMS").join(service))
    }
}

#[cfg(not(windows))]
mod system {
    use std::path::Path;

    use super::Places;

    pub(super) fn places(service: &str) -> Places {
        let state = Path::new("/var/lib/blickholm-vms").join(service);
        Places {
            settings_file: Path::new("/etc/blickholm-vms")
                .join(service)
                .join("settings.json"),
            certificate_folder: state.join("certificate"),
            log_folder: Path::new("/var/log/blickholm-vms").join(service),
            data_folder: state.join("data"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [(ServiceKind, &str); 2] = [
        (ServiceKind::Management, "management"),
        (ServiceKind::Recording, "recording"),
    ];

    #[test]
    fn with_a_root_everything_lies_under_it() {
        for (kind, service) in KINDS {
            let found = places_in(kind, Some(Path::new("base")), system::places);
            let folder = Path::new("base").join(service);
            assert_eq!(found.settings_file, folder.join("settings.json"));
            assert_eq!(found.certificate_folder, folder.join("certificate"));
            assert_eq!(found.log_folder, folder.join("log"));
            assert_eq!(found.data_folder, folder.join("data"));
        }
    }

    #[test]
    #[cfg(windows)]
    fn without_a_root_windows_uses_program_data() {
        for (kind, service) in KINDS {
            let found = places_in(kind, None, system::places);
            let folder = found.settings_file.parent().unwrap();
            assert!(folder.ends_with(Path::new("Blickholm VMS").join(service)));
            assert_eq!(found, all_under(folder));
        }
    }

    #[test]
    #[cfg(not(windows))]
    fn without_a_root_linux_uses_the_system_folders() {
        for (kind, service) in KINDS {
            let found = places_in(kind, None, system::places);
            let at = |text: String| PathBuf::from(text);
            assert_eq!(
                found,
                Places {
                    settings_file: at(format!("/etc/blickholm-vms/{service}/settings.json")),
                    certificate_folder: at(format!("/var/lib/blickholm-vms/{service}/certificate")),
                    log_folder: at(format!("/var/log/blickholm-vms/{service}")),
                    data_folder: at(format!("/var/lib/blickholm-vms/{service}/data")),
                }
            );
        }
    }
}
