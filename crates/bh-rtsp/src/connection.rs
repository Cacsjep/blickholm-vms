//! The one TCP connection to a camera: requests out, answers and packets in. A request waits for
//! its answer no longer than the caller allows.

use std::io;
use std::net::SocketAddr;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use bh_driver::{Fault, Transport, connect_fault, io_fault, status_fault};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::{Instant, timeout, timeout_at};

use crate::message::{self, Broken, Decoder, Incoming, Message, Start};
use crate::sign::Signer;
use crate::target::Target;

/// A name may have many addresses; more than these are not tried.
const MAX_ADDRESSES: usize = 4;

pub(crate) struct Question<'a> {
    pub method: &'static str,
    pub uri: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
}

/// Takes the packets that come while an answer is awaited: channel and bytes.
pub(crate) type Packets<'a> = &'a mut (dyn FnMut(u8, &[u8]) + Send);

pub(crate) struct Connection {
    target: Arc<Target>,
    stream: TcpStream,
    decoder: Decoder,
    cseq: u32,
    pub signer: Signer,
    /// The last request, to name it in an error.
    asked: &'static str,
    /// The other side already said something in RTSP.
    heard: bool,
}

impl Connection {
    pub async fn open(target: &Arc<Target>) -> Result<Self, Fault> {
        Ok(Self {
            target: Arc::clone(target),
            stream: dial(target).await?,
            decoder: Decoder::default(),
            cseq: 0,
            signer: Signer::new(target.login.clone(), target.before),
            asked: "connect",
            heard: false,
        })
    }

    /// A new connection in place of this one. The way to sign in is kept.
    pub async fn reopen(&mut self) -> Result<(), Fault> {
        self.stream = dial(&self.target).await?;
        self.decoder = Decoder::default();
        Ok(())
    }

    /// The next message or packet. Dropping the future loses nothing.
    pub async fn receive(&mut self) -> Result<Incoming, Fault> {
        loop {
            match self.decoder.take() {
                Ok(Some(incoming)) => {
                    self.heard = true;
                    return Ok(incoming);
                }
                Ok(None) => {}
                Err(broken) => return Err(self.broken(&broken)),
            }
            let read = self.stream.read_buf(self.decoder.room()).await;
            let read = read.map_err(|error| self.failed(&error))?;
            if read == 0 {
                return Err(Fault::NetLost {
                    reason: Some("it ended the connection".to_owned()),
                });
            }
        }
    }

    /// The bytes of the packet received last.
    pub fn bytes(&self, at: Range<usize>) -> &[u8] {
        self.decoder.bytes(at)
    }

    /// Asks and waits for the answer, whatever it says, except that it signs in when the camera
    /// wants that. An error means that the connection is of no more use.
    pub async fn ask(
        &mut self,
        question: &Question<'_>,
        packets: Packets<'_>,
    ) -> Result<Message, Fault> {
        let mut signed = 0;
        loop {
            let began = Instant::now();
            let cseq = self.send(question).await?;
            let answer = self.answer(cseq, question.method, packets).await?;
            bh_log::debug!(
                "{}: {} was answered with {} after {} ms",
                self.target.at.address,
                question.method,
                answer.status(),
                began.elapsed().as_millis()
            );
            if !self.is_to_be_repeated(&answer, &mut signed)? {
                return Ok(answer);
            }
        }
    }

    /// Whether the camera wants this request signed, or signed anew. `signed` counts how often
    /// it already was.
    pub fn is_to_be_repeated(&mut self, answer: &Message, signed: &mut u32) -> Result<bool, Fault> {
        let was_signed = self.signer.used() != bh_driver::SignIn::None;
        if answer.status() != 401 {
            if was_signed {
                self.signer.taken();
            }
            return Ok(false);
        }
        *signed += u32::from(was_signed);
        self.signer
            .challenged(answer.all("WWW-Authenticate"), *signed)?;
        Ok(true)
    }

    /// Sends a request and gives its number; the answer comes with [`Connection::receive`].
    pub async fn send(&mut self, question: &Question<'_>) -> Result<u32, Fault> {
        self.asked = question.method;
        self.cseq = self.cseq.wrapping_add(1);
        let authorization = self.signer.header(question.method, question.uri);
        let mut headers = question.headers.to_vec();
        if let Some(value) = &authorization {
            headers.push(("Authorization", value));
        }
        let bytes = message::request(question.method, question.uri, self.cseq, &headers);
        self.write(&bytes).await?;
        Ok(self.cseq)
    }

