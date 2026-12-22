//! The certificate files of a service in one folder: `cert.pem` (the chain, the service's own
//! certificate first) and `key.pem` (PKCS#8), read, made when missing, and replaced.
//!
//! Two files cannot be renamed in one step. The key goes first, and the new certificate waits as
//! `cert.new.pem` until it follows, so after a crash between the two the next start finds the
//! certificate that belongs to the key and finishes the exchange.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::error::TlsError;
use crate::identity::{Identity, LARGEST_FILE, Pair, chain_from_pem, key_from_pem};
use crate::info::now;
use crate::make;

#[cfg(test)]
mod tests;

const DAY: i64 = 24 * 60 * 60;
/// Ten years, leap days included.
const VALID_DAYS: i64 = 3652;

/// Every file this module touches.
struct Paths {
    cert: PathBuf,
    key: PathBuf,
    cert_new: PathBuf,
    key_new: PathBuf,
    cert_previous: PathBuf,
    key_previous: PathBuf,
}

impl Paths {
    fn of(folder: &Path) -> Self {
        Self {
            cert: folder.join("cert.pem"),
            key: folder.join("key.pem"),
            cert_new: folder.join("cert.new.pem"),
            key_new: folder.join("key.new.pem"),
            cert_previous: folder.join("cert.previous.pem"),
            key_previous: folder.join("key.previous.pem"),
        }
    }
}

/// Reads the pair in `folder`. When neither file is there, makes a self-signed certificate for
/// `names` (DNS names and IP literals), valid from one day ago for 10 years, and writes both.
/// With only one of the two there, or an unreadable one, it is an error and nothing is written.
pub fn load_or_create(folder: &Path, names: &[String]) -> Result<Identity, TlsError> {
    if let Some(identity) = load(folder)? {
        if let Err(problem) = identity.check_validity(now()) {
            // Services recognise each other by the fingerprint, so this one goes on working.
            bh_log::warn!("The certificate of this service should be replaced. {problem}");
        }
        return Ok(identity);
    }
    let from = now() - DAY;
    let pair = make::self_signed(names, from, from + VALID_DAYS * DAY)?;
    let identity = pair.identity()?;
    store(folder, &pair)?;
    bh_log::info!(
        "Made a self-signed certificate with the fingerprint {}.",
        identity.fingerprint()
    );
    Ok(identity)
}

/// Checks a certificate chain and its key, both PEM, and puts them in place of the ones in use.
pub fn replace_from_pem(
    folder: &Path,
    cert_pem: &[u8],
    key_pem: &[u8],
) -> Result<Identity, TlsError> {
    let pair = Pair {
        chain: chain_from_pem(cert_pem)?,
        key: key_from_pem(key_pem)?,
    };
    replace(folder, &pair)
}

/// The same from a PFX (P12) file and its password.
pub fn replace_from_pfx(folder: &Path, pfx: &[u8], password: &str) -> Result<Identity, TlsError> {
    replace(folder, &Pair::from_pfx(pfx, password)?)
}

fn replace(folder: &Path, pair: &Pair) -> Result<Identity, TlsError> {
    let identity = pair.identity()?;
    identity.check_validity(now())?;
    store(folder, pair)?;
    bh_log::info!(
        "Replaced the certificate of this service; the new fingerprint is {}.",
        identity.fingerprint()
    );
    Ok(identity)
}

/// The pair in `folder`, or `None` when neither file is there.
fn load(folder: &Path) -> Result<Option<Identity>, TlsError> {
    let paths = Paths::of(folder);
    let (cert, key) = (read(&paths.cert)?, read(&paths.key)?);
    let loaded = match (&cert, &key) {
        (None, None) => return Ok(None),
        (Some(cert), Some(key)) => join(&paths, cert, key),
        (Some(_), None) => Err(TlsError::HalfPair {
            there: paths.cert.clone(),
            missing: paths.key.clone(),
        }),
        (None, Some(_)) => Err(TlsError::HalfPair {
            there: paths.key.clone(),
            missing: paths.cert.clone(),
        }),
    };
    match loaded {
        Ok(identity) => {
            // Left over when an exchange was cut off before its first rename.
            forget(&paths.key_new);
            forget(&paths.cert_new);
            Ok(Some(identity))
        }
        Err(problem) => match key.and_then(|key| finish_exchange(&paths, &key)) {
            Some(identity) => Ok(Some(identity)),
            None => Err(problem),
        },
    }
}

