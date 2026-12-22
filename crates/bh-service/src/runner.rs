//! Running a service from its start to its end: the part that is the same on both systems.

use std::pin::Pin;
use std::time::Duration;

use tokio::runtime::Builder;
use tokio::task::JoinError;
use tokio::time::timeout;

use crate::{Mode, ServiceError, Spec, Stop, platform};

/// How long the service may take to return after the stop was requested.
pub(crate) const STOP_WITHIN: Duration = Duration::from_secs(20);

/// How long tasks and blocking calls the service left behind may take after that.
pub(crate) const REST_WITHIN: Duration = Duration::from_secs(2);

/// The exit code of a service that failed.
pub(crate) const FAILED_EXIT_CODE: u8 = 1;

pub(crate) type Running = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// A service as this crate passes it around. Boxed, so that everything behind `run` is compiled
/// once, here, and not again in every service.
pub(crate) type Service = Box<dyn FnOnce(Stop) -> Running + Send>;

/// What the service manager is told while the service runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Running,
    Stopping,
}

pub(crate) fn boxed<F, Fut>(service: F) -> Service
where
    F: FnOnce(Stop) -> Fut + Send + 'static,
    Fut: Future<Output = Result<(), String>> + Send + 'static,
{
    Box::new(move |stop: Stop| -> Running { Box::pin(service(stop)) })
}

/// `outcome`, and the end of the process when the service itself failed. Apart from it, because
/// a test does not survive `exit`.
pub(crate) fn run(spec: Spec, mode: Mode, service: Service) -> Result<(), ServiceError> {
    let outcome = outcome(spec, mode, service);
    if let Err(error) = &outcome
        && error.is_after_start()
    {
        std::process::exit(i32::from(FAILED_EXIT_CODE));
    }
    outcome
}

fn outcome(spec: Spec, mode: Mode, service: Service) -> Result<(), ServiceError> {
    match mode {
        Mode::Console => in_foreground(&spec, service),
        Mode::Service => platform::under_manager(spec, service),
    }
}

/// Runs the service in this console, or under systemd, until it ends or a signal stops it.
pub(crate) fn in_foreground(spec: &Spec, service: Service) -> Result<(), ServiceError> {
    let outcome = drive(service, &Stop::new(), true, &|_| {}, STOP_WITHIN);
    conclude(spec, &outcome);
    outcome
}

/// The last lines of the log, on the disk before the process can end.
pub(crate) fn conclude(spec: &Spec, outcome: &Result<(), ServiceError>) {
    match outcome {
        Ok(()) => bh_log::info!("{} has stopped.", spec.display),
        Err(error) => bh_log::error!("{}: {error}", spec.display),
    }
    bh_log::flush();
}

/// Makes the runtime, runs the service on it and takes it down again. `signals`: whether Ctrl+C
/// and the like request the stop. `tell` hears of each phase once, in order.
pub(crate) fn drive(
    service: Service,
    stop: &Stop,
    signals: bool,
    tell: &dyn Fn(Phase),
    within: Duration,
) -> Result<(), ServiceError> {
    let runtime = Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(ServiceError::Runtime)?;
    let outcome = runtime.block_on(supervise(service, stop, signals, tell, within));
    // Dropping the runtime would wait without a limit for a call that blocks.
    runtime.shutdown_timeout(REST_WITHIN);
    outcome
}

async fn supervise(
    service: Service,
    stop: &Stop,
    signals: bool,
    tell: &dyn Fn(Phase),
    within: Duration,
) -> Result<(), ServiceError> {
    if signals {
        platform::listen(stop).map_err(ServiceError::Signals)?;
    }
    tell(Phase::Running);
    let own = stop.clone();
    // A task of its own: a service that panics or blocks its thread does not take the time limit
    // and the report to the service manager with it.
    let mut task = tokio::spawn(async move { service(own).await });
    let early = tokio::select! {
        biased;
        joined = &mut task => Some(joined),
        () = stop.wait() => None,
    };
    tell(Phase::Stopping);
    let joined = match early {
        Some(joined) => joined,
        None => match timeout(within, &mut task).await {
            Ok(joined) => joined,
            Err(_) => {
                task.abort();
                return Err(ServiceError::StopTimeout);
            }
        },
    };
    match joined {
        Ok(Ok(())) => Ok(()),
        Ok(Err(sentence)) => Err(ServiceError::Failed(sentence)),
        Err(error) => Err(ServiceError::Panicked(panic_message(error))),
    }
}

fn panic_message(error: JoinError) -> String {
    match error.try_into_panic() {
        Ok(payload) => {
            if let Some(text) = payload.downcast_ref::<&str>() {
                (*text).to_owned()
            } else if let Some(text) = payload.downcast_ref::<String>() {
                text.clone()
            } else {
                "it gave no message".to_owned()
            }
        }
        Err(error) => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use super::{Phase, Service, boxed, drive, outcome};
    use crate::{Mode, ServiceError, Spec, Stop};

    const SPEC: Spec = Spec {
        name: "BlickholmTest",
        display: "Blickholm VMS Test",
    };

    /// Runs the service without signals and gives back its end and the phases that were told.
    fn driven(service: Service, stop: &Stop) -> (Result<(), ServiceError>, Vec<Phase>) {
        let phases = RefCell::new(Vec::new());
        let tell = |phase| phases.borrow_mut().push(phase);
        let ended = drive(service, stop, false, &tell, Duration::from_millis(100));
        (ended, phases.take())
    }

    #[test]
    fn a_service_that_returns_ends_well_in_a_console() {
        assert!(crate::run(SPEC, Mode::Console, |_stop| async { Ok(()) }).is_ok());
    }

    #[test]
    fn the_error_of_a_service_comes_back_from_a_console() {
        let service = boxed(|_stop| async { Err("No database.".to_owned()) });
        let ended = outcome(SPEC, Mode::Console, service);
        assert!(matches!(&ended, Err(ServiceError::Failed(text)) if text == "No database."));
        assert!(ended.is_err_and(|error| error.is_after_start()));
    }

    #[test]
    fn a_stop_ends_the_service_and_each_phase_is_told_once() {
        let stop = Stop::new();
        stop.request();
        let service = boxed(|stop: Stop| async move {
            stop.wait().await;
            Ok(())
        });
        let (ended, phases) = driven(service, &stop);
        assert!(ended.is_ok());
        assert_eq!(phases, [Phase::Running, Phase::Stopping]);
    }

    #[test]
    fn an_error_after_the_stop_is_not_lost() {
        let service = boxed(|stop: Stop| async move {
            stop.request();
            tokio::time::sleep(Duration::from_millis(10)).await;
            Err("Not saved.".to_owned())
        });
        let (ended, _) = driven(service, &Stop::new());
        assert!(matches!(ended, Err(ServiceError::Failed(text)) if text == "Not saved."));
    }

    #[test]
    fn a_service_that_ignores_the_stop_is_ended() {
        let service = boxed(|stop: Stop| async move {
            stop.request();
            std::future::pending::<Result<(), String>>().await
        });
        let (ended, phases) = driven(service, &Stop::new());
        assert!(matches!(ended, Err(ServiceError::StopTimeout)));
        assert_eq!(phases, [Phase::Running, Phase::Stopping]);
    }

    #[test]
    fn a_panic_becomes_an_error() {
        async fn broken() -> Result<(), String> {
            panic!("broken")
        }
        let (ended, phases) = driven(boxed(|_stop| broken()), &Stop::new());
        assert!(matches!(ended, Err(ServiceError::Panicked(text)) if text == "broken"));
        assert_eq!(phases, [Phase::Running, Phase::Stopping]);
    }
}
