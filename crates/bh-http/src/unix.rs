//! The local channel on Linux: a Unix socket.

use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};

/// What the server holds of one client.
pub(crate) type ServerStream = UnixStream;
/// What the client holds of the server.
pub(crate) type ClientStream = UnixStream;

pub(crate) fn path_for(service: &str) -> PathBuf {
    PathBuf::from(format!("/run/blickholm-vms/{service}.sock"))
}

pub(crate) struct Listener {
    socket: UnixListener,
    path: PathBuf,
}

impl Listener {
    pub(crate) async fn bind(path: &Path) -> io::Result<Self> {
        remove_stale(path).await?;
        // Until the mode is set the file has what the umask leaves, and connecting needs the
        // right to write: with the usual 022 that is the owner alone.
        let socket = UnixListener::bind(path)?;
        let listener = Self {
            socket,
            path: path.to_owned(),
        };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
        Ok(listener)
    }

    pub(crate) async fn accept(&mut self) -> io::Result<ServerStream> {
        let (stream, _) = self.socket.accept().await?;
        Ok(stream)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // The socket still answers here, so nobody else can have taken the name. A file that
        // stays behind is found to be stale at the next start.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Removes the socket file of a process that ended without doing so.
async fn remove_stale(path: &Path) -> io::Result<()> {
    let found = match std::fs::symlink_metadata(path) {
        Ok(found) => found,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !found.file_type().is_socket() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a file that is not a socket has this name",
        ));
    }
    match tokio::time::timeout(Duration::from_secs(1), UnixStream::connect(path)).await {
        Ok(Err(error)) if error.kind() == io::ErrorKind::ConnectionRefused => {
            std::fs::remove_file(path)
        }
        Ok(Err(error)) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(Err(error)) => Err(error),
        Ok(Ok(_)) | Err(_) => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another running program listens on it",
        )),
    }
}

/// Whoever may open the socket is an administrator of this service: the installer gives the
/// file to root and the group `blickholm`.
pub(crate) async fn caller_is_admin(_: &ServerStream) -> io::Result<bool> {
    Ok(true)
}

pub(crate) async fn connect(path: &Path) -> io::Result<ClientStream> {
    UnixStream::connect(path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("bh-http-unix-{}-{name}", std::process::id()))
    }

    #[tokio::test]
    async fn a_stale_socket_is_replaced_and_a_living_one_is_not() {
        let path = temporary("stale.sock");
        // Closing the listener of the standard library leaves the file behind.
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        let listener = Listener::bind(&path).await.unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o660);

        let second = Listener::bind(&path).await.err().map(|error| error.kind());
        assert_eq!(second, Some(io::ErrorKind::AddrInUse));
        drop(listener);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn a_file_that_is_not_a_socket_stays() {
        let path = temporary("plain");
        std::fs::write(&path, "text").unwrap();
        assert!(Listener::bind(&path).await.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "text");
        std::fs::remove_file(&path).unwrap();
    }
}
