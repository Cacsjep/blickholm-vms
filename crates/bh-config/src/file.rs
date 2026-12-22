//! The settings file: read with an upper end, written so that a crash never leaves half of one.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use bh_model::service::{RecordingRole, ServiceKind};
use serde::Deserialize;
use serde_json::error::Category;

use crate::error::ConfigError;
use crate::settings::{Database, Management, Settings, default_port};

#[cfg(test)]
mod tests;

const LARGEST_FILE: usize = 64 * 1024;

/// The file as written by a person: anything may be left out.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Stored {
    port: Option<u16>,
    database: Option<Database>,
    management: Option<Management>,
    role: Option<RecordingRole>,
}

/// Reads and checks the settings. A missing file gives the defaults of the kind.
pub fn load(path: &Path, kind: ServiceKind) -> Result<Settings, ConfigError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => {
            return Ok(Settings::defaults(kind));
        }
        Err(source) => return Err(read_failed(path, source)),
    };
    let mut bytes = Vec::new();
    file.take(LARGEST_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| read_failed(path, source))?;
    if bytes.len() > LARGEST_FILE {
        return Err(ConfigError::TooLarge {
            path: path.to_owned(),
        });
    }
    // Editors and shells on Windows like to begin a UTF-8 file with a byte order mark.
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let stored: Stored = serde_json::from_slice(text).map_err(|problem| ConfigError::Parse {
        path: path.to_owned(),
        what: describe(&problem),
    })?;
    let settings = Settings {
        port: stored.port.unwrap_or_else(|| default_port(kind)),
        database: stored.database,
        management: stored.management,
        role: stored.role,
    };
    settings
        .check(kind)
        .map_err(|problem| in_file(path, problem))?;
    Ok(settings)
}

/// Checks the settings and puts them in place of the file, making its folder when it is missing.
pub fn save(path: &Path, settings: &Settings) -> Result<(), ConfigError> {
    // `save` is not told the kind, and only a recording server has a role.
    let kind = match settings.role {
        Some(_) => ServiceKind::Recording,
        None => ServiceKind::Management,
    };
    settings
        .check(kind)
        .map_err(|problem| in_file(path, problem))?;
    let bytes = serde_json::to_vec_pretty(settings)
        .map_err(|problem| write_failed(path, io::Error::from(problem)))?;
    // What `load` would refuse is not written.
    if bytes.len() > LARGEST_FILE {
        return Err(ConfigError::TooLarge {
            path: path.to_owned(),
        });
    }
    replace(path, &bytes).map_err(|source| write_failed(path, source))
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut name = path.as_os_str().to_owned();
    name.push(".new");
    let waiting = PathBuf::from(name);
    // One left by a crash is removed and not reused, because it would keep its permissions.
    match fs::remove_file(&waiting) {
        Err(problem) if problem.kind() != io::ErrorKind::NotFound => return Err(problem),
        _ => {}
    }
    let done = create_private(&waiting)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&waiting, path));
    if done.is_err() {
        // It holds the password; the first error is the one worth reporting.
        let _ = fs::remove_file(&waiting);
    }
    done
}

/// Only the account of the service may read the file, from its first moment on.
#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// On Windows a new file takes the permissions of its folder, which the installer restricts.
#[cfg(not(unix))]
fn create_private(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

/// What is wrong, without repeating a value: a misplaced password would end up in the log.
fn describe(problem: &serde_json::Error) -> String {
    let at = format!("line {}, column {}", problem.line(), problem.column());
    if problem.classify() != Category::Data {
        return format!("it is not valid JSON at {at}");
    }
    let text = problem.to_string();
    if text.starts_with("invalid ") {
        return format!("a value has the wrong type or is out of range at {at}");
    }
    // Names of unknown fields come from the file, so their length and characters do too.
    text.chars()
        .take(200)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn read_failed(path: &Path, source: io::Error) -> ConfigError {
    ConfigError::Read {
        path: path.to_owned(),
        source,
    }
}

fn write_failed(path: &Path, source: io::Error) -> ConfigError {
    ConfigError::Write {
        path: path.to_owned(),
        source,
    }
}

fn in_file(path: &Path, problem: ConfigError) -> ConfigError {
    ConfigError::InFile {
        path: path.to_owned(),
        problem: Box::new(problem),
    }
}
