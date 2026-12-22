//! Secrets that have to come out again, such as the login of a camera: sealed with a key that is
//! a file, so that a copy of the database alone opens none of them.
//!
//! A sealed secret is one byte for the form, a random nonce, and what AES-256-GCM makes of it. It
//! is bound to the thing it belongs to and opens for no other one.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use bh_model::error::ApiError;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};

use crate::random;

const FORM: u8 = 1;
const KEY_LEN: usize = 32;

/// It has no `Debug` that shows anything.
pub struct SealKey(LessSafeKey);

impl fmt::Debug for SealKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SealKey(***)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SealError {
    NoRandom,
    File {
        path: PathBuf,
        said: String,
    },
    /// The file is there and holds no key. It is never replaced by itself.
    BadKey {
        path: PathBuf,
    },
    /// Sealed with another key or for another thing, or changed since.
    NotOpened,
}

impl SealKey {
    /// The key in this file. When there is no file a new key is made; only the account of the
    /// service may read it.
    pub fn load_or_create(path: &Path) -> Result<Self, SealError> {
        let failed = |problem: io::Error| SealError::File {
            path: path.to_owned(),
            said: problem.to_string(),
        };
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(problem) if problem.kind() == io::ErrorKind::NotFound => {
                let new = random::<KEY_LEN>().map_err(|_| SealError::NoRandom)?;
                store(path, &new).map_err(failed)?;
                new.to_vec()
            }
            Err(problem) => return Err(failed(problem)),
        };
        // It refuses a key of another length.
        UnboundKey::new(&AES_256_GCM, &bytes)
            .map(|key| Self(LessSafeKey::new(key)))
            .map_err(|_| SealError::BadKey {
                path: path.to_owned(),
            })
    }

    /// `owner` is the id of the thing the secret belongs to.
    pub fn seal(&self, owner: &str, secret: &str) -> Result<Vec<u8>, SealError> {
        let nonce = random::<NONCE_LEN>().map_err(|_| SealError::NoRandom)?;
        let mut text = secret.as_bytes().to_vec();
        self.0
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(owner.as_bytes()),
                &mut text,
            )
            .map_err(|_| SealError::NoRandom)?;
        let mut sealed = vec![FORM];
        sealed.extend(nonce);
        sealed.extend(text);
        Ok(sealed)
    }

    pub fn open(&self, owner: &str, sealed: &[u8]) -> Result<String, SealError> {
        let (nonce, text) = sealed
            .strip_prefix(&[FORM])
            .and_then(|rest| rest.split_first_chunk::<NONCE_LEN>())
            .ok_or(SealError::NotOpened)?;
        let mut text = text.to_vec();
        let nonce = Nonce::assume_unique_for_key(*nonce);
        let opened = self
            .0
            .open_in_place(nonce, Aad::from(owner.as_bytes()), &mut text)
            .map_err(|_| SealError::NotOpened)?;
        String::from_utf8(opened.to_vec()).map_err(|_| SealError::NotOpened)
    }
}

/// Written beside its place first, so that a crash leaves no half key there.
fn store(path: &Path, key: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let waiting = path.with_extension("new");
    match fs::remove_file(&waiting) {
        Err(problem) if problem.kind() != io::ErrorKind::NotFound => return Err(problem),
        _ => {}
    }
    let mut file = create_private(&waiting)?;
    file.write_all(key)?;
    file.sync_all()?;
    fs::rename(&waiting, path)
}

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

impl SealError {
    pub fn api_error(&self) -> ApiError {
        let (code, path) = match self {
            Self::NoRandom => ("auth.no_random", None),
            Self::File { path, .. } => ("seal.key_file", Some(path)),
            Self::BadKey { path } => ("seal.bad_key", Some(path)),
            Self::NotOpened => ("seal.not_opened", None),
        };
        let mut error = ApiError::new(code, self.to_string());
        if let Some(path) = path {
            error = error.with("path", path.display().to_string());
        }
        if let Self::File { said, .. } = self {
            error = error.with("reason", said);
        }
        error
    }
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRandom => fmt::Display::fmt(&crate::AuthError::NoRandom, f),
            Self::File { path, said } => write!(
                f,
                "The key for the passwords of cameras in {} could not be read or made ({said}): \
                 check the rights of that folder and the space on its disk, then restart the \
                 service.",
                path.display()
            ),
            Self::BadKey { path } => write!(
                f,
                "The file {} should hold the key for the passwords of cameras and does not: put \
                 back the file from a backup, or remove it, restart the service and enter the \
                 passwords again.",
                path.display()
            ),
            Self::NotOpened => f.write_str(
                "The stored password cannot be read, because it was stored with another key: \
                 enter the password again.",
            ),
        }
    }
}

impl std::error::Error for SealError {}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use bh_model::error::is_code;

    use super::*;

    const OWNER: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
    const SECRET: &str = "only-for-this-test";

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("bh-seal-{}-{number}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }

        fn key(&self) -> PathBuf {
            self.0.join("secrets").join("devices.key")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_secret_opens_with_the_same_file_and_for_its_owner_only() {
        let (folder, other) = (Folder::new(), Folder::new());
        let key = SealKey::load_or_create(&folder.key()).unwrap();
        let sealed = key.seal(OWNER, SECRET).unwrap();
        assert_ne!(key.seal(OWNER, SECRET).unwrap(), sealed);
        assert!(!sealed.windows(4).any(|part| part == b"only"));

        let again = SealKey::load_or_create(&folder.key()).unwrap();
        assert_eq!(again.open(OWNER, &sealed).unwrap(), SECRET);
        assert_eq!(again.open("other", &sealed), Err(SealError::NotOpened));
        let foreign = SealKey::load_or_create(&other.key()).unwrap();
        assert_eq!(foreign.open(OWNER, &sealed), Err(SealError::NotOpened));
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        for bad in [changed.as_slice(), &sealed[..10], &[], &[FORM]] {
            assert_eq!(again.open(OWNER, bad), Err(SealError::NotOpened));
        }
    }

    #[test]
    fn a_file_that_is_no_key_is_kept_and_refused() {
        let folder = Folder::new();
        store(&folder.key(), b"short").unwrap();
        let refusal = SealKey::load_or_create(&folder.key()).unwrap_err();
        assert_eq!(refusal, SealError::BadKey { path: folder.key() });
        assert_eq!(fs::read(folder.key()).unwrap(), b"short");
    }

    #[cfg(unix)]
    #[test]
    fn only_the_service_reads_the_key() {
        use std::os::unix::fs::PermissionsExt;

        let folder = Folder::new();
        SealKey::load_or_create(&folder.key()).unwrap();
        let mode = fs::metadata(folder.key()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn every_error_has_a_code_and_a_sentence() {
        let path = PathBuf::from("devices.key");
        for error in [
            SealError::NoRandom,
            SealError::File {
                path: path.clone(),
                said: "no".to_owned(),
            },
            SealError::BadKey { path },
            SealError::NotOpened,
        ] {
            let answer = error.api_error();
            assert!(is_code(&answer.code), "{}", answer.code);
            assert!(answer.error.ends_with('.') && !answer.error.contains("  "));
        }
    }
}
