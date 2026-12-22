//! The way to a camera: HTTPS where it has it. A camera that was reached so once is never asked
//! over HTTP again, because whoever stands in between would only have to block HTTPS to get there.

use std::time::Duration;

use bh_driver::{CONNECT_LIMIT, Fault};
use bh_tls::{DeviceTlsError, connect_device};

use crate::address::{Door, HTTP_PORT, HTTPS_PORT, Lock};
use crate::camera::Target;
use crate::fault::Failure;
use crate::http::{open, tls_fault};

/// For a try that has another way behind it.
const TRY_LIMIT: Duration = Duration::from_secs(2);

/// The ports a camera has when nobody chose one: HTTPS and HTTP.
#[derive(Clone, Copy)]
pub(crate) struct Usual {
    pub https: u16,
    pub http: u16,
}

pub(crate) struct Look {
    pub door: Door,
    /// What was wrong with HTTPS. It is the error when nothing answers over HTTP either.
    pub problem: Option<Fault>,
}

fn http(port: u16, why: String) -> Door {
    let lock = Lock::Open(why);
    Door { port, lock }
}

pub(crate) async fn find(target: &Target) -> Result<Look, Failure> {
    let usual = Usual {
        https: HTTPS_PORT,
        http: HTTP_PORT,
    };
    look(target, usual).await
}

/// Makes one handshake and sends nothing. The certificate shown now is the one that every
/// connection after it has to show.
pub(crate) async fn look(target: &Target, usual: Usual) -> Result<Look, Failure> {
    let was_encrypted = target.was_encrypted();
    if target.port == Some(usual.http) && !was_encrypted {
        let why = format!("port {} was chosen, which is the one for HTTP", usual.http);
        let door = http(usual.http, why);
        return Ok(Look {
            door,
            problem: None,
        });
    }
    let port = target.port.unwrap_or(usual.https);
    let is_guess = target.port.is_none() && !was_encrypted;
    let limit = if is_guess { TRY_LIMIT } else { CONNECT_LIMIT };
    let tcp = match open(&target.host, port, limit).await {
        Ok(tcp) => tcp,
        Err(fault) if is_guess && is_silent(&fault) => {
            let why = format!("nothing answers at its port for HTTPS, {port}");
            let door = http(usual.http, why);
            return Ok(Look {
                door,
                problem: None,
            });
        }
        Err(Fault::NetPortClosed { .. }) if was_encrypted => {
            let reason = Some(format!("its port {port} is closed"));
            return Err(Failure::new(Fault::TlsLost { reason }));
        }
        Err(fault) => return Err(Failure::new(fault)),
    };
    // On 443 a slow camera gets its time; elsewhere a server for HTTP may just wait for more.
    let is_https = was_encrypted || port == usual.https;
    let limit = if is_https { CONNECT_LIMIT } else { TRY_LIMIT };
    let shaken = connect_device(tcp, &target.host, target.certificate.as_ref(), limit).await;
    let error = match shaken {
        Ok((_, shown)) => {
            let lock = Lock::Encrypted(shown);
            let door = Door { port, lock };
            return Ok(Look {
                door,
                problem: None,
            });
        }
        Err(error) => error,
    };
    bh_log::info!("{}: no HTTPS on port {port}: {error}", target.host);
    let why = match &error {
        DeviceTlsError::NotTls => format!("it does not speak TLS on port {port}"),
        DeviceTlsError::TimedOut { .. } => format!("it does not answer to TLS on port {port}"),
        DeviceTlsError::TooOld { said } if is_guess => {
            format!("its encryption is too old to be safe ({said})")
        }
        _ => return Err(Failure::new(tls_fault(error, port, was_encrypted))),
    };
    let fault = tls_fault(error, port, was_encrypted);
    if is_guess {
        Ok(Look {
            door: http(usual.http, why),
            problem: Some(fault),
        })
    } else if is_https {
        Err(Failure::new(fault))
    } else {
        Ok(Look {
            door: http(port, why),
            problem: None,
        })
    }
}

/// HTTP, when nobody chose a port and what answers over HTTPS is something else than ONVIF.
pub(crate) fn instead(target: &Target, now: &Door, fault: &Fault) -> Option<Door> {
    let is_guess = target.port.is_none() && !target.was_encrypted();
    let is_other = matches!(fault, Fault::ProtocolOther { .. });
    (is_guess && is_other && now.certificate().is_some())
        .then(|| http(HTTP_PORT, "it does not speak ONVIF over HTTPS".to_owned()))
}

/// Nothing answers there.
pub(crate) fn is_silent(fault: &Fault) -> bool {
    matches!(
        fault,
        Fault::NetPortClosed { .. } | Fault::NetUnreachable | Fault::TimeoutConnect { .. }
    )
}
