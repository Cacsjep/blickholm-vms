//! The certificate a person gives the service: which kind of file it is, taking it into use, and
//! exactly why it was refused.

mod error;

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use bh_model::error::ApiError;
use bh_tls::{CertInfo, Identity, TlsError};

pub(crate) use self::error::tls_error;
use crate::clock;
use crate::node::Node;

/// `bh-tls` takes no more either; the limit is here so that no more is read.
const LARGEST_FILE: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pem,
    Pfx,
    Other,
}

/// By the content, because the extension says little: `.crt` and `.cer` can hold anything.
fn kind_of(bytes: &[u8]) -> Kind {
    if holds(bytes, b"-----BEGIN ") {
        Kind::Pem
    } else if begins_like_pfx(bytes) {
        Kind::Pfx
    } else {
        Kind::Other
    }
}

fn holds(bytes: &[u8], word: &[u8]) -> bool {
    bytes.windows(word.len()).any(|part| part == word)
}

/// A PFX file is a DER sequence whose first element is the number 3. Knowing that, a refused
/// password can be told from a file that is no PFX at all.
fn begins_like_pfx(bytes: &[u8]) -> bool {
    let (Some(0x30), Some(length)) = (bytes.first(), bytes.get(1)) else {
        return false;
    };
    // A long length says in its first byte how many bytes follow.
    let more = if length & 0x80 == 0 {
        0
    } else {
        usize::from(length & 0x7f)
    };
    bytes
        .get(2 + more..5 + more)
        .is_some_and(|first| *first == [0x02, 0x01, 0x03])
}

/// Why a file was not taken, and whether that is the fault of this computer and not of the file.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub(crate) error: ApiError,
    pub(crate) is_internal: bool,
}

impl From<ApiError> for Refusal {
    fn from(error: ApiError) -> Self {
        Self {
            error,
            is_internal: false,
        }
    }
}

/// Reads the file at `path`, a PFX or a PEM file with the certificate and its key, and takes it
/// into use without a restart. It blocks.
pub(crate) fn replace(
    node: &Node,
    path: &str,
    password: Option<&str>,
) -> Result<Identity, Refusal> {
    let bytes = read(Path::new(path))?;
    let exchanged = match kind_of(&bytes) {
        Kind::Pem if !holds(&bytes, b"PRIVATE KEY-----") => return Err(no_key(path).into()),
        Kind::Pem => node.exchange_certificate(|folder| {
            // Each of the two readers passes over what is not its own.
            bh_tls::replace_from_pem(folder, &bytes, &bytes)
        }),
        Kind::Pfx => node.exchange_certificate(|folder| {
            bh_tls::replace_from_pfx(folder, &bytes, password.unwrap_or(""))
        }),
        Kind::Other => return Err(unknown_format(path).into()),
    };
    exchanged.map_err(|problem| match problem {
        TlsError::BadPfx => bad_pfx(path, password).into(),
        other => Refusal {
            error: tls_error(&other),
            is_internal: matches!(other, TlsError::File { .. }),
        },
    })
}

fn read(path: &Path) -> Result<Vec<u8>, ApiError> {
    let shown = path.display().to_string();
    if !path.is_absolute() {
        return Err(ApiError::new(
            "certificate.path_not_absolute",
            format!("{shown:?} is not a whole path: give the file with its drive or root folder."),
        )
        .with("path", shown));
    }
    let failed = |problem: &io::Error| read_failed(&shown, problem);
    // Asked before it is opened: to open a pipe or a device can wait for ever.
    let found = std::fs::metadata(path).map_err(|problem| failed(&problem))?;
    if !found.is_file() {
        return Err(ApiError::new(
            "certificate.not_a_file",
            format!("{shown} is not a file: choose the PFX or PEM file itself."),
        )
        .with("path", shown));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(LARGEST_FILE + 1).read_to_end(&mut bytes))
        .map_err(|problem| failed(&problem))?;
    Ok(bytes)
}

fn read_failed(path: &str, problem: &io::Error) -> ApiError {
    let answer = match problem.kind() {
        io::ErrorKind::NotFound => ApiError::new(
            "certificate.file_not_found",
            format!(
                "The service does not find the file {path}: check the path, and copy the file to \
                 a disk of this computer when it lies on a network drive."
            ),
        ),
        io::ErrorKind::PermissionDenied => ApiError::new(
            "certificate.file_not_allowed",
            format!(
                "The service may not read the file {path}: let the account of the service read \
                 it, or copy it to another folder."
            ),
        ),
        _ => ApiError::new(
            "certificate.file_unreadable",
            format!("The file {path} could not be read ({problem}): copy it again and retry."),
        )
        .with("reason", problem.to_string()),
    };
    answer.with("path", path)
}

fn no_key(path: &str) -> ApiError {
    ApiError::new(
        "certificate.no_key",
        format!(
            "The file {path} holds no private key: use a PFX file, or a PEM file with the \
             certificate and its key one after the other."
        ),
    )
    .with("path", path)
}

