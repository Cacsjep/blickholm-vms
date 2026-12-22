//! Runs an open connection: reads and writes its frames, answers pings, watches the time, and
//! says goodbye.

use std::io;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use bh_ws::{Decoder, Event, Head, Op, Role, Violation, close_payload, mask};
use hyper::upgrade::Upgraded;
use ring::rand::{SecureRandom, SystemRandom};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

use super::socket::{Item, Sender, Shared, WebSocket};
use super::{Closed, Limits, Message};

/// How long the goodbye may take, with what still waits before it, and then the end of the
/// stream below. Twice this is less than what a stopping service gives its connections.
const CLOSE_LIMIT: Duration = Duration::from_secs(4);
/// When writing fails, the reason is often a goodbye that was received and not read yet.
const LAST_WORD: Duration = Duration::from_secs(1);
/// How many `idle` periods of silence end a connection.
const MAX_SILENT: u32 = 3;
/// Up to this size head and payload are written at once, as one record and packet.
const SMALL: usize = 16 * 1024;

/// Shows an upgraded connection of `hyper` to `tokio`.
pub(crate) struct Io(pub(crate) Upgraded);

impl AsyncRead for Io {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut part = hyper::rt::ReadBuf::new(buf.initialize_unfilled());
        let inner = Pin::new(&mut self.get_mut().0);
        ready!(hyper::rt::Read::poll_read(inner, cx, part.unfilled()))?;
        let size = part.filled().len();
        buf.advance(size);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Io {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        hyper::rt::Write::poll_write(Pin::new(&mut self.get_mut().0), cx, data)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        hyper::rt::Write::poll_flush(Pin::new(&mut self.get_mut().0), cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        hyper::rt::Write::poll_shutdown(Pin::new(&mut self.get_mut().0), cx)
    }
}

/// Makes a connection of a stream whose handshake is done, and the future that drives it, which
/// somebody must run. It ends by itself soon after the connection does.
pub(super) fn open<S>(
    io: S,
    role: Role,
    limits: Limits,
) -> (WebSocket, impl Future<Output = ()> + Send + 'static)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (sender, shared, mut queue) = Sender::new(limits.queue);
    // One waits here while the next one is received; more would only hide a slow receiver.
    let (out, incoming) = mpsc::channel(1);
    let ending = Ending(shared);
    let driver = async move {
        let shared = &*ending.0;
        let (mut from, mut to) = tokio::io::split(io);
        let late = async {
            shared.closing().await;
            sleep(CLOSE_LIMIT).await;
        };
        let drain = tokio::select! {
            drain = talk(&mut from, &mut to, role, limits, shared, &mut queue, out) => drain,
            () = late => false,
        };
        let end = async {
            let _ = to.shutdown().await;
            if drain {
                read_away(&mut from).await;
            }
        };
        let _ = timeout(CLOSE_LIMIT, end).await;
    };
    (WebSocket::new(incoming, sender), driver)
}

/// The calling side of a connection: it drives itself, as long as it is held.
pub(crate) fn open_client(io: Io, limits: Limits) -> WebSocket {
    let (socket, driver) = open(io, Role::Client, limits);
    socket.driven_by(driver)
}

/// Whatever ends the driver, also a cut in the middle, the senders learn of it.
struct Ending(Arc<Shared>);

impl Drop for Ending {
    fn drop(&mut self) {
        self.0.begin(Closed::broken("it was cut off"));
    }
}

/// Reads until the other side ends the stream. A side that is still sending when the connection
/// is torn down may never see why it was closed.
async fn read_away(from: &mut (impl AsyncRead + Unpin)) {
    let mut chunk = vec![0; SMALL];
    while from.read(&mut chunk).await.is_ok_and(|size| size > 0) {}
}

/// How receiving ended.
enum End {
    /// There is a goodbye to send, with this payload.
    Answer { payload: Vec<u8>, violated: bool },
    /// The connection is gone.
    Cut,
}

/// Reads and writes until both sides said goodbye or the connection is gone. `true` when the
/// other side may still be sending.
async fn talk<R, W>(
    from: &mut R,
    to: &mut W,
    role: Role,
    limits: Limits,
    shared: &Shared,
    queue: &mut mpsc::UnboundedReceiver<Item>,
    out: mpsc::Sender<Message>,
) -> bool
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let decoder = Decoder::new(role, limits.message);
    let mut reading = pin!(read(from, decoder, limits.idle, shared, out));
    let mut writing = pin!(write(to, role, shared, queue));
    tokio::select! {
        end = &mut reading => match end {
            End::Answer { payload, violated } => {
                shared.ask(|control| control.close = Some(payload));
                writing.await.is_ok() && violated
            }
            End::Cut => false,
        },
        wrote = &mut writing => match wrote {
            // Our goodbye is out: only theirs is missing.
            Ok(()) => matches!(reading.await, End::Answer { violated: true, .. }),
            Err(error) => {
                let _ = timeout(LAST_WORD, reading).await;
                shared.begin(Closed::broken(error.to_string()));
                false
            }
        },
    }
}

