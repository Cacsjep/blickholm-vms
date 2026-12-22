//! The encrypted connection to a device, for example a camera (RTSP or HTTP over TLS). A device
//! has a certificate it made itself or got at the factory, so it is recognised like one of our
//! services: by the fingerprint, remembered at the first contact.

use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::Duration;
use std::{fmt, io};

use bh_model::fingerprint::Fingerprint;
use rustls::client::Resumption;
use rustls::pki_types::ServerName;
use rustls::{AlertDescription, ClientConfig, Error, PeerIncompatible};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use crate::client::unused_name;
use crate::stream::TlsStream;
use crate::verify::provider;

use check::DeviceCheck;
use first::{First, Watched};

mod check;
mod first;
#[cfg(test)]
mod tests;

/// The first byte of every TLS message: from "change cipher spec" to "heartbeat". No text starts
/// with one of them.
const TLS_RECORDS: RangeInclusive<u8> = 0x14..=0x18;

/// Why there is no encrypted connection to a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceTlsError {
    /// The handshake did not end within the time limit.
    TimedOut { limit: Duration },
    /// The device answered with something that is not TLS, or closed the connection without an
    /// answer. A few very old devices do the latter when they find no version in common. Only
    /// without a remembered fingerprint; somebody in the path can cause it.
    NotTls,
    /// Like `NotTls`, but the fingerprint of the device is remembered, so it did speak TLS here
    /// before. The caller must not fall back to an unencrypted connection: somebody in the path
    /// who wants exactly that can cause this answer.
    Refused { said: String },
    /// The device showed another certificate than the remembered one.
    OtherCertificate {
        expected: Fingerprint,
        shown: Fingerprint,
    },
    /// The device offers only versions, ciphers or keys that are no longer safe.
    TooOld { said: String },
    /// Anything else.
    Failed { said: String },
}

impl fmt::Display for DeviceTlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TimedOut { limit } => write!(
                f,
                "The device did not finish the encrypted handshake within {limit:?}: check that the port is the one for encrypted connections and that the device is not overloaded."
            ),
            Self::NotTls => f.write_str(
                "The device does not speak TLS on this port: check the port, and that encryption is switched on in the device.",
            ),
            Self::Refused { said } => write!(
                f,
                "The device is known for its encrypted connection, but it did not answer with TLS ({said}): check that encryption is still switched on in the device and that nobody stands between; no unencrypted connection is made instead."
            ),
            Self::OtherCertificate { expected, shown } => write!(
                f,
                "The device showed the certificate {shown}, but {expected} is remembered for it: if the device was exchanged, reset or given a new certificate, accept the new one, otherwise do not trust it."
            ),
            Self::TooOld { said } => write!(
                f,
                "The encryption of the device is too old to be safe ({said}): update its firmware or give it a new certificate; TLS 1.2 or 1.3 and an RSA key of at least 2048 bits are needed."
            ),
            Self::Failed { said } => write!(
                f,
                "The encrypted connection to the device could not be made ({said}): check the certificate and the encryption settings of the device."
            ),
        }
    }
}

impl std::error::Error for DeviceTlsError {}

/// Makes the handshake with a device over a connected TCP stream and returns the fingerprint of
/// its certificate, whose key the device has proven to hold.
///
/// `host` is the name or address the device is reached by; a name is sent along (SNI), neither
/// is compared with the certificate. Without a `remembered` fingerprint any certificate is
/// accepted and the caller remembers the returned one; with it, any other certificate is refused
/// before the device got any data. `limit` is for the handshake, not for what follows.
///
/// The first contact is not protected: somebody in the path can show a certificate of their own
/// or make the device look as if it had no TLS (`NotTls`). That is the price of trust on first
/// use. From then on neither works.
pub async fn connect_device(
    tcp: TcpStream,
    host: &str,
    remembered: Option<&Fingerprint>,
    limit: Duration,
) -> Result<(TlsStream, Fingerprint), DeviceTlsError> {
    let check = Arc::new(DeviceCheck::new(remembered.cloned()));
    let connector = TlsConnector::from(Arc::new(config(Arc::clone(&check))?));
    let first = First::default();
    let watched = Watched::new(tcp, first.clone());
    let connected = timeout(limit, connector.connect(server_name(host), watched))
        .await
        .map_err(|_| DeviceTlsError::TimedOut { limit })?;
    match (connected, check.shown(), remembered) {
        (Ok(stream), Some(shown), _) => Ok((TlsStream::new(stream), shown.clone())),
        (Ok(_), None, _) => Err(DeviceTlsError::Failed {
            said: "the device showed no certificate".to_owned(),
        }),
        (Err(_), Some(shown), Some(expected)) if shown != expected => {
            Err(DeviceTlsError::OtherCertificate {
                expected: expected.clone(),
                shown: shown.clone(),
            })
        }
        (Err(error), Some(_), _) => Err(match check.short_key() {
            Some(bits) => DeviceTlsError::TooOld {
                said: format!("its RSA key has only {bits} bits"),
            },
            // It showed a certificate, so version and cipher were acceptable.
            None => DeviceTlsError::Failed {
                said: error.to_string(),
            },
        }),
        (Err(error), None, _) => Err(reason(&error, first.get(), remembered.is_some())),
    }
}

fn config(check: Arc<DeviceCheck>) -> Result<ClientConfig, DeviceTlsError> {
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|problem| DeviceTlsError::Failed {
            said: problem.to_string(),
        })?
        .dangerous()
        .with_custom_certificate_verifier(check)
        .with_no_client_auth();
    // A resumed session would skip the check of the certificate.
    config.resumption = Resumption::disabled();
    Ok(config)
}

/// What cannot be a server name is not sent; the connection does not need one.
fn server_name(host: &str) -> ServerName<'static> {
    let bare = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    ServerName::try_from(bare.to_owned()).unwrap_or_else(|_| unused_name())
}

/// What a failed handshake means before a certificate was seen; `first` is the first byte the
/// device sent.
fn reason(error: &io::Error, first: Option<u8>, remembered: bool) -> DeviceTlsError {
    let closed = matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
    );
    let no_tls = match first {
        Some(byte) if !TLS_RECORDS.contains(&byte) => {
            Some("it answered with something that is not TLS")
        }
        None if closed => Some("it closed the connection without an answer"),
        _ => None,
    };
    match no_tls {
        Some(said) if remembered => {
            return DeviceTlsError::Refused {
                said: said.to_owned(),
            };
        }
        Some(_) => return DeviceTlsError::NotTls,
        None => {}
    }
    let tls = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Error>());
    match tls {
        Some(Error::PeerIncompatible(PeerIncompatible::ServerDoesNotSupportTls12Or13)) => {
            DeviceTlsError::TooOld {
                said: "it speaks only TLS 1.1 or older".to_owned(),
            }
        }
        Some(
            Error::PeerIncompatible(_)
            | Error::AlertReceived(
                AlertDescription::ProtocolVersion
                | AlertDescription::HandshakeFailure
                | AlertDescription::InsufficientSecurity,
            ),
        ) => DeviceTlsError::TooOld {
            said: error.to_string(),
        },
        _ => DeviceTlsError::Failed {
            said: error.to_string(),
        },
    }
}
