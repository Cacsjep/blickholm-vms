//! One way for every Blickholm service to run: under the Windows service manager, under systemd
//! on Linux, or by hand in a console, with one way to be told to stop. It may use `bh-log`,
//! `tokio` and, on Windows, `windows-service`, and it is the only crate that names the last one.
//!
//! A program calls [`run`] with a closure that gets a [`Stop`] and returns when the stop came:
//!
//! ```no_run
//! use bh_service::{Mode, ServiceError, Spec, Stop, run};
//!
//! const SPEC: Spec =
//!     Spec { name: "BlickholmManagement", display: "Blickholm VMS Management Server" };
//!
//! fn main() -> Result<(), ServiceError> {
//!     let by_manager = std::env::args().any(|argument| argument == "--service");
//!     let mode = if by_manager { Mode::Service } else { Mode::Console };
//!     run(SPEC, mode, |stop: Stop| async move {
//!         stop.wait().await;
//!         Ok(())
//!     })
//! }
//! ```
//!
//! What differs between the systems is in `windows.rs` and `unix.rs`, behind the same three
//! functions: `under_manager`, `listen` and `query`.

mod error;
mod runner;
mod stop;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use crate::unix as platform;
#[cfg(windows)]
use crate::windows as platform;

pub use crate::error::ServiceError;
pub use crate::stop::Stop;

/// Which service this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// The name at the service manager, for example `BlickholmManagement`. On Linux the unit is
    /// made from it: `blickholm-management.service`.
    pub name: &'static str,
    /// The name a person reads, for example `Blickholm VMS Management Server`.
    pub display: &'static str,
}

/// Who started the program. On Linux both are the same: systemd runs the program in the
/// foreground (`Type=exec`) and stops it with SIGTERM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Started by hand.
    Console,
    /// Started by the Windows service manager; the installer passes `--service`.
    Service,
}

/// What the service manager says about a service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    /// Installed and not running, also after a failure.
    Stopped,
    Starting,
    Stopping,
    NotInstalled,
    /// The service manager gave no answer, or one that fits none of the others.
    Unknown,
}

/// The exit code of a service that wants to be started again, see [`exit_for_restart`].
pub const RESTART_EXIT_CODE: i32 = 75;

/// Runs `service` to its end, on a runtime made for it, and tells the service manager about it.
///
/// `service` returns when its [`Stop`] completes. It gets 20 seconds for that; then the log says
/// that it did not return, and the process ends without it. When the window of a Windows console
/// is closed, Windows itself ends the process after about 5 seconds.
///
/// "Running" is told as soon as `service` is started, not when it is ready to answer.
///
/// - `service` returned `Ok`: so does this function, and `main` returns.
/// - `service` returned an error, panicked, or did not return in time: this is logged and **the
///   process ends here** with an exit code other than 0, so that the service manager starts the
///   service again. Only a stop the Windows service manager asked for ends without an error code
///   there: Windows would otherwise start again what a person has just stopped.
/// - `service` was never started: this function returns the error, and `main` shows it and ends
///   with an exit code other than 0.
pub fn run<F, Fut>(spec: Spec, mode: Mode, service: F) -> Result<(), ServiceError>
where
    F: FnOnce(Stop) -> Fut + Send + 'static,
    Fut: Future<Output = Result<(), String>> + Send + 'static,
{
    runner::run(spec, mode, runner::boxed(service))
}

/// Ends the process so that the service manager starts it again: flushes the log and exits with
/// [`RESTART_EXIT_CODE`].
///
/// Both installers tell the service manager to start the service again after an exit that is not
/// 0 (Windows: failure actions; systemd: `Restart=on-failure`). Started by hand in a console, the
/// program just ends.
///
/// Nothing is unwound and no other task is waited for: finish what must be finished first.
pub fn exit_for_restart() -> ! {
    bh_log::flush();
    std::process::exit(RESTART_EXIT_CODE)
}

/// Asks the service manager how the service is, without administrator rights.
///
/// It blocks the thread for a moment, on Linux for at most 3 seconds.
pub fn query(spec: &Spec) -> State {
    platform::query(spec)
}
