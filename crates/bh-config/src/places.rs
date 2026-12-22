//! Where a service keeps its files.

use std::path::{Path, PathBuf};

use bh_model::service::ServiceKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub settings_file: PathBuf,
    pub certificate_folder: PathBuf,
    pub log_folder: PathBuf,
    pub data_folder: PathBuf,
    /// The files of the page. They belong to the program and not to the service's data.
    pub web_folder: PathBuf,
}

/// The places of a service on this computer. `BH_DATA_DIR` moves all of them into one folder, for
/// running by hand and for tests; the page has `BH_WEB_DIR` of its own.
pub fn places(kind: ServiceKind) -> Places {
    let program = std::env::current_exe().unwrap_or_default();
    let web = web_in(
        folder_from("BH_WEB_DIR"),
        program.parent().unwrap_or(Path::new("")),
        cfg!(debug_assertions),
        Path::is_dir,
    );
    places_in(
        kind,
        folder_from("BH_DATA_DIR").as_deref(),
        system::places,
        web,
    )
}

/// Set but empty means not set: otherwise the files would land in the current folder.
fn folder_from(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn places_in(
    kind: ServiceKind,
    root: Option<&Path>,
    installed: fn(&str, PathBuf) -> Places,
    web: PathBuf,
) -> Places {
    let service = short_name(kind);
    match root {
        Some(root) => all_under(&root.join(service), web),
        None => installed(service, web),
    }
}

/// The folder `web` beside the program. A program run from the build folder has none there and
/// takes the one of the repository, so an edit of the page needs no build.
fn web_in(
    given: Option<PathBuf>,
    beside: &Path,
    debug: bool,
    is_there: fn(&Path) -> bool,
) -> PathBuf {
    if let Some(given) = given {
        return given;
    }
    let web = beside.join("web");
    if debug && !is_there(&web) {
        return beside.join("..").join("..").join("web");
    }
    web
}

fn short_name(kind: ServiceKind) -> &'static str {
    match kind {
        ServiceKind::Management => "management",
        ServiceKind::Recording => "recording",
    }
}

/// The layout in which everything of a service but the page lies in one folder.
fn all_under(folder: &Path, web: PathBuf) -> Places {
    Places {
        settings_file: folder.join("settings.json"),
        certificate_folder: folder.join("certificate"),
        log_folder: folder.join("log"),
        data_folder: folder.join("data"),
        web_folder: web,
    }
}

#[cfg(windows)]
mod system {
    use std::path::PathBuf;

    use super::{Places, all_under};

    pub(super) fn places(service: &str, web: PathBuf) -> Places {
        // Windows sets the variable for every process; the fallback is its usual value.
        let base = std::env::var_os("ProgramData")
            .filter(|value| !value.is_empty())
            .map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from);
        all_under(&base.join("Blickholm VMS").join(service), web)
    }
}

#[cfg(not(windows))]
mod system {
    use std::path::{Path, PathBuf};

    use super::Places;

    pub(super) fn places(service: &str, web: PathBuf) -> Places {
        let state = Path::new("/var/lib/blickholm-vms").join(service);
        Places {
            settings_file: Path::new("/etc/blickholm-vms")
                .join(service)
                .join("settings.json"),
            certificate_folder: state.join("certificate"),
            log_folder: Path::new("/var/log/blickholm-vms").join(service),
            data_folder: state.join("data"),
            web_folder: web,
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

    fn web() -> PathBuf {
        PathBuf::from("the page")
    }

    #[test]
    fn the_page_lies_beside_the_program() {
        let beside = Path::new("programs");
        let there: fn(&Path) -> bool = |_| true;
        let missing: fn(&Path) -> bool = |_| false;
        for (debug, is_there) in [(false, there), (false, missing), (true, there)] {
            let found = web_in(None, beside, debug, is_there);
            assert_eq!(found, beside.join("web"), "{debug}");
        }
        let found = web_in(None, beside, true, missing);
        assert_eq!(found, beside.join("..").join("..").join("web"));
        let found = web_in(Some(web()), beside, true, there);
        assert_eq!(found, web());
    }

    #[test]
    fn with_a_root_everything_lies_under_it() {
        for (kind, service) in KINDS {
            let found = places_in(kind, Some(Path::new("base")), system::places, web());
            let folder = Path::new("base").join(service);
            assert_eq!(found.settings_file, folder.join("settings.json"));
            assert_eq!(found.certificate_folder, folder.join("certificate"));
            assert_eq!(found.log_folder, folder.join("log"));
            assert_eq!(found.data_folder, folder.join("data"));
            assert_eq!(found.web_folder, web());
        }
    }

    #[test]
    #[cfg(windows)]
    fn without_a_root_windows_uses_program_data() {
        for (kind, service) in KINDS {
            let found = places_in(kind, None, system::places, web());
            let folder = found.settings_file.parent().unwrap();
            assert!(folder.ends_with(Path::new("Blickholm VMS").join(service)));
            assert_eq!(found, all_under(folder, web()));
        }
    }

    #[test]
    #[cfg(not(windows))]
    fn without_a_root_linux_uses_the_system_folders() {
        for (kind, service) in KINDS {
            let found = places_in(kind, None, system::places, web());
            let at = |text: String| PathBuf::from(text);
            assert_eq!(
                found,
                Places {
                    settings_file: at(format!("/etc/blickholm-vms/{service}/settings.json")),
                    certificate_folder: at(format!("/var/lib/blickholm-vms/{service}/certificate")),
                    log_folder: at(format!("/var/log/blickholm-vms/{service}")),
                    data_folder: at(format!("/var/lib/blickholm-vms/{service}/data")),
                    web_folder: web(),
                }
            );
        }
    }
}
