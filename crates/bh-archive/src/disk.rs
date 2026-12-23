//! What differs between Windows and Linux: the free space of a disk, reading at a place in a file,
//! making a new name in a folder safe against a power cut, and why the system refuses a folder.

use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

/// Bytes of the disk a folder lies on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    /// What this service may still write.
    pub free: u64,
}

pub(crate) fn space(folder: &Path) -> io::Result<Space> {
    system::space(folder)
}

/// Fills `buffer` from `offset` on, or fails.
pub(crate) fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    system::read_at(file, buffer, offset)
}

/// `length` bytes from `offset` on.
pub(crate) fn read_part(file: &File, offset: u64, length: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; length];
    read_at(file, &mut bytes, offset)?;
    Ok(bytes)
}

/// Why the system does not let the service at a folder, as far as it tells and there is a way out
/// that is always the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(windows, allow(dead_code, reason = "only Linux tells it"))]
pub(crate) enum Refusal {
    /// The folder belongs to another user.
    NotAllowed,
    /// Nobody may write there, or not this service.
    ReadOnly,
}

pub(crate) fn refusal(error: &io::Error) -> Option<Refusal> {
    system::refusal(error)
}

/// After it a file made in the folder keeps its name through a power cut.
pub(crate) fn sync_folder(folder: &Path) -> io::Result<()> {
    system::sync_folder(folder)
}

#[cfg(unix)]
mod unix {
    use std::fs::File;
    use std::io;
    use std::os::unix::fs::FileExt;
    use std::path::Path;
    use std::process::Command;

    use super::{Refusal, Space};

    /// The standard library cannot ask for it, and `df` is part of every Debian and Ubuntu.
    pub fn space(folder: &Path) -> io::Result<Space> {
        let output = Command::new("df")
            .args(["-B1", "--output=size,avail", "--"])
            .arg(folder)
            .output()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let mut numbers = text
            .lines()
            .last()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::parse);
        match (output.status.success(), numbers.next(), numbers.next()) {
            (true, Some(Ok(total)), Some(Ok(free))) => Ok(Space { total, free }),
            _ => Err(io::Error::other("df did not tell the free space")),
        }
    }

    pub fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
        file.read_exact_at(buffer, offset)
    }

    pub fn sync_folder(folder: &Path) -> io::Result<()> {
        File::open(folder)?.sync_all()
    }

    pub fn refusal(error: &io::Error) -> Option<Refusal> {
        match error.kind() {
            io::ErrorKind::PermissionDenied => Some(Refusal::NotAllowed),
            io::ErrorKind::ReadOnlyFilesystem => Some(Refusal::ReadOnly),
            _ => None,
        }
    }
}

#[cfg(windows)]
mod windows {
    // One call of the system without a counterpart in the standard library.
    #![allow(unsafe_code)]

    use std::fs::File;
    use std::io;
    use std::mem::take;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::FileExt;
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    use super::{Refusal, Space};

    pub fn space(folder: &Path) -> io::Result<Space> {
        let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let (mut free, mut total) = (0_u64, 0_u64);
        // SAFETY: the path ends with a zero and lives through the call, as do both numbers; the
        // last pointer may be null.
        let done = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, null_mut()) };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Space { total, free })
    }

    pub fn read_at(file: &File, mut buffer: &mut [u8], mut offset: u64) -> io::Result<()> {
        while !buffer.is_empty() {
            let read = match file.seek_read(buffer, offset) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            buffer = take(&mut buffer).get_mut(read..).unwrap_or_default();
            offset = offset.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        }
        Ok(())
    }

    /// NTFS keeps names in its own journal, and a folder cannot be flushed.
    pub fn sync_folder(_folder: &Path) -> io::Result<()> {
        Ok(())
    }

    /// The service may use every folder, and "access denied" also stands for a file that another
    /// program holds: the general sentence with the reason is the honest one.
    pub fn refusal(_error: &io::Error) -> Option<Refusal> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn the_disk_of_a_folder_has_space() {
        let folder = Folder::new();
        let space = space(folder.path()).unwrap();
        assert!(space.total > 0 && space.free <= space.total);
        assert!(super::space(&folder.path().join("missing")).is_err());
    }

    #[test]
    fn a_part_is_read_whole_or_not_at_all() {
        let folder = Folder::new();
        let path = folder.path().join("a");
        std::fs::write(&path, [1, 2, 3, 4]).unwrap();
        let file = File::open(&path).unwrap();
        assert_eq!(read_part(&file, 1, 3).unwrap(), [2, 3, 4]);
        assert!(read_part(&file, 2, 3).is_err());
        sync_folder(folder.path()).unwrap();
    }
}