fn join(paths: &Paths, cert: &[u8], key: &[u8]) -> Result<Identity, TlsError> {
    let pair = Pair {
        chain: chain_from_pem(cert).map_err(|problem| in_file(&paths.cert, problem))?,
        key: key_from_pem(key).map_err(|problem| in_file(&paths.key, problem))?,
    };
    pair.identity().map_err(|problem| {
        let path = match problem {
            TlsError::NotACertificate => &paths.cert,
            _ => &paths.key,
        };
        in_file(path, problem)
    })
}

/// Finishes an exchange that a crash cut off between its two renames: the key in place is then
/// the one of the waiting certificate. `None` when that is not what happened.
fn finish_exchange(paths: &Paths, key: &[u8]) -> Option<Identity> {
    let waiting = read(&paths.cert_new).ok()??;
    let identity = join(paths, &waiting, key).ok()?;
    rename(&paths.cert_new, &paths.cert).ok()?;
    bh_log::warn!(
        "Finished an exchange of the certificate that had been cut off; the fingerprint is {}.",
        identity.fingerprint()
    );
    Some(identity)
}

/// Puts a checked pair in place and keeps the pair before it as `*.previous.pem`.
fn store(folder: &Path, pair: &Pair) -> Result<(), TlsError> {
    fs::create_dir_all(folder).map_err(|source| failed(folder, "written", source))?;
    let paths = Paths::of(folder);
    let (old_cert, old_key) = (read(&paths.cert)?, read(&paths.key)?);

    let prepared = write(&paths.key_new, pair.key_pem().as_bytes())
        .and_then(|()| write(&paths.cert_new, pair.cert_pem().as_bytes()))
        .and_then(|()| keep(&paths.key_previous, old_key.as_deref()))
        .and_then(|()| keep(&paths.cert_previous, old_cert.as_deref()))
        .and_then(|()| rename(&paths.key_new, &paths.key));
    if let Err(problem) = prepared {
        forget(&paths.key_new);
        forget(&paths.cert_new);
        return Err(problem);
    }
    if let Err(problem) = rename(&paths.cert_new, &paths.cert) {
        // The old certificate is still in place, so its key goes back. Should that fail too, the
        // waiting certificate stays for `finish_exchange`.
        if put_key_back(&paths, old_key.as_deref()).is_ok() {
            forget(&paths.cert_new);
        }
        return Err(problem);
    }
    Ok(())
}

fn put_key_back(paths: &Paths, old_key: Option<&[u8]>) -> Result<(), TlsError> {
    match old_key {
        Some(bytes) => {
            write(&paths.key_new, bytes).and_then(|()| rename(&paths.key_new, &paths.key))
        }
        None => remove(&paths.key),
    }
}

/// Without an old file the kept one goes too: it would be half of an even older pair.
fn keep(previous: &Path, old: Option<&[u8]>) -> Result<(), TlsError> {
    match old {
        Some(bytes) => write(previous, bytes),
        None => remove(previous),
    }
}

/// The content of a file, or `None` when it is not there.
fn read(path: &Path) -> Result<Option<Vec<u8>>, TlsError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(failed(path, "read", source)),
    };
    let mut bytes = Vec::new();
    file.take(LARGEST_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| failed(path, "read", source))?;
    if bytes.len() > LARGEST_FILE {
        return Err(in_file(path, TlsError::TooLarge));
    }
    Ok(Some(bytes))
}

/// Writes a new file and waits until it is on the disk. An old one of the same name is removed
/// first and not reused, because it would keep its permissions.
fn write(path: &Path, bytes: &[u8]) -> Result<(), TlsError> {
    remove(path)?;
    create_private(path)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .map_err(|source| failed(path, "written", source))
}

/// Creates a file that only the account of the service can read, from its first moment on.
#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// On Windows a new file takes the permissions of its folder, and restricting that folder to
/// the service and the administrators is the installer's job.
#[cfg(not(unix))]
fn create_private(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

fn rename(from: &Path, to: &Path) -> Result<(), TlsError> {
    fs::rename(from, to).map_err(|source| failed(to, "put in place", source))
}

fn remove(path: &Path) -> Result<(), TlsError> {
    match fs::remove_file(path) {
        Err(source) if source.kind() != io::ErrorKind::NotFound => {
            Err(failed(path, "removed", source))
        }
        _ => Ok(()),
    }
}

/// Removes a leftover. Failing at it breaks nothing, but a key may stay behind, so it is logged.
fn forget(path: &Path) {
    if let Err(problem) = remove(path) {
        bh_log::warn!("{problem}");
    }
}

fn failed(path: &Path, doing: &'static str, source: io::Error) -> TlsError {
    TlsError::File {
        path: path.to_owned(),
        doing,
        source,
    }
}

fn in_file(path: &Path, problem: TlsError) -> TlsError {
    TlsError::Content {
        path: path.to_owned(),
        problem: Box::new(problem),
    }
}
