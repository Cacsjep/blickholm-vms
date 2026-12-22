//! RTSP inside TLS. A camera has a certificate it made itself, so it is recognised by the
//! fingerprint that was remembered at the first contact, as `bh-tls` does it for all devices.

use bh_driver::Fault;
use bh_model::fingerprint::Fingerprint;
use bh_tls::{DeviceTlsError, TlsStream, connect_device};
use tokio::net::TcpStream;

use crate::connection::seconds;
use crate::target::Target;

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
            reason: Some(format!(
                "what answers on port {port}, the one for secure RTSP, is not TLS ({said})"
            )),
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
