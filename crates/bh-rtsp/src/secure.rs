//! RTSP inside TLS. A camera has a certificate it made itself, so it is recognised by the
//! fingerprint that was remembered at the first contact, as `bh-tls` does it for all devices.

use bh_driver::{DriverError, Fault, Step};
use bh_model::fingerprint::Fingerprint;
use bh_tls::{DeviceTlsError, TlsStream, connect_device};
use tokio::net::TcpStream;

use crate::connection::seconds;
use crate::session::{Described, connect_secure, mixed_up};
use crate::target::Target;
use crate::transport::Transport;

/// [`connect_secure`] over the first of `ways` that the camera has, whatever `target` says of the
/// transport. The next one is tried when nobody listens at the port of one, or something else
/// than encrypted RTSP does. Everything else ends it at once, above all another certificate than
/// `remembered`. An open way is never taken. [`Described::transport`] tells which one it is.
pub async fn connect_encrypted(
    target: Target,
    ways: &[Transport],
    remembered: Option<&Fingerprint>,
) -> Result<Described, DriverError> {
    let mut tries = Vec::new();
    for transport in ways.iter().copied() {
        let one = Target {
            transport,
            ..target.clone()
        };
        match connect_secure(one, remembered).await {
            Err(error) if is_not_there(error.fault()) => tries.push((transport, error)),
            done => return done,
        }
    }
    if tries.len() > 1 {
        let tries = tries.iter().map(|(way, error)| (*way, error.fault()));
        return Err(target.error(no_way(tries, remembered.is_some()), Step::Find));
    }
    let only = tries.pop().map(|(_, error)| error);
    Err(only.unwrap_or_else(|| mixed_up(&target, "encrypted RTSP without a way")))
}

/// Whether another way may still work.
fn is_not_there(fault: &Fault) -> bool {
    matches!(
        fault,
        Fault::NetPortClosed { .. }
            | Fault::NetLost { .. }
            | Fault::ProtocolOther { .. }
            | Fault::TlsLost { .. }
    )
}

/// One fault for all tries. Both kinds are tried again later: a camera that starts looks the same.
fn no_way<'a>(tries: impl Iterator<Item = (Transport, &'a Fault)>, was_encrypted: bool) -> Fault {
    let each = tries.map(|(way, fault)| {
        let name = match way {
            Transport::Https { .. } => "RTSP over HTTPS",
            _ => "RTSPS",
        };
        let why = match fault {
            Fault::NetPortClosed { port } => format!("port {port} is closed"),
            Fault::ProtocolOther { wanted, .. } => format!("it does not speak {wanted}"),
            Fault::TlsLost { reason: Some(why) } | Fault::NetLost { reason: Some(why) } => {
                why.clone()
            }
            other => other.code().to_owned(),
        };
        format!("{name} ({why})")
    });
    let each: Vec<String> = each.collect();
    let reason = Some(format!(
        "no encrypted way works, neither {}",
        each.join(" nor ")
    ));
    if was_encrypted {
        Fault::TlsLost { reason }
    } else {
        Fault::TlsRefused { reason }
    }
}

/// Encrypts a connection from its first byte. No login was sent before it, and none is sent when
/// this fails. Without `remembered` any certificate is taken: that is the first contact.
pub(crate) async fn encrypt(
    target: &Target,
    port: u16,
    stream: TcpStream,
    remembered: Option<&Fingerprint>,
) -> Result<(TlsStream, Fingerprint), Fault> {
    let limit = target.limits.connect;
    let encrypted = connect_device(stream, target.url.host(), remembered, limit).await;
    encrypted.map_err(|error| {
        bh_log::info!("{}: no encrypted RTSP: {error}", target.at.address);
        refused(error, port)
    })
}

fn refused(error: DeviceTlsError, port: u16) -> Fault {
    match error {
        DeviceTlsError::OtherCertificate { expected, shown } => {
            Fault::TlsChanged { expected, shown }
        }
        DeviceTlsError::TimedOut { limit } => Fault::TimeoutTls {
            asked: format!("TLS on port {port}"),
            seconds: seconds(limit),
        },
        DeviceTlsError::NotTls => Fault::ProtocolOther {
            wanted: format!("TLS on port {port}"),
            found: "something that is not TLS. Perhaps it has no secure RTSP: turn it on in the \
                    camera, or choose another transport"
                .to_owned(),
        },
        DeviceTlsError::Refused { said } => Fault::TlsLost {
            reason: Some(format!("what answers on port {port} is not TLS ({said})")),
        },
        DeviceTlsError::TooOld { said } => Fault::TlsTooOld {
            offered: vec![said],
        },
        DeviceTlsError::Failed { said } => Fault::TlsRefused { reason: Some(said) },
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn each_failure_has_its_code() {
        let print = |byte: &str| Fingerprint::parse(&byte.repeat(32)).unwrap();
        let said = || "TLS 1.0".to_owned();
        for (error, code) in [
            (
                DeviceTlsError::TimedOut {
                    limit: Duration::from_secs(5),
                },
                "driver.timeout.tls",
            ),
            (DeviceTlsError::NotTls, "driver.protocol.other"),
            (DeviceTlsError::Refused { said: said() }, "driver.tls.lost"),
            (
                DeviceTlsError::OtherCertificate {
                    expected: print("ab"),
                    shown: print("cd"),
                },
                "driver.tls.changed",
            ),
            (
                DeviceTlsError::TooOld { said: said() },
                "driver.tls.too_old",
            ),
            (
                DeviceTlsError::Failed { said: said() },
                "driver.tls.refused",
            ),
        ] {
            assert_eq!(refused(error, 322).code(), code);
        }
    }
}
