//! What is different on Windows: the service manager calls into the program, is told every state,
//! and says how a service is.

// The macro `define_windows_service!` writes an `unsafe` block into this module: it reads the
// arguments Windows passes to the service main function. Nothing else here is unsafe.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError, mpsc};
use std::time::Duration;

use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown};
use windows_service::service::{
    ServiceAccess, ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState,
    ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

use crate::runner::{self, FAILED_EXIT_CODE, Phase, REST_WITHIN, STOP_WITHIN, Service};
use crate::{ServiceError, Spec, State, Stop};

/// ERROR_FAILED_SERVICE_CONTROLLER_CONNECT: the service manager did not start this process.
const NOT_STARTED_BY_MANAGER: i32 = 1063;

/// ERROR_SERVICE_DOES_NOT_EXIST.
const NO_SUCH_SERVICE: i32 = 1060;

/// What a pending state may take beyond the limits of `runner`: the log, a busy computer.
const MARGIN: Duration = Duration::from_secs(8);

/// What `service_main` needs from `under_manager`.
struct Handover {
    spec: Spec,
    service: Service,
    outcome: mpsc::Sender<Result<(), ServiceError>>,
}

/// Windows calls the service main function through a plain function pointer, on a thread of its
/// own, and passes only text. A closure cannot travel that way, so it waits here to be fetched.
static HANDOVER: Mutex<Option<Handover>> = Mutex::new(None);

/// The stop of the one service of this process, for `on_control`.
static STOP: OnceLock<Stop> = OnceLock::new();

/// Whether the service manager asked for the stop, and not the service itself.
static STOPPED_BY_MANAGER: AtomicBool = AtomicBool::new(false);

define_windows_service!(ffi_service_main, service_main);

/// Runs the service under the service manager, which must have started this process.
pub(crate) fn under_manager(spec: Spec, service: Service) -> Result<(), ServiceError> {
    let (outcome, ended) = mpsc::channel();
    *HANDOVER.lock().unwrap_or_else(PoisonError::into_inner) = Some(Handover {
        spec,
        service,
        outcome,
    });
    // Blocks until the service has told "stopped".
    service_dispatcher::start(spec.name, ffi_service_main).map_err(|error| {
        if os_code(&error) == Some(NOT_STARTED_BY_MANAGER) {
            ServiceError::NotUnderServiceManager(spec.name)
        } else {
            ServiceError::ServiceManager(reason(&error))
        }
    })?;
    // `service_main` sends before it tells "stopped", so the outcome is there.
    ended.try_recv().unwrap_or_else(|_| {
        Err(ServiceError::ServiceManager(
            "the service ended without a result".to_owned(),
        ))
    })
}

fn service_main(_arguments: Vec<OsString>) {
    let handover = HANDOVER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    let Some(Handover {
        spec,
        service,
        outcome,
    }) = handover
    else {
        return;
    };
    let stop = STOP.get_or_init(Stop::new);
    let handle = match service_control_handler::register(spec.name, on_control) {
        Ok(handle) => handle,
        Err(error) => {
            // Without the handle no state can be told, and the dispatcher would wait for one.
            runner::conclude(&spec, &Err(ServiceError::ServiceManager(reason(&error))));
            std::process::exit(i32::from(FAILED_EXIT_CODE));
        }
    };
    let tell = |state: ServiceState, exit_code: ServiceExitCode| -> bool {
        let told = handle.set_service_status(status(state, exit_code));
        if let Err(error) = &told {
            bh_log::warn!(
                "The service manager did not take a state: {}",
                reason(error)
            );
        }
        told.is_ok()
    };

    tell(ServiceState::StartPending, ServiceExitCode::NO_ERROR);
    let tell_phase = |phase: Phase| {
        let state = match phase {
            Phase::Running => ServiceState::Running,
            Phase::Stopping => ServiceState::StopPending,
        };
        tell(state, ServiceExitCode::NO_ERROR);
    };
    let result = runner::drive(service, stop, false, &tell_phase, STOP_WITHIN);

    // After "stopped" the process can end at any moment: log and result come first.
    runner::conclude(&spec, &result);
    let code = exit_code(result.is_ok(), STOPPED_BY_MANAGER.load(Ordering::SeqCst));
    // The receiver lives in `under_manager`, which waits for the "stopped" below.
    let _ = outcome.send(result);
    if !tell(ServiceState::Stopped, code) {
        // The dispatcher would never return.
        bh_log::flush();
        std::process::exit(i32::from(FAILED_EXIT_CODE));
    }
}

/// Answers the service manager.
///
/// A plain function that captures nothing, and it has to stay one: windows-service 0.8.1 frees
/// the memory of the handler after the first Stop or Shutdown, but Windows can still call it
/// afterwards (Interrogate always). A function has no memory of its own to free.
fn on_control(control: ServiceControl) -> ServiceControlHandlerResult {
    match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            STOPPED_BY_MANAGER.store(true, Ordering::SeqCst);
            if let Some(stop) = STOP.get() {
                stop.request();
            }
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    }
}

