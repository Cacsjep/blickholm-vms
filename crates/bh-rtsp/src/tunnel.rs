//! RTSP inside two HTTP connections, the form QuickTime began: the answers come as the endless
//! body of a GET, the requests go in base64 as the body of a POST. The same made-up cookie tells
//! the camera that both belong together. Over HTTPS each of them is inside TLS, and every one
//! after the first has to show the certificate of the first.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bh_driver::{Fault, SignIn, connect_fault, io_fault, status_fault};
use bh_model::fingerprint::Fingerprint;
use bh_rtp::base64;
use bh_rtsp_wire::message::{Message, http_head};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout, timeout_at};

use crate::secure::encrypt;
use crate::sign::Signer;
use crate::target::Target;
use crate::transport::Transport;
use crate::wire::{Line, at_once, dial, send};

/// What a POST promises to send. When it is used up, the next one follows.
const POST_BYTES: usize = 32_767;
const TUNNEL: &str = "application/x-rtsp-tunnelled";

pub(crate) struct Tunnel {
    target: Arc<Target>,
    get: Line,
    post: Line,
    /// Where the POST goes; the next one goes to the same.
    address: SocketAddr,
    port: u16,
    /// Of HTTPS.
    certificate: Option<Fingerprint>,
    signer: Signer,
    cookie: String,
    /// How much this POST may still send.
    left: usize,
}

impl Tunnel {
    pub async fn open(
        target: &Arc<Target>,
        port: u16,
        remembered: Option<&Fingerprint>,
    ) -> Result<(Self, Vec<u8>), Fault> {
        let mut signer = Signer::new(target.login.clone(), target.before);
        let mut certificate = remembered.cloned();
        let cookie = cookie();
        let limit = target.limits.answer;
        let mut signed = 0;
        loop {
            let stream = dial(target, port).await?;
            let mut get = line(target, port, stream, &mut certificate).await?;
            let was_signed = signer.used() != SignIn::None;
            let question = head(target, &mut signer, "GET", &cookie);
            within(limit, send(&mut get, question.as_bytes())).await?;
            let (answer, came) = read_answer(target, &mut get, &signer).await?;
            if answer.status() == 401 {
                signed += u32::from(was_signed);
                signer.challenged(answer.all("WWW-Authenticate"), signed)?;
                continue;
            }
            if !answer.is_success() {
                return Err(refusal(target, &answer, &signer));
            }
            if was_signed {
                signer.taken();
            }
            let stream = dial(target, port).await?;
            let address = stream.peer_addr();
            let address = address.map_err(|error| connect_fault(&error, port, limit))?;
            let mut post = line(target, port, stream, &mut certificate).await?;
            let question = head(target, &mut signer, "POST", &cookie);
            within(limit, send(&mut post, question.as_bytes())).await?;
            let tunnel = Self {
                target: Arc::clone(target),
                get,
                post,
                address,
                port,
                certificate,
                signer,
                cookie,
                left: POST_BYTES,
            };
            return Ok((tunnel, came));
        }
    }

    pub fn certificate(&self) -> Option<&Fingerprint> {
        self.certificate.as_ref()
    }

    pub fn sign_in(&self) -> SignIn {
        self.signer.used()
    }

    /// 0 at the end. Dropping the future loses nothing.
    pub async fn read(&mut self, into: &mut Vec<u8>) -> io::Result<usize> {
        self.get.read_buf(into).await
    }

    pub async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let text = base64::encode(bytes);
        if text.len() > self.left {
            // The camera goes on where the last one ended: the cookie is the same.
            let stream = TcpStream::connect(self.address).await?;
            at_once(&self.target, &stream);
            let post = line(&self.target, self.port, stream, &mut self.certificate).await;
            // The session ends with this and connects anew, which names the fault.
            let mut post = post.map_err(|fault| io::Error::other(fault.code()))?;
            let question = head(&self.target, &mut self.signer, "POST", &self.cookie);
            send(&mut post, question.as_bytes()).await?;
            self.post = post;
            self.left = POST_BYTES;
        }
        self.left = self.left.saturating_sub(text.len());
        send(&mut self.post, text.as_bytes()).await
    }
}

/// Encrypts a connection when the tunnel is one of HTTPS. `certificate` is the one it has to
/// show, and after the first contact the one it showed.
async fn line(
    target: &Target,
    port: u16,
    stream: TcpStream,
    certificate: &mut Option<Fingerprint>,
) -> Result<Line, Fault> {
    let Transport::Https { .. } = target.transport else {
        return Ok(Box::new(stream));
    };
    let (stream, shown) = encrypt(target, port, stream, certificate.as_ref()).await?;
    *certificate = Some(shown);
    Ok(Box::new(stream))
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
        Transport::Http { port } | Transport::Https { port } => port,
        _ => target.url.port(),
    }
}

/// What an answer that is something else is not.
fn wanted(target: &Target) -> String {
    match target.transport {
        Transport::Https { .. } => "RTSP over HTTPS".to_owned(),
        _ => "RTSP over HTTP".to_owned(),
    }
}

async fn read_answer(
    target: &Target,
    line: &mut Line,
    signer: &Signer,
) -> Result<(Message, Vec<u8>), Fault> {
    let limit = target.limits.answer;
    let until = Instant::now() + limit;
    let mut bytes = Vec::new();
    loop {
        let head = http_head(&bytes).map_err(|broken| Fault::ProtocolOther {
            wanted: wanted(target),
            found: signer.hide(&broken.to_string()),
        })?;
        if let Some((message, rest)) = head {
            let rest = rest.to_vec();
            return Ok((message, rest));
        }
        let read = timeout_at(until, line.read_buf(&mut bytes)).await;
        let read = read.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
        if read.map_err(|error| io_fault(&error, "GET", limit))? == 0 {
            return Err(Fault::NetLost {
                reason: Some("it ended the HTTP connection".to_owned()),
            });
        }
    }
}

fn refusal(target: &Target, answer: &Message, signer: &Signer) -> Fault {
    let (status, reason) = (answer.status(), signer.hide(answer.reason()));
    status_fault(status, &reason, "GET", signer.user()).unwrap_or_else(|| Fault::ProtocolOther {
        wanted: wanted(target),
        found: format!("HTTP {status} {reason}").trim().to_owned(),
    })
}

async fn within(limit: Duration, work: impl Future<Output = io::Result<()>>) -> Result<(), Fault> {
    let done = timeout(limit, work).await;
    let done = done.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
    done.map_err(|error| io_fault(&error, "HTTP", limit))
}
