//! What carries the bytes of RTSP: one TCP connection, plain or inside TLS, or two HTTP connections (the form
//! QuickTime began): the answers come as the endless body of a GET, the requests go in base64
//! as the body of a POST. The same made-up cookie tells the camera that both belong together.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use bh_driver::{Fault, SignIn, connect_fault, io_fault, status_fault};
use bh_model::fingerprint::Fingerprint;
use bh_rtp::base64;
use bh_tls::TlsStream;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::{Instant, timeout, timeout_at};

use crate::message::{Message, http_head};
use crate::secure::encrypt;
use crate::sign::Signer;
use crate::target::Target;
use crate::transport::Transport;

/// A name may have many addresses; more than these are not tried.
const MAX_ADDRESSES: usize = 4;
/// What a POST promises to send. When it is used up, the next one follows.
const POST_BYTES: usize = 32_767;
const TUNNEL: &str = "application/x-rtsp-tunnelled";

pub(crate) enum Wire {
    Plain(TcpStream),
    Secure(Box<TlsStream>),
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
                Ok((Self::Plain(stream), Vec::new(), None))
            }
            Transport::Http { port } => {
                let (tunnel, came) = Tunnel::open(target, port).await?;
                Ok((Self::Tunnel(Box::new(tunnel)), came, None))
            }
            Transport::Secure { port } => {
                let stream = dial(target, port).await?;
                let (stream, shown) = encrypt(target, port, stream, remembered).await?;
                Ok((Self::Secure(Box::new(stream)), Vec::new(), Some(shown)))
            }
        }
    }

    /// 0 at the end. Dropping the future loses nothing.
    pub async fn read(&mut self, into: &mut Vec<u8>) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read_buf(into).await,
            Self::Secure(stream) => stream.read_buf(into).await,
            Self::Tunnel(tunnel) => tunnel.get.read_buf(into).await,
        }
    }

    pub async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.write_all(bytes).await,
            Self::Secure(stream) => {
                stream.write_all(bytes).await?;
                stream.flush().await
            }
            Self::Tunnel(tunnel) => tunnel.write(bytes).await,
        }
    }

    /// Our own address and the camera's, for packets beside the connection. An encrypted one has
    /// none beside it.
    pub fn addresses(&self) -> Option<(Ipv4Addr, Ipv4Addr)> {
        let stream = match self {
            Self::Plain(stream) => stream,
            Self::Tunnel(tunnel) => &tunnel.get,
            Self::Secure(_) => return None,
        };
        match (stream.local_addr().ok()?, stream.peer_addr().ok()?) {
            (SocketAddr::V4(own), SocketAddr::V4(peer)) => Some((*own.ip(), *peer.ip())),
            _ => None,
        }
    }

    /// How the HTTP around it was signed in to.
    pub fn sign_in(&self) -> SignIn {
        match self {
            Self::Plain(_) | Self::Secure(_) => SignIn::None,
            Self::Tunnel(tunnel) => tunnel.signer.used(),
        }
    }
}

pub(crate) struct Tunnel {
    target: Arc<Target>,
    get: TcpStream,
    post: TcpStream,
    signer: Signer,
    cookie: String,
    /// How much this POST may still send.
    left: usize,
}

impl Tunnel {
    async fn open(target: &Arc<Target>, port: u16) -> Result<(Self, Vec<u8>), Fault> {
        let mut signer = Signer::new(target.login.clone(), target.before);
        let cookie = cookie();
        let mut signed = 0;
        loop {
            let mut get = dial(target, port).await?;
            let was_signed = signer.used() != SignIn::None;
            let question = head(target, &mut signer, "GET", &cookie);
            let limit = target.limits.answer;
            within(limit, get.write_all(question.as_bytes())).await?;
            let (answer, came) = read_answer(&mut get, &signer, limit).await?;
            if answer.status() == 401 {
                signed += u32::from(was_signed);
                signer.challenged(answer.all("WWW-Authenticate"), signed)?;
                continue;
            }
            if !answer.is_success() {
                return Err(refusal(&answer, &signer));
            }
            if was_signed {
                signer.taken();
            }
            let mut post = dial(target, port).await?;
            let question = head(target, &mut signer, "POST", &cookie);
            within(limit, post.write_all(question.as_bytes())).await?;
            let tunnel = Self {
                target: Arc::clone(target),
                get,
                post,
                signer,
                cookie,
                left: POST_BYTES,
            };
            return Ok((tunnel, came));
        }
    }

