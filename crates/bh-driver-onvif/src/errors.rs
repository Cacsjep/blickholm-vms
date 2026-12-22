//! What failed in `bh-onvif` as an error of the contract: with its step and its place.

use std::time::Duration;

use bh_driver::{At, Call, DriverError, Fault, Function, Missing, Step};
use bh_onvif::Failure;
use tokio::time::timeout;

pub(crate) fn error(failure: Failure, step: Step, at: &At) -> DriverError {
    DriverError::new(failure.fault, step, at).with_detail(&failure.detail)
}

/// Ends a step with the limit of its call.
pub(crate) async fn within<T>(
    call: Call<'_>,
    asked: &str,
    step: Step,
    work: impl Future<Output = Result<T, DriverError>>,
) -> Result<T, DriverError> {
    // The limits inside are often the same and say more, so they come first.
    let grace = Duration::from_millis(200);
    let done = timeout(call.limit.saturating_add(grace), work).await;
    done.unwrap_or_else(|_| {
        let (asked, seconds) = (asked.to_owned(), seconds(call.limit));
        let fault = match step {
            Step::SignIn => Fault::TimeoutSignIn { asked, seconds },
            _ => Fault::TimeoutRead { asked, seconds },
        };
        Err(DriverError::new(fault, step, call.at))
    })
}

pub(crate) fn seconds(time: Duration) -> u32 {
    u32::try_from(time.as_secs()).unwrap_or(u32::MAX)
}

/// The step in which signing in failed: `bh-onvif` does them all in one call.
pub(crate) fn step_of(fault: &Fault) -> Step {
    match fault {
        Fault::NetUnreachable
        | Fault::NetNameUnknown { .. }
        | Fault::NetPortClosed { .. }
        | Fault::NetLost { .. }
        | Fault::TimeoutConnect { .. } => Step::Find,
        Fault::TimeoutTls { .. }
        | Fault::TlsRequired
        | Fault::TlsTooOld { .. }
        | Fault::TlsChanged { .. }
        | Fault::TlsLost { .. }
        | Fault::TlsRefused { .. } => Step::Secure,
        Fault::ProtocolOther { .. } | Fault::ProtocolOff { .. } => Step::Identify,
        Fault::TimeoutSignIn { .. } => Step::SignIn,
        fault if is_sign_in(fault) => Step::SignIn,
        _ => Step::ReadDevice,
    }
}

/// The camera wants another login, or none was given. A missing right is not one of these.
pub(crate) fn is_sign_in(fault: &Fault) -> bool {
    matches!(
        fault,
        Fault::AuthMissing
            | Fault::AuthWrongPassword { .. }
            | Fault::AuthLocked { .. }
            | Fault::AuthClock { .. }
            | Fault::AuthMethod { .. }
            | Fault::AuthWeaker { .. }
    )
}

/// A part a camera may lack. One that answers "no", or with nothing, lacks the function; only a
/// camera that could not be asked is an error.
pub(crate) fn optional<T>(
    asked: Result<Vec<T>, Failure>,
    function: Function,
    missing: &mut Vec<Missing>,
) -> Result<Vec<T>, Failure> {
    let why = match asked {
        Ok(found) if found.is_empty() => Fault::FunctionMissing { function },
        Ok(found) => return Ok(found),
        Err(failure) => match failure.fault {
            Fault::AuthRightMissing { .. } => failure.fault,
            _ if failure.is_answer() => {
                bh_log::debug!("no {function}: {failure}");
                Fault::FunctionMissing { function }
            }
            _ => return Err(failure),
        },
    };
    missing.push(Missing { function, why });
    Ok(Vec::new())
}

/// Something the camera was told to do. What it refuses is `action.refused`.
pub(crate) fn action(mut failure: Failure, action: &str) -> Failure {
    let reason = match &failure.fault {
        Fault::DeviceFault { reason } => reason.clone(),
        Fault::Unexpected { answer, .. } => Some(answer.clone()),
        _ => return failure,
    };
    failure.fault = Fault::ActionRefused {
        action: action.to_owned(),
        reason,
    };
    failure
}
