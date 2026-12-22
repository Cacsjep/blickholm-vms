//! Common failures as faults, so that every driver names them the same.

use std::io::{self, ErrorKind};
use std::time::Duration;

use crate::fault::Fault;

/// Why no connection could be opened to a port.
pub fn connect_fault(error: &io::Error, port: u16, waited: Duration) -> Fault {
    match error.kind() {
        ErrorKind::ConnectionRefused => Fault::NetPortClosed { port },
        ErrorKind::TimedOut => Fault::TimeoutConnect {
            port,
            seconds: whole_seconds(waited),
        },
        _ => io_fault(error, "connect", waited),
    }
}

/// Why an open connection failed while the device was asked something. A wait that ran out is
/// `TimeoutRead`; the steps with a code of their own make it themselves.
pub fn io_fault(error: &io::Error, asked: &str, waited: Duration) -> Fault {
    match error.kind() {
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown => {
            Fault::NetUnreachable
        }
        ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe
        | ErrorKind::NotConnected
        | ErrorKind::UnexpectedEof => Fault::NetLost {
            reason: Some(error.to_string()),
        },
        ErrorKind::TimedOut => Fault::TimeoutRead {
            asked: asked.to_owned(),
            seconds: whole_seconds(waited),
        },
        _ => Fault::Unexpected {
            asked: asked.to_owned(),
            answer: error.to_string(),
        },
    }
}

/// What a status means that HTTP and RTSP share; `None` for one that needs more knowledge. A
/// 401 that only asks for the first sign-in is not a failure and does not come here. `user` is
/// the one the question was signed with.
pub fn status_fault(status: u16, reason: &str, asked: &str, user: Option<&str>) -> Option<Fault> {
    let said = || Some(format!("{status} {reason}").trim().to_owned());
    Some(match (status, user) {
        (401, None) => Fault::AuthMissing,
        (401, Some(user)) => Fault::AuthWrongPassword {
            user: user.to_owned(),
        },
        (403, _) => Fault::AuthRightMissing {
            user: user.map(str::to_owned),
            asked: asked.to_owned(),
            right: None,
        },
        (503, _) => Fault::DeviceBusy { reason: said() },
        (500, _) => Fault::DeviceFault { reason: said() },
        _ => return None,
    })
}

fn whole_seconds(time: Duration) -> u32 {
    u32::try_from(time.as_secs()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAITED: Duration = Duration::from_secs(5);

    #[test]
    fn failures_of_the_system_have_their_codes() {
        for (kind, connecting, asking) in [
            (
                ErrorKind::ConnectionRefused,
                "driver.net.port_closed",
                "driver.unexpected",
            ),
            (
                ErrorKind::HostUnreachable,
                "driver.net.unreachable",
                "driver.net.unreachable",
            ),
            (
                ErrorKind::ConnectionReset,
                "driver.net.lost",
                "driver.net.lost",
            ),
            (
                ErrorKind::TimedOut,
                "driver.timeout.connect",
                "driver.timeout.read",
            ),
            (
                ErrorKind::OutOfMemory,
                "driver.unexpected",
                "driver.unexpected",
            ),
        ] {
            let error = io::Error::from(kind);
            assert_eq!(connect_fault(&error, 554, WAITED).code(), connecting);
            assert_eq!(io_fault(&error, "OPTIONS", WAITED).code(), asking);
        }
    }

    #[test]
    fn a_status_has_its_code() {
        let code = |status, user| status_fault(status, "", "x", user).map(|fault| fault.code());
        assert_eq!(code(401, None), Some("driver.auth.missing"));
        assert_eq!(code(401, Some("vms")), Some("driver.auth.wrong_password"));
        assert_eq!(code(403, Some("vms")), Some("driver.auth.right_missing"));
        assert_eq!(code(503, None), Some("driver.device.busy"));
        assert_eq!(code(500, None), Some("driver.device.fault"));
        assert_eq!(code(404, None), None);
        assert_eq!(code(200, None), None);
    }
}