async fn read<R: AsyncRead + Unpin>(
    from: &mut R,
    mut decoder: Decoder,
    idle: Duration,
    shared: &Shared,
    out: mpsc::Sender<Message>,
) -> End {
    let mut chunk = vec![0; SMALL];
    let mut silent: u32 = 0;
    loop {
        loop {
            match decoder.event() {
                Ok(None) => break,
                Ok(Some(Event::Message(message))) => tokio::select! {
                    // After our goodbye nobody waits for messages any more.
                    biased;
                    () = shared.closing() => {}
                    _ = out.send(message) => {}
                },
                Ok(Some(Event::Ping(data))) => shared.ask(|control| control.pong = Some(data)),
                Ok(Some(Event::Pong)) => {}
                Ok(Some(Event::Close { code, reason })) => {
                    shared.begin(Closed {
                        code,
                        reason,
                        by: super::ClosedBy::Them,
                    });
                    return End::Answer {
                        payload: close_payload(code, ""),
                        violated: false,
                    };
                }
                Err(Violation { code, reason }) => {
                    shared.begin(Closed::us(code, reason));
                    return End::Answer {
                        payload: close_payload(code, reason),
                        violated: true,
                    };
                }
            }
        }
        let why = match timeout(idle, from.read(&mut chunk)).await {
            Ok(Ok(0)) => "the stream ended without a goodbye".to_owned(),
            Ok(Ok(size)) => {
                silent = 0;
                decoder.feed(chunk.get(..size).unwrap_or_default());
                continue;
            }
            Ok(Err(error)) => error.to_string(),
            Err(_) => {
                silent = silent.saturating_add(1);
                if silent < MAX_SILENT {
                    shared.ask(|control| control.ping = true);
                    continue;
                }
                "the other side went silent".to_owned()
            }
        };
        shared.begin(Closed::broken(why));
        return End::Cut;
    }
}

/// Writes until our goodbye is out.
async fn write<W: AsyncWrite + Unpin>(
    to: &mut W,
    role: Role,
    shared: &Shared,
    queue: &mut mpsc::UnboundedReceiver<Item>,
) -> io::Result<()> {
    loop {
        let control = shared.asked();
        if let Some(payload) = control.close {
            return write_frame(to, role, Op::Close, payload).await;
        }
        if let Some(data) = control.pong {
            write_frame(to, role, Op::Pong, data).await?;
        }
        if control.ping {
            write_frame(to, role, Op::Ping, Vec::new()).await?;
        }
        let item = tokio::select! {
            biased;
            () = shared.woken() => continue,
            item = queue.recv() => item,
        };
        match item {
            Some(Item::Message(message, room)) => {
                let (op, data) = match message {
                    Message::Text(text) => (Op::Text, text.into_bytes()),
                    Message::Binary(data) => (Op::Binary, data),
                };
                write_frame(to, role, op, data).await?;
                drop(room);
            }
            Some(Item::Close(payload)) => {
                return write_frame(to, role, Op::Close, payload).await;
            }
            // Nobody holds the connection any more.
            None => {
                let done = Closed::us(super::code::NORMAL, "");
                let payload = close_payload(done.code, "");
                shared.begin(done);
                return write_frame(to, role, Op::Close, payload).await;
            }
        }
    }
}

async fn write_frame<W: AsyncWrite + Unpin>(
    to: &mut W,
    role: Role,
    op: Op,
    mut data: Vec<u8>,
) -> io::Result<()> {
    let key = match role {
        Role::Server => None,
        Role::Client => Some(random_key()?),
    };
    if let Some(key) = key {
        mask(&mut data, key, 0);
    }
    let mut head = Head {
        last: true,
        op,
        mask: key,
        len: data.len() as u64,
    }
    .to_bytes();
    if data.len() <= SMALL {
        head.append(&mut data);
    }
    to.write_all(&head).await?;
    // Empty when it went with the head.
    to.write_all(&data).await?;
    to.flush().await
}

fn random_key() -> io::Result<[u8; 4]> {
    let mut key = [0; 4];
    SystemRandom::new()
        .fill(&mut key)
        .map_err(|_| io::Error::other("the system gave no random numbers"))?;
    Ok(key)
}

#[cfg(test)]
mod tests;
