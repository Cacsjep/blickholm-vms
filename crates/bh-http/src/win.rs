//! The local channel on Windows: a named pipe, who may open it, and whether the program at its
//! other end is an administrator. The only unsafe code of this crate.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::time::Duration;

use tokio::net::windows::named_pipe::{NamedPipeClient, NamedPipeServer, ServerOptions};
use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, PSECURITY_DESCRIPTOR, RevertToSelf,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, WinBuiltinAdministratorsSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_CREATE_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};

/// What the server holds of one client.
pub(crate) type ServerStream = NamedPipeServer;
/// What the client holds of the server.
pub(crate) type ClientStream = NamedPipeClient;

/// What a client may do and asks for: read and write. The plain "generic write" also contains
/// the right to create another instance of the pipe, and with that any signed-in user could
/// answer the tray app in the place of the service.
const CLIENT_RIGHTS: u32 = FILE_GENERIC_READ | (FILE_GENERIC_WRITE & !FILE_CREATE_PIPE_INSTANCE);

/// How long a client may stay silent after it connected.
const FIRST_BYTE_LIMIT: Duration = Duration::from_secs(10);

pub(crate) fn path_for(service: &str) -> PathBuf {
    PathBuf::from(format!(r"\\.\pipe\blickholm-vms-{service}"))
}

pub(crate) struct Listener {
    path: PathBuf,
    /// The instance the next client gets. One is always there, so the name is never free.
    next: NamedPipeServer,
}

impl Listener {
    pub(crate) async fn bind(path: &Path) -> io::Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            next: create(path, true)?,
        })
    }

    pub(crate) async fn accept(&mut self) -> io::Result<ServerStream> {
        let connected = self.next.connect().await;
        // Also after a failure: an instance whose client has gone already takes no other one.
        let fresh = create(&self.path, false)?;
        let stream = std::mem::replace(&mut self.next, fresh);
        connected.map(|()| stream)
    }
}

/// Creates one instance of the pipe. `first` fails when the name exists already.
fn create(path: &Path, first: bool) -> io::Result<NamedPipeServer> {
    let descriptor = Descriptor::new()?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).map_err(io::Error::other)?,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true);
    // SAFETY: the pointer is to a complete SECURITY_ATTRIBUTES. It and the descriptor it names
    // live until the end of this function, and the call keeps neither.
    unsafe {
        options.create_with_security_attributes_raw(
            path,
            std::ptr::from_mut(&mut attributes).cast::<c_void>(),
        )
    }
}

/// Who may open the pipe, in memory that Windows allocated.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn new() -> io::Result<Self> {
        // Everything for SYSTEM, the administrators and the account that made the pipe (OW, so
        // that a program run by hand can create its second instance); signed-in users read and
        // write. P: nothing is inherited.
        let text = format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;{CLIENT_RIGHTS:#x};;;IU)");
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `wide` ends with a zero and outlives the call, `descriptor` is a place for one
        // pointer, and the size is optional.
        let done = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the pointer came from the call above, which asks for LocalFree, and it is
        // freed only here.
        unsafe {
            LocalFree(self.0);
        }
    }
}

/// Whether the program at the other end runs with administrator rights. An error means that it
/// sent nothing and the connection is not worth keeping.
pub(crate) async fn caller_is_admin(pipe: &ServerStream) -> io::Result<bool> {
    // Windows can refuse to impersonate a client before something of it was read. A pipe is
    // readable once its first bytes were read into the buffer below `tokio`.
    tokio::time::timeout(FIRST_BYTE_LIMIT, pipe.readable()).await??;
    Ok(is_admin(pipe))
}

/// Never waits and never logs: between the impersonation and its end this thread acts as the
/// client.
fn is_admin(pipe: &NamedPipeServer) -> bool {
    let Some(mut administrators) = administrators_sid() else {
        return false;
    };
    let Some(_as_client) = Impersonation::begin(pipe) else {
        return false;
    };
    let Some(token) = thread_token() else {
        return false;
    };
    let mut member = 0;
    // SAFETY: the token is open for TOKEN_QUERY, the SID is complete, and `member` is a place
    // for one BOOL; all three outlive the call.
    let done = unsafe {
        CheckTokenMembership(
            token.as_raw_handle(),
            administrators.as_mut_ptr().cast::<c_void>(),
            &mut member,
        )
    };
    // The group of an administrator who is not elevated is there for denials only, and then
    // the answer is no. SYSTEM is a member.
    done != 0 && member != 0
}

/// The SID of the Administrators group, in the 68 bytes of the largest SID, aligned for one.
fn administrators_sid() -> Option<[u32; 17]> {
    let mut sid = [0_u32; 17];
    let mut size = u32::try_from(size_of_val(&sid)).ok()?;
    // SAFETY: `sid` has the `size` bytes that are said, aligned for a SID; this group needs no
    // domain.
    let done = unsafe {
        CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            null_mut(),
            sid.as_mut_ptr().cast::<c_void>(),
            &mut size,
        )
    };
    (done != 0).then_some(sid)
}

/// The token this thread impersonates with.
fn thread_token() -> Option<OwnedHandle> {
    let mut token = null_mut();
    // SAFETY: GetCurrentThread gives a constant that needs no closing, and `token` is a place
    // for one handle. The 1 opens the token with the rights of this process, because the
    // client only lets itself be identified.
    let done = unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) };
    if done == 0 {
        return None;
    }
    // SAFETY: the call succeeded, so this is an open handle that nobody else closes.
    Some(unsafe { OwnedHandle::from_raw_handle(token) })
}

/// While it lives, this thread acts as the client of a pipe; dropping it ends that in every
/// path.
struct Impersonation;

impl Impersonation {
    fn begin(pipe: &NamedPipeServer) -> Option<Self> {
        // SAFETY: the handle is open as long as `pipe` is borrowed.
        let done = unsafe { ImpersonateNamedPipeClient(pipe.as_raw_handle()) };
        (done != 0).then_some(Self)
    }
}

impl Drop for Impersonation {
    fn drop(&mut self) {
        // SAFETY: takes nothing, and changes only the token of this thread.
        if unsafe { RevertToSelf() } == 0 {
            // This thread would serve other callers with a stranger's rights. Windows documents
            // ending the process as the only answer.
            std::process::abort();
        }
    }
}

pub(crate) async fn connect(path: &Path) -> io::Result<ClientStream> {
    loop {
        // Not the client of `tokio`: it asks for more than CLIENT_RIGHTS.
        let opened = OpenOptions::new()
            .access_mode(CLIENT_RIGHTS)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            // A stranger who owns the name may learn who we are, but not act as us.
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(path);
        match opened {
            Ok(file) => {
                // SAFETY: the handle was just opened for overlapped use, and `into_raw_handle`
                // gives its ownership away.
                return unsafe { NamedPipeClient::from_raw_handle(file.into_raw_handle()) };
            }
            // Every instance is taken for the moment. The caller limits the time.
            Err(error) if error.raw_os_error() == i32::try_from(ERROR_PIPE_BUSY).ok() => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_cannot_create_an_instance() {
        assert_eq!(CLIENT_RIGHTS & FILE_CREATE_PIPE_INSTANCE, 0);
        assert_eq!(CLIENT_RIGHTS, 0x0012_019b);
    }

    #[tokio::test]
    async fn the_name_has_one_owner() {
        let path = PathBuf::from(format!(r"\\.\pipe\bh-http-win-{}", std::process::id()));
        let _first = Listener::bind(&path).await.unwrap();
        assert!(Listener::bind(&path).await.is_err());
    }
}
