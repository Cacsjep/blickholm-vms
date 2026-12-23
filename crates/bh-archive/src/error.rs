//! What can go wrong with recordings on a disk.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use bh_media::MediaError;
use bh_model::error::ApiError;
use bh_mp4::Mp4Error;

use crate::disk::{Refusal, refusal};

#[derive(Debug)]
pub enum ArchiveError {
    /// The system refused something with a file or folder.
    Disk { path: PathBuf, source: io::Error },
    /// A file is not what we wrote.
    Damaged { path: PathBuf, source: Mp4Error },
    /// Frames that cannot be recorded.
    Frame(Mp4Error),
    /// An id that is no UUID and so no name of a folder.
    BadId { given: String },
}

impl ArchiveError {
    pub(crate) fn disk(path: &Path) -> impl FnOnce(io::Error) -> Self + use<> {
        let path = path.to_owned();
        move |source| Self::Disk { path, source }
    }

    pub(crate) fn damaged(path: &Path) -> impl FnOnce(Mp4Error) -> Self + use<> {
        let path = path.to_owned();
        move |source| Self::Damaged { path, source }
    }

    /// The code a page looks its text up by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Disk { source, .. } if source.kind() == io::ErrorKind::StorageFull => {
                "archive.disk_full"
            }
            Self::Disk { source, .. } => match refusal(source) {
                Some(Refusal::NotAllowed) => "archive.disk_not_allowed",
                Some(Refusal::ReadOnly) => "archive.disk_read_only",
                None => "archive.disk",
            },
            Self::Damaged { .. } => "archive.damaged",
            Self::Frame(_) => "archive.frame",
            Self::BadId { .. } => "archive.bad_id",
        }
    }

    /// Code, values and sentence together, as an interface sends them.
    pub fn api_error(&self) -> ApiError {
        let answer = ApiError::new(self.code(), self.to_string());
        match self {
            Self::Disk { path, source } => answer
                .with("path", path.display().to_string())
                .with("reason", source.to_string()),
            Self::Damaged { path, source } => answer
                .with("path", path.display().to_string())
                .with("reason", source.to_string()),
            Self::Frame(source) => answer.with("reason", source.to_string()),
            Self::BadId { given } => answer.with("given", given.clone()),
        }
    }
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disk { path, source } if source.kind() == io::ErrorKind::StorageFull => write!(
                f,
                "{} could not be written because the disk is full: free some space, or let \
                 recordings be kept for fewer days.",
                path.display()
            ),
            Self::Disk { path, source } => {
                let path = path.display();
                match refusal(source) {
                    Some(Refusal::NotAllowed) => write!(
                        f,
                        "{path} could not be read or written, because the service has no right to \
                         it: make the user blickholm-vms the owner of the storage's folder."
                    ),
                    Some(Refusal::ReadOnly) => write!(
                        f,
                        "{path} could not be written, because the service can only read there: \
                         mount the disk so that it can be written, or choose a folder that is not \
                         in a place closed to services, such as /home."
                    ),
                    None => write!(
                        f,
                        "{path} could not be read or written ({source}): check that the disk is \
                         connected and that the service may use the folder."
                    ),
                }
            }
            Self::Damaged { path, source } => {
                write!(
                    f,
                    "The recording {} cannot be read: {source}",
                    path.display()
                )
            }
            Self::Frame(source) => write!(f, "The video could not be recorded: {source}"),
            Self::BadId { given } => write!(f, "{given:?} is not the id of a camera's stream."),
        }
    }
}

impl std::error::Error for ArchiveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Disk { source, .. } => Some(source),
            Self::Damaged { source, .. } | Self::Frame(source) => Some(source),
            Self::BadId { .. } => None,
        }
    }
}

impl From<Mp4Error> for ArchiveError {
    fn from(error: Mp4Error) -> Self {
        Self::Frame(error)
    }
}

impl From<MediaError> for ArchiveError {
    fn from(error: MediaError) -> Self {
        Self::Frame(Mp4Error::Media(error))
    }
}

#[cfg(test)]
mod tests {
    use bh_model::error::is_code;

    use super::*;

    #[test]
    fn every_error_has_a_code_and_a_sentence() {
        let path = Path::new("a.mp4");
        for error in [
            ArchiveError::disk(path)(io::ErrorKind::StorageFull.into()),
            ArchiveError::disk(path)(io::ErrorKind::PermissionDenied.into()),
            ArchiveError::disk(path)(io::ErrorKind::ReadOnlyFilesystem.into()),
            ArchiveError::disk(path)(io::ErrorKind::NotFound.into()),
            ArchiveError::damaged(path)(Mp4Error::Cut),
            ArchiveError::Frame(Mp4Error::BadTime),
            ArchiveError::BadId { given: "x".into() },
        ] {
            let answer = error.api_error();
            assert!(is_code(&answer.code), "{}", answer.code);
            assert!(answer.error.ends_with('.') && !answer.error.contains("  "));
        }
    }

    #[test]
    fn linux_says_why_a_folder_is_refused() {
        let code = |kind: io::ErrorKind| ArchiveError::disk(Path::new("a"))(kind.into()).code();
        let expected = if cfg!(unix) {
            ["archive.disk_not_allowed", "archive.disk_read_only"]
        } else {
            ["archive.disk"; 2]
        };
        let kinds = [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::ReadOnlyFilesystem,
        ];
        assert_eq!(kinds.map(code), expected);
        assert_eq!(code(io::ErrorKind::NotFound), "archive.disk");
    }
}