fn unknown_format(path: &str) -> ApiError {
    ApiError::new(
        "certificate.unknown_format",
        format!(
            "The file {path} is neither a PEM nor a PFX file: export the certificate together \
             with its private key as PFX (P12)."
        ),
    )
    .with("path", path)
}

fn bad_pfx(path: &str, password: Option<&str>) -> ApiError {
    let answer = if password.is_none_or(str::is_empty) {
        ApiError::new(
            "certificate.password_needed",
            format!("The file {path} does not open without a password: type its password."),
        )
    } else {
        ApiError::new(
            "certificate.wrong_password",
            format!(
                "The file {path} does not open with this password: type the one it was exported \
                 with. If it is the right one, the file is damaged: export it again."
            ),
        )
    };
    answer.with("path", path)
}

/// Whether a certificate is valid at a moment. One whose dates cannot be read passes: it was
/// checked when it was taken into use.
pub(crate) fn validity(info: &CertInfo, now: u64) -> Result<(), TlsError> {
    if clock::from_text(&info.not_before).is_some_and(|from| now < from) {
        return Err(TlsError::NotYetValid {
            from: info.not_before.clone(),
        });
    }
    if clock::from_text(&info.not_after).is_some_and(|until| now > until) {
        return Err(TlsError::Expired {
            until: info.not_after.clone(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use bh_model::service::ServiceKind;

    use super::*;
    use crate::testing::{Folder, node};

    /// The beginning of a PFX file and nothing behind it.
    const PFX_HEAD: [u8; 8] = [0x30, 0x82, 0x01, 0x00, 0x02, 0x01, 0x03, 0x30];

    #[test]
    fn the_content_says_which_kind_it_is() {
        let cases: [(&[u8], Kind); 9] = [
            (b"-----BEGIN CERTIFICATE-----", Kind::Pem),
            (b"Bag Attributes\n-----BEGIN PRIVATE KEY-----", Kind::Pem),
            (&PFX_HEAD, Kind::Pfx),
            (&[0x30, 0x10, 0x02, 0x01, 0x03], Kind::Pfx),
            (&[0x30, 0x80, 0x02, 0x01, 0x03], Kind::Pfx),
            // A certificate in DER form: a sequence in a sequence.
            (&[0x30, 0x82, 0x01, 0x00, 0x30, 0x82, 0x01], Kind::Other),
            (&[0x30, 0xff], Kind::Other),
            (&[0x30], Kind::Other),
            (b"", Kind::Other),
        ];
        for (bytes, kind) in cases {
            assert_eq!(kind_of(bytes), kind, "{bytes:02x?}");
        }
    }

    #[test]
    fn a_certificate_is_valid_between_its_dates() {
        let (node, _folder) = node(ServiceKind::Management);
        let info = CertInfo {
            not_before: "2026-01-01T00:00:00Z".to_owned(),
            not_after: "2027-01-01T00:00:00Z".to_owned(),
            ..node.identity().info().clone()
        };
        let at = |text| validity(&info, clock::from_text(text).unwrap());
        assert!(at("2026-06-01T00:00:00Z").is_ok());
        assert!(matches!(
            at("2025-12-31T23:59:59Z"),
            Err(TlsError::NotYetValid { .. })
        ));
        assert!(matches!(
            at("2027-01-01T00:00:01Z"),
            Err(TlsError::Expired { .. })
        ));
    }

    #[test]
    fn each_refusal_has_its_reason_and_the_certificate_stays() {
        let (node, folder) = node(ServiceKind::Management);
        let before = node.fingerprint();
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path.display().to_string()
        };
        let cert = std::fs::read(folder.places().certificate_folder.join("cert.pem")).unwrap();
        let pfx = file("a.bin", &PFX_HEAD);
        let cases = [
            (
                folder.0.join("gone").display().to_string(),
                None,
                "file_not_found",
            ),
            ("here".to_owned(), None, "path_not_absolute"),
            (folder.0.display().to_string(), None, "not_a_file"),
            (file("text", b"hello"), None, "unknown_format"),
            (file("cert", &cert), None, "no_key"),
            (pfx.clone(), None, "password_needed"),
            (pfx.clone(), Some(""), "password_needed"),
            (pfx, Some("wrong"), "wrong_password"),
        ];
        for (path, password, code) in cases {
            let refusal = replace(&node, &path, password).unwrap_err();
            assert_eq!(refusal.error.code, format!("certificate.{code}"));
            assert!(!refusal.is_internal);
        }
        assert_eq!(node.fingerprint(), before);
    }

    #[test]
    fn a_key_of_another_certificate_is_refused() {
        let (node, folder) = node(ServiceKind::Management);
        let other = Folder::new();
        bh_tls::load_or_create(&other.0, &["vms.example".to_owned()]).unwrap();
        let mut text = std::fs::read(other.0.join("cert.pem")).unwrap();
        let own = folder.places().certificate_folder;
        text.extend(std::fs::read(own.join("key.pem")).unwrap());
        let path = other.0.join("both");
        std::fs::write(&path, text).unwrap();
        let refusal = replace(&node, &path.display().to_string(), None).unwrap_err();
        assert_eq!(refusal.error.code, "certificate.wrong_key");
    }
}