    async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let text = base64::encode(bytes);
        if text.len() > self.left {
            // The camera goes on where the last one ended: the cookie is the same.
            let mut post = TcpStream::connect(self.post.peer_addr()?).await?;
            let question = head(&self.target, &mut self.signer, "POST", &self.cookie);
            post.write_all(question.as_bytes()).await?;
            self.post = post;
            self.left = POST_BYTES;
        }
        self.left = self.left.saturating_sub(text.len());
        self.post.write_all(text.as_bytes()).await
    }
}

/// Unique for each connection. It protects nothing, so the seed of a hash table is good enough.
fn cookie() -> String {
    format!("{:016x}", RandomState::new().build_hasher().finish())
}

fn head(target: &Target, signer: &mut Signer, method: &str, cookie: &str) -> String {
    let path = target.url.whole_path();
    let (host, port) = (target.url.host(), http_port(target));
    let mut text = format!(
        "{method} {path} HTTP/1.0\r\nHost: {host}:{port}\r\nUser-Agent: Blickholm VMS\r\n\
         x-sessioncookie: {cookie}\r\nPragma: no-cache\r\nCache-Control: no-cache\r\n"
    );
    if let Some(value) = signer.header(method, path) {
        text.push_str(&format!("Authorization: {value}\r\n"));
    }
    text.push_str(&if method == "GET" {
        format!("Accept: {TUNNEL}\r\n\r\n")
    } else {
        format!(
            "Content-Type: {TUNNEL}\r\nContent-Length: {POST_BYTES}\r\n\
             Expires: Sun, 9 Jan 1972 00:00:00 GMT\r\n\r\n"
        )
    });
    text
}

fn http_port(target: &Target) -> u16 {
    match target.transport {
        Transport::Http { port } => port,
        _ => target.url.port(),
    }
}

async fn read_answer(
    stream: &mut TcpStream,
    signer: &Signer,
    limit: Duration,
) -> Result<(Message, Vec<u8>), Fault> {
    let until = Instant::now() + limit;
    let mut bytes = Vec::new();
    loop {
        let head = http_head(&bytes).map_err(|broken| Fault::ProtocolOther {
            wanted: "RTSP over HTTP".to_owned(),
            found: signer.hide(&broken.to_string()),
        })?;
        if let Some((message, rest)) = head {
            let rest = rest.to_vec();
            return Ok((message, rest));
        }
        let read = timeout_at(until, stream.read_buf(&mut bytes)).await;
        let read = read.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
        if read.map_err(|error| io_fault(&error, "GET", limit))? == 0 {
            return Err(Fault::NetLost {
                reason: Some("it ended the HTTP connection".to_owned()),
            });
        }
    }
}

fn refusal(answer: &Message, signer: &Signer) -> Fault {
    let (status, reason) = (answer.status(), signer.hide(answer.reason()));
    status_fault(status, &reason, "GET", signer.user()).unwrap_or_else(|| Fault::ProtocolOther {
        wanted: "RTSP over HTTP".to_owned(),
        found: format!("HTTP {status} {reason}").trim().to_owned(),
    })
}

async fn within(limit: Duration, work: impl Future<Output = io::Result<()>>) -> Result<(), Fault> {
    let done = timeout(limit, work).await;
    let done = done.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
    done.map_err(|error| io_fault(&error, "HTTP", limit))
}

/// IPv4 only: a name that has no such address is not found.
async fn dial(target: &Target, port: u16) -> Result<TcpStream, Fault> {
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
    // A request is small and must not wait for more to send. Without it, it only comes later.
    if let Err(error) = stream.set_nodelay(true) {
        bh_log::debug!("{}: no direct sending: {error}", target.at.address);
    }
    Ok(stream)
}
