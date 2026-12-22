//! What carries the bytes of RTSP: one TCP connection or the two of a tunnel (`tunnel`), each of
//! them plain or inside TLS.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use bh_driver::{Fault, SignIn, connect_fault};
use bh_model::fingerprint::Fingerprint;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::timeout;

use crate::secure::encrypt;
use crate::target::Target;
use crate::transport::Transport;
use crate::tunnel::Tunnel;

/// A name may have many addresses; more than these are not tried.
const MAX_ADDRESSES: usize = 4;

/// One connection, plain or inside TLS.
pub(crate) trait Both: AsyncRead + AsyncWrite + Send + Sync + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Sync + Unpin> Both for T {}
pub(crate) type Line = Box<dyn Both>;

/// Our own address and the camera's.
type Addresses = (Ipv4Addr, Ipv4Addr);

pub(crate) enum Wire {
    One {
        line: Line,
        addresses: Option<Addresses>,
    },
    Tunnel(Box<Tunnel>),
}

impl Wire {
    /// The wire, what already came over it, and the certificate of an encrypted one.
    pub async fn open(
        target: &Arc<Target>,
        remembered: Option<&Fingerprint>,
    ) -> Result<(Self, Vec<u8>, Option<Fingerprint>), Fault> {
        match target.transport {
            Transport::Udp | Transport::Tcp => {
                let stream = dial(target, target.url.port()).await?;
                let addresses = addresses(&stream);
                let line: Line = Box::new(stream);
                Ok((Self::One { line, addresses }, Vec::new(), None))
            }
            Transport::Secure { port } => {
                let stream = dial(target, port).await?;
                let (stream, shown) = encrypt(target, port, stream, remembered).await?;
                let line: Line = Box::new(stream);
                // Packets beside it would be open to read.
                let addresses = None;
                Ok((Self::One { line, addresses }, Vec::new(), Some(shown)))
            }
            Transport::Http { port } | Transport::Https { port } => {
                let (tunnel, came) = Tunnel::open(target, port, remembered).await?;
                let shown = tunnel.certificate().cloned();
                Ok((Self::Tunnel(Box::new(tunnel)), came, shown))
            }
        }
    }

    /// 0 at the end. Dropping the future loses nothing.
    pub async fn read(&mut self, into: &mut Vec<u8>) -> io::Result<usize> {
        match self {
            Self::One { line, .. } => line.read_buf(into).await,
            Self::Tunnel(tunnel) => tunnel.read(into).await,
        }
    }

    pub async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::One { line, .. } => send(line, bytes).await,
            Self::Tunnel(tunnel) => tunnel.write(bytes).await,
        }
    }

    /// For packets beside the connection. `None` where there may be none beside it.
    pub fn addresses(&self) -> Option<(Ipv4Addr, Ipv4Addr)> {
        match self {
            Self::One { addresses, .. } => *addresses,
            Self::Tunnel(_) => None,
        }
    }

    /// How the HTTP around it was signed in to.
    pub fn sign_in(&self) -> SignIn {
        match self {
            Self::One { .. } => SignIn::None,
            Self::Tunnel(tunnel) => tunnel.sign_in(),
        }
    }
}

/// What is written into TLS waits there until it is flushed.
pub(crate) async fn send(line: &mut Line, bytes: &[u8]) -> io::Result<()> {
    line.write_all(bytes).await?;
    line.flush().await
}

fn addresses(stream: &TcpStream) -> Option<Addresses> {
    match (stream.local_addr().ok()?, stream.peer_addr().ok()?) {
        (SocketAddr::V4(own), SocketAddr::V4(peer)) => Some((*own.ip(), *peer.ip())),
        _ => None,
    }
}

/// IPv4 only: a name that has no such address is not found.
pub(crate) async fn dial(target: &Target, port: u16) -> Result<TcpStream, Fault> {
    let host = target.url.host();
    let limit = target.limits.connect;
    let unknown = || Fault::NetNameUnknown {
        name: host.to_owned(),
    };
    let dialing = async {
        let found = lookup_host((host, port)).await.map_err(|_| unknown())?;
        let mut last = None;
        for address in found.filter(SocketAddr::is_ipv4).take(MAX_ADDRESSES) {
            match TcpStream::connect(address).await {
                Ok(stream) => return Ok(stream),
                Err(error) => last = Some(error),
            }
        }
        Err(last.map_or_else(unknown, |error| connect_fault(&error, port, limit)))
    };
    let stream = timeout(limit, dialing).await.unwrap_or_else(|_| {
        let error = io::Error::from(io::ErrorKind::TimedOut);
        Err(connect_fault(&error, port, limit))
    })?;
    at_once(target, &stream);
    Ok(stream)
}

/// A request is small and must not wait for more to send. Without this, it only comes later.
pub(crate) fn at_once(target: &Target, stream: &TcpStream) {
    if let Err(error) = stream.set_nodelay(true) {
        bh_log::debug!("{}: no direct sending: {error}", target.at.address);
    }
}
