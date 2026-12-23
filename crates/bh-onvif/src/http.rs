//! Carries one POST to a camera over a connection of its own, and its answer back. Over TLS when
//! the camera is reached so.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use bh_driver::{CONNECT_LIMIT, Fault, connect_fault, io_fault};
use bh_soap::http::{HttpError, reply};
pub(crate) use bh_soap::http::{Reply, request};
use bh_tls::{DeviceTlsError, connect_device};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::timeout;

use crate::address::{Door, Place};

/// `limit` is for everything after the connection is open, however slowly the answer drips. A
/// camera reached over TLS gets nothing before it has shown the certificate we know.
pub(crate) async fn post(
    host: &str,
    door: &Door,
    place: &Place,
    request: &[u8],
    asked: &str,
    limit: Duration,
) -> Result<Reply, Fault> {
    let mut stream = open(host, place.port, CONNECT_LIMIT).await?;
    let Some(certificate) = door.certificate() else {
        return exchange(&mut stream, request, asked, limit).await;
    };
    let encrypted = connect_device(stream, host, Some(certificate), CONNECT_LIMIT).await;
    let (mut stream, _) = encrypted.map_err(|error| tls_fault(error, place.port, true))?;
    exchange(&mut stream, request, asked, limit).await
}

/// `was_encrypted`: it spoke TLS before, so that it does not now is a loss.
pub(crate) fn tls_fault(error: DeviceTlsError, port: u16, was_encrypted: bool) -> Fault {
    let not_tls = || format!("what answers on port {port} is not TLS");
    match error {
        DeviceTlsError::TimedOut { limit } => Fault::TimeoutTls {
            asked: format!("TLS on port {port}"),
            seconds: u32::try_from(limit.as_secs()).unwrap_or(u32::MAX),
        },
        DeviceTlsError::NotTls if was_encrypted => Fault::TlsLost {
            reason: Some(not_tls()),
        },
        DeviceTlsError::NotTls => Fault::ProtocolOther {
            wanted: "HTTPS".to_owned(),
            found: not_tls(),
        },
        DeviceTlsError::Refused { said } => Fault::TlsLost { reason: Some(said) },
        DeviceTlsError::OtherCertificate { expected, shown } => {
            Fault::TlsChanged { expected, shown }
        }
        DeviceTlsError::TooOld { said } => Fault::TlsTooOld {
            offered: vec![said],
        },
        DeviceTlsError::Failed { said } => Fault::TlsRefused { reason: Some(said) },
    }
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    request: &[u8],
    asked: &str,
    limit: Duration,
) -> Result<Reply, Fault> {
    let answered = timeout(limit, async {
        // A device that refuses may close before it has read everything, so a failed write
        // counts only when there is no answer either.
        let written = async {
            stream.write_all(request).await?;
            stream.flush().await
        };
        let written = written.await;
        match (reply(stream).await, written) {
            (Err(HttpError::Io(_)), Err(error)) => Err(HttpError::Io(error)),
            (answered, _) => answered,
        }
    })
    .await
    .unwrap_or_else(|_| Err(HttpError::Io(late())));
    answered.map_err(|error| match error {
        HttpError::Io(error) => io_fault(&error, asked, limit),
        HttpError::Broken(answer) => Fault::AnswerNotUnderstood {
            asked: asked.to_owned(),
            answer,
        },
    })
}

pub(crate) async fn open(host: &str, port: u16, limit: Duration) -> Result<TcpStream, Fault> {
    timeout(limit, connect(host, port, limit))
        .await
        .unwrap_or_else(|_| Err(connect_fault(&late(), port, limit)))
}

fn late() -> io::Error {
    io::Error::from(io::ErrorKind::TimedOut)
}

async fn connect(host: &str, port: u16, limit: Duration) -> Result<TcpStream, Fault> {
    let unknown = || Fault::NetNameUnknown {
        name: host.to_owned(),
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let mut found: Vec<SocketAddr> = lookup_host((bare, port))
        .await
        .map_err(|_| unknown())?
        .collect();
    found.sort_by_key(SocketAddr::is_ipv6);
    let address = found.first().ok_or_else(unknown)?;
    let stream = TcpStream::connect(address)
        .await
        .map_err(|error| connect_fault(&error, port, limit))?;
    // A question is written whole; waiting to fill a packet only delays it.
    let _ = stream.set_nodelay(true);
    Ok(stream)
}
