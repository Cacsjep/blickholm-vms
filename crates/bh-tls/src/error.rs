//! What can go wrong with a certificate or an encrypted connection, as sentences for a person.
//! No variant carries bytes of a key or a password, and none quotes the content of a file.

use std::path::PathBuf;
use std::{fmt, io};

use bh_model::fingerprint::Fingerprint;

#[derive(Debug)]
pub enum TlsError {
    /// The file system refused; `doing` is what was tried: "read", "written", "removed" or
    /// "put in place".
    File {
        path: PathBuf,
        doing: &'static str,
        source: io::Error,
    },
    /// Only one of the two files is there.
    HalfPair {
        there: PathBuf,
        missing: PathBuf,
    },
    /// What is wrong with the content of one file.
    Content {
        path: PathBuf,
        problem: Box<TlsError>,
    },
    TooLarge,
    NotACertificate,
    NotAKey,
    KeyHasPassword,
    KeyNotPkcs8,
    WrongKey,
    KeyUnusable {
        said: String,
    },
    NotYetValid {
        from: String,
    },
    Expired {
        until: String,
    },
    BadPfx,
    PfxWithoutPair,
    CannotMake {
        said: String,
    },
    Setup {
        said: String,
    },
    Handshake {
        source: io::Error,
    },
    /// The server showed another certificate than the one that was accepted.
    OtherCertificate {
        expected: Fingerprint,
        shown: Fingerprint,
    },
}

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File { path, doing, source } => write!(
                f,
                "The file {} could not be {doing} ({source}): check the disk and that the service may use this folder.",
                path.display()
            ),
            Self::HalfPair { there, missing } => write!(
                f,
                "{} is there but {} is missing: put the missing file back, or move the other one away to have a new certificate made.",
                there.display(),
                missing.display()
            ),
            Self::Content { path, problem } => write!(f, "{}: {problem}", path.display()),
            Self::TooLarge => f.write_str(
                "The file is larger than 1 MiB, which no certificate or key is: choose the right file.",
            ),
            Self::NotACertificate => f.write_str(
                "The certificate cannot be read: it must be PEM text that starts with -----BEGIN CERTIFICATE-----.",
            ),
            Self::NotAKey => f.write_str(
                "The key cannot be read: it must be PEM text that starts with -----BEGIN PRIVATE KEY-----.",
            ),
            Self::KeyHasPassword => f.write_str(
                "The key is protected by a password: remove the password, or use a PFX file together with its password.",
            ),
            Self::KeyNotPkcs8 => f.write_str(
                "The key is in an older format: convert it with \"openssl pkcs8 -topk8 -nocrypt -in old.pem -out key.pem\" and use the result.",
            ),
            Self::WrongKey => f.write_str(
                "The key does not belong to the certificate: use the key it was made with, and put the service's own certificate first in its file.",
            ),
            Self::KeyUnusable { said } => write!(
                f,
                "The certificate and its key cannot be used ({said}): use an RSA, ECDSA (P-256 or P-384) or Ed25519 key.",
            ),
            Self::NotYetValid { from } => write!(
                f,
                "The certificate is not valid before {from}: check the clock of this computer, or use another certificate.",
            ),
            Self::Expired { until } => write!(
                f,
                "The certificate expired on {until}: use one that is still valid.",
            ),
            Self::BadPfx => f.write_str(
                "The PFX file cannot be opened: check the password, and that it is a PFX or P12 file.",
            ),
            Self::PfxWithoutPair => f.write_str(
                "The PFX file holds no certificate together with its key: export it again with the private key.",
            ),
            Self::CannotMake { said } => write!(
                f,
                "A certificate could not be made ({said}): check the names it is made out for.",
            ),
            Self::Setup { said } => write!(
                f,
                "Encryption could not be set up with this certificate ({said}): use another certificate.",
            ),
            Self::Handshake { source } => write!(
                f,
                "The encrypted connection could not be made ({source}): check that the other side is the service you expect.",
            ),
            Self::OtherCertificate { expected, shown } => write!(
                f,
                "The server showed the certificate {shown}, but {expected} was accepted for it: if its certificate was exchanged on purpose, accept the new one, otherwise do not trust this server.",
            ),
        }
    }
}

impl std::error::Error for TlsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::File { source, .. } | Self::Handshake { source } => Some(source),
            _ => None,
        }
    }
}