fn status(state: ServiceState, exit_code: ServiceExitCode) -> ServiceStatus {
    let pending = matches!(
        state,
        ServiceState::StartPending | ServiceState::StopPending
    );
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code,
        checkpoint: u32::from(pending),
        wait_hint: if pending {
            STOP_WITHIN + REST_WITHIN + MARGIN
        } else {
            Duration::ZERO
        },
        process_id: None,
    }
}

/// An error makes Windows run the failure actions, which start the service again. After a stop
/// the service manager asked for that would undo what a person has just done, so the error is
/// then only in the log.
fn exit_code(ended_well: bool, stopped_by_manager: bool) -> ServiceExitCode {
    if ended_well || stopped_by_manager {
        ServiceExitCode::NO_ERROR
    } else {
        ServiceExitCode::ServiceSpecific(u32::from(FAILED_EXIT_CODE))
    }
}

/// Requests the stop at the first Ctrl+C or Ctrl+Break, or when the console is closed or the
/// computer shuts down. The task ends with the runtime.
pub(crate) fn listen(stop: &Stop) -> io::Result<()> {
    let mut interrupt = ctrl_c()?;
    let mut pause = ctrl_break()?;
    let mut close = ctrl_close()?;
    let mut shutdown = ctrl_shutdown()?;
    let stop = stop.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = pause.recv() => {}
            _ = close.recv() => {}
            _ = shutdown.recv() => {}
        }
        stop.request();
    });
    Ok(())
}

pub(crate) fn query(spec: &Spec) -> State {
    match ask(spec.name) {
        Ok(state) => state_of(state),
        Err(error) if os_code(&error) == Some(NO_SUCH_SERVICE) => State::NotInstalled,
        Err(_) => State::Unknown,
    }
}

/// With the rights every user has.
fn ask(name: &str) -> windows_service::Result<ServiceState> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = manager.open_service(name, ServiceAccess::QUERY_STATUS)?;
    Ok(service.query_status()?.current_state)
}

fn state_of(state: ServiceState) -> State {
    match state {
        ServiceState::Running => State::Running,
        ServiceState::Stopped => State::Stopped,
        ServiceState::StartPending => State::Starting,
        ServiceState::StopPending => State::Stopping,
        // Our services do not accept a pause.
        ServiceState::ContinuePending | ServiceState::PausePending | ServiceState::Paused => {
            State::Unknown
        }
    }
}

fn os_code(error: &windows_service::Error) -> Option<i32> {
    match error {
        windows_service::Error::Winapi(why) => why.raw_os_error(),
        _ => None,
    }
}

/// The crate's own text for a Windows error leaves out which one it was.
fn reason(error: &windows_service::Error) -> String {
    match error {
        windows_service::Error::Winapi(why) => why.to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use windows_service::service::{ServiceControlAccept, ServiceExitCode, ServiceState};

    use super::{STOP_WITHIN, exit_code, on_control, state_of, status};
    use crate::State;

    #[test]
    fn the_state_of_windows_is_read() {
        assert_eq!(state_of(ServiceState::Running), State::Running);
        assert_eq!(state_of(ServiceState::Stopped), State::Stopped);
        assert_eq!(state_of(ServiceState::StartPending), State::Starting);
        assert_eq!(state_of(ServiceState::StopPending), State::Stopping);
        assert_eq!(state_of(ServiceState::Paused), State::Unknown);
    }

    #[test]
    fn only_a_failure_nobody_asked_for_is_an_error_code() {
        assert_eq!(exit_code(true, false), ServiceExitCode::Win32(0));
        assert_eq!(exit_code(false, false), ServiceExitCode::ServiceSpecific(1));
        assert_eq!(exit_code(false, true), ServiceExitCode::Win32(0));
    }

    #[test]
    fn a_running_service_can_be_stopped_and_a_stopping_one_has_time() {
        let running = status(ServiceState::Running, ServiceExitCode::NO_ERROR);
        let both = ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN;
        assert_eq!(running.controls_accepted, both);
        assert_eq!((running.checkpoint, running.wait_hint), (0, Duration::ZERO));
        let stopping = status(ServiceState::StopPending, ServiceExitCode::NO_ERROR);
        assert_eq!(stopping.controls_accepted, ServiceControlAccept::empty());
        assert!(stopping.wait_hint > STOP_WITHIN);
    }

    /// Why: see `on_control`.
    #[test]
    fn the_control_handler_has_no_memory_of_its_own() {
        assert_eq!(std::mem::size_of_val(&on_control), 0);
    }
}
