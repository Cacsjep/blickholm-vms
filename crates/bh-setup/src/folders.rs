//! The folders of a service: made and protected, and taken away.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use bh_config::Places;
use bh_model::error::ApiError;

use crate::error::file_failed;
use crate::platform;
use crate::run::Report;

const TRIES: u32 = 10;
const BETWEEN_TRIES: Duration = Duration::from_millis(500);

/// Makes what is missing and sees to the permissions.
pub(crate) fn ensure(places: &Places, report: &mut Report) -> Result<(), ApiError> {
    let mut folders = tops(places);
    folders.extend([places.data_folder.clone(), places.log_folder.clone()]);
    let missing: Vec<PathBuf> = folders.iter().filter(|f| !f.is_dir()).cloned().collect();
    for folder in &missing {
        make(folder)?;
    }
    platform::protect(&folders, &missing)?;
    report.step("The folders are in place, for administrators and the service only.");
    Ok(())
}

/// Deletes everything the service has stored, and the folders above when nothing else is there.
pub(crate) fn remove(places: &Places) -> Result<(), ApiError> {
    for folder in tops(places) {
        remove_tree(&folder)?;
        if let Some(above) = folder.parent() {
            // It fails when the other service still has its data there, and that is right.
            let _ = fs::remove_dir(above);
        }
    }
    Ok(())
}

/// The folders that belong to the service alone and hold everything else of it.
fn tops(places: &Places) -> Vec<PathBuf> {
    let candidates = [
        places.settings_file.parent(),
        places.data_folder.parent(),
        Some(places.log_folder.as_path()),
    ];
    let mut tops: Vec<PathBuf> = Vec::new();
    for folder in candidates.into_iter().flatten() {
        if !tops.iter().any(|top| folder.starts_with(top)) {
            tops.push(folder.to_owned());
        }
    }
    tops
}

pub(crate) fn make(folder: &Path) -> Result<(), ApiError> {
    fs::create_dir_all(folder).map_err(|reason| file_failed(folder, "made", reason))
}

/// A folder that is not there is fine.
pub(crate) fn remove_tree(folder: &Path) -> Result<(), ApiError> {
    patiently(|| match fs::remove_dir_all(folder) {
        Err(reason) if reason.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    })
    .map_err(|reason| file_failed(folder, "deleted", reason))
}

/// Tries again for a few seconds: on Windows a program that has just ended, or one that looks for
/// viruses, holds files a little longer.
pub(crate) fn patiently(mut work: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 1..TRIES {
        if work().is_ok() {
            return Ok(());
        }
        thread::sleep(BETWEEN_TRIES);
    }
    work()
}

#[cfg(test)]
mod tests {
    use bh_node::testing::Folder;

    use super::*;

    #[test]
    fn a_folder_inside_another_is_not_named_twice() {
        let root = Path::new("root").join("management");
        let mut places = Places {
            settings_file: root.join("settings.json"),
            certificate_folder: root.join("certificate"),
            log_folder: root.join("log"),
            data_folder: root.join("data"),
            web_folder: PathBuf::from("web"),
        };
        assert_eq!(tops(&places), std::slice::from_ref(&root));
        places.log_folder = Path::new("logs").join("management");
        places.data_folder = Path::new("state").join("management").join("data");
        let (state, logs) = (Path::new("state"), Path::new("logs"));
        assert_eq!(
            tops(&places),
            [root, state.join("management"), logs.join("management")]
        );
    }

    #[test]
    fn removing_takes_the_service_and_leaves_the_other_one() {
        let folder = Folder::new();
        let base = folder.0.join("base");
        let of = |service: &str| {
            let root = base.join(service);
            Places {
                settings_file: root.join("settings.json"),
                certificate_folder: root.join("certificate"),
                log_folder: root.join("log"),
                data_folder: root.join("data"),
                web_folder: PathBuf::from("web"),
            }
        };
        for service in ["management", "recording"] {
            make(&of(service).data_folder).unwrap();
        }
        remove(&of("management")).unwrap();
        assert!(!base.join("management").exists());
        assert!(base.join("recording").join("data").exists());
        remove(&of("recording")).unwrap();
        assert!(!base.exists());
        // Nothing there is no error.
        remove(&of("recording")).unwrap();
    }
}