    async fn answer(
        &mut self,
        cseq: u32,
        method: &'static str,
        packets: Packets<'_>,
    ) -> Result<Message, Fault> {
        let until = Instant::now() + self.target.limits.answer;
        loop {
            let incoming = timeout_at(until, self.receive()).await;
            let Ok(incoming) = incoming else {
                return Err(self.late(method));
            };
            match incoming? {
                Incoming::Packet { channel, at } => packets(channel, self.bytes(at)),
                Incoming::Message(message) => {
                    if let Start::Question { method } = &message.start {
                        self.reply(method, message.cseq()).await?;
                    } else if message.cseq().is_none_or(|given| given == cseq) {
                        return Ok(message);
                    }
                    // Else it is the late answer to an earlier request.
                }
            }
        }
    }

    /// Answers a question of the camera.
    pub async fn reply(&mut self, method: &str, cseq: Option<u32>) -> Result<(), Fault> {
        let status = match method {
            "OPTIONS" | "GET_PARAMETER" | "SET_PARAMETER" | "TEARDOWN" => "200 OK",
            _ => "501 Not Implemented",
        };
        let cseq = cseq.unwrap_or(0);
        let text = format!("RTSP/1.0 {status}\r\nCSeq: {cseq}\r\n\r\n");
        self.write(text.as_bytes()).await
    }

    pub async fn send_packet(&mut self, channel: u8, data: &[u8]) -> Result<(), Fault> {
        match message::packet(channel, data) {
            Some(bytes) => self.write(&bytes).await,
            None => Ok(()),
        }
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), Fault> {
        let limit = self.target.limits.answer;
        let written = timeout(limit, self.stream.write_all(bytes)).await;
        match written {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(self.failed(&error)),
            Err(_) => Err(self.late(self.asked)),
        }
    }

    fn failed(&self, error: &io::Error) -> Fault {
        io_fault(error, self.asked, self.target.limits.answer)
    }

    fn late(&self, method: &'static str) -> Fault {
        let seconds = seconds(self.target.limits.answer);
        let asked = method.to_owned();
        match method {
            "PLAY" => Fault::TimeoutStreamStart { asked, seconds },
            _ => Fault::TimeoutRead { asked, seconds },
        }
    }

    fn broken(&self, broken: &Broken) -> Fault {
        let answer = self.signer.hide(&broken.to_string());
        if !self.heard && matches!(broken, Broken::NotRtsp { .. }) {
            return Fault::ProtocolOther {
                wanted: "RTSP".to_owned(),
                found: answer,
            };
        }
        Fault::AnswerNotUnderstood {
            asked: self.asked.to_owned(),
            answer,
        }
    }

    /// Why the camera did not do what it was asked.
    pub fn refusal(&self, answer: &Message, asked: &'static str) -> Fault {
        let status = answer.status();
        let reason = self.signer.hide(answer.reason());
        if let Some(fault) = status_fault(status, &reason, asked, self.signer.user()) {
            return fault;
        }
        let said = format!("{status} {reason}").trim().to_owned();
        match status {
            404 => Fault::StreamAddressWrong {
                path: self.target.url.path().to_owned(),
            },
            // "Not enough bandwidth": it does not say whether that means too many sessions.
            453 => Fault::DeviceBusy { reason: Some(said) },
            454 => Fault::StreamEnded {
                stream: self.target.stream.clone(),
                reason: Some(said),
            },
            461 => transport_refused(),
            505 => Fault::ProtocolOther {
                wanted: "RTSP 1.0".to_owned(),
                found: said,
            },
            _ => Fault::Unexpected {
                asked: asked.to_owned(),
                answer: said,
            },
        }
    }
}

pub(crate) fn transport_refused() -> Fault {
    Fault::StreamTransportRefused {
        asked: Transport::Tcp,
        offered: Vec::new(),
    }
}

pub(crate) fn seconds(time: Duration) -> u32 {
    u32::try_from(time.as_secs()).unwrap_or(u32::MAX)
}

/// IPv4 only: a name that has no such address is not found.
async fn dial(target: &Target) -> Result<TcpStream, Fault> {
    let (host, port) = (target.url.host(), target.url.port());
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
