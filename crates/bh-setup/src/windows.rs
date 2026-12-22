//! What is different on Windows: permissions are lists that `icacls` writes, and Postgres is
//! ours, with a service and a folder of its own.

mod postgres;

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use bh_model::error::ApiError;

use crate::child::Call;
use crate::error;

pub(crate) use postgres::{remove, start};

const PERMISSIONS_WITHIN: Duration = Duration::from_secs(120);

// Accounts by number: their names differ with the language of Windows.
const ADMINISTRATORS: &str = "*S-1-5-32-544";
const SYSTEM: &str = "S-1-5-18";
/// Every user, signed-in users, and everybody.
const OTHERS: [&str; 3] = ["*S-1-5-32-545", "*S-1-5-11", "*S-1-1-0"];

/// Full access for the administrators and for the account of the services, which is SYSTEM, and
/// none for others. What is made in the folders later takes that over. A folder that was there gets
/// it too: any user may have made it before us.
pub(crate) fn protect(folders: &[PathBuf], _: &[PathBuf]) -> Result<(), ApiError> {
    for folder in folders {
        allow_only(folder, &[])?;
    }
    Ok(())
}

/// A new file has the permissions of its folder, so there is nothing to do.
pub(crate) fn own(_: &Path) -> Result<(), ApiError> {
    Ok(())
}

/// Ends the program together with those it started: `initdb` works in a second process.
pub(crate) fn end(child: &mut Child) {
    let _ = Command::new(system_program("taskkill.exe"))
        .args(["/PID", &child.id().to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
}

/// By its whole path, so that no other program of that name is run with our rights.
fn system_program(name: &str) -> PathBuf {
    std::env::var_os("SystemRoot")
        .filter(|root| !root.is_empty())
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
        .join("System32")
        .join(name)
}

/// `more` are further rights in the form of `icacls`. Any user can make folders in ProgramData,
/// so the owner is set too: it could change the permissions back.
fn allow_only(folder: &Path, more: &[String]) -> Result<(), ApiError> {
    icacls(folder, &["/setowner".to_owned(), ADMINISTRATORS.to_owned()])?;
    let mut words = vec![
        "/inheritance:r".to_owned(),
        "/grant:r".to_owned(),
        format!("{ADMINISTRATORS}:(OI)(CI)F"),
        format!("*{SYSTEM}:(OI)(CI)F"),
    ];
    words.extend_from_slice(more);
    words.push("/remove:g".to_owned());
    words.extend(OTHERS.map(str::to_owned));
    icacls(folder, &words)
}

fn icacls(path: &Path, words: &[String]) -> Result<(), ApiError> {
    Call::new(system_program("icacls.exe"), PERMISSIONS_WITHIN)
        .args([path.as_os_str()])
        .args(words)
        .checked(|reason| error::protect_failed(path, reason))
        .map(drop)
}

fn write(path: &Path, text: &str) -> Result<(), ApiError> {
    std::fs::write(path, text).map_err(|reason| error::file_failed(path, "written", reason))
}

fn read(path: &Path) -> Result<String, ApiError> {
    std::fs::read_to_string(path).map_err(|reason| error::file_failed(path, "read", reason))
}

/// A file that is not there is fine.
fn delete(path: &Path) -> Result<(), ApiError> {
    match std::fs::remove_file(path) {
        Err(reason) if reason.kind() != io::ErrorKind::NotFound => {
            Err(error::file_failed(path, "deleted", reason))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_of_the_system_have_a_whole_path() {
        let path = system_program("icacls.exe");
        assert!(path.is_absolute() && path.is_file(), "{}", path.display());
    }
}
