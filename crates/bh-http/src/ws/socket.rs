//! What a program holds of an open connection: the [`WebSocket`] and its [`Sender`]s, and what
//! they share with the task that drives it (`drive.rs`).

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use bh_ws::close_payload;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::JoinSet;

use super::{Closed, Message};

/// What a waiting message counts beside its bytes, so that tiny ones have an upper end too.
const OVERHEAD: usize = 64;

/// One open connection. Dropping it at the calling side cuts it; [`WebSocket::close`] says
/// goodbye. At the serving side it is closed when the handler returns.
///
/// Pings are answered inside, but only while the program receives: call
/// [`WebSocket::receive`] in a loop, also when nothing but the end is expected.
pub struct WebSocket {
    incoming: mpsc::Receiver<Message>,
    sender: Sender,
    /// The task that drives the connection, when nobody else does.
    _driver: Option<JoinSet<()>>,
}

impl WebSocket {
    pub(super) fn new(incoming: mpsc::Receiver<Message>, sender: Sender) -> Self {
        Self {
            incoming,
            sender,
            _driver: None,
        }
    }

    /// Lets the connection own the task that drives it, which ends with it.
    pub(super) fn driven_by(mut self, driver: impl Future<Output = ()> + Send + 'static) -> Self {
        let mut tasks = JoinSet::new();
        tasks.spawn(driver);
        self._driver = Some(tasks);
        self
    }

    /// Waits for the next message. The error says why there will be none any more, each time
    /// again. While nobody receives, the other side is held back. A `select!` may give this up
    /// without losing a message.
    pub async fn receive(&mut self) -> Result<Message, Closed> {
        if let Some(message) = self.incoming.recv().await {
            return Ok(message);
        }
        // Whoever gets the error may drop the connection, and our goodbye must be out by then.
        self.sender.finished().await;
        Err(self.sender.why())
    }

    /// The sending half, for other tasks too.
    pub fn sender(&self) -> Sender {
        self.sender.clone()
    }

    /// See [`Sender::send`].
    pub async fn send(&self, message: Message) -> Result<(), SendError> {
        self.sender.send(message).await
    }

    /// See [`Sender::try_send`].
    pub fn try_send(&self, message: Message) -> Result<(), SendError> {
        self.sender.try_send(message)
    }

    /// Sends what waits, says goodbye and waits for the answer, a few seconds at most. Returns
    /// why the connection ended, which may have happened before.
    pub async fn close(self, code: u16, reason: &str) -> Closed {
        self.sender.close(code, reason);
        self.sender.finished().await;
        self.sender.why()
    }
}

/// Sends messages over one connection. Clones share its queue.
#[derive(Clone)]
pub struct Sender {
    shared: Arc<Shared>,
    queue: mpsc::UnboundedSender<Item>,
    capacity: usize,
}

impl Sender {
    /// A sender with room for this many bytes, and what the driver needs of it.
    pub(super) fn new(capacity: usize) -> (Self, Arc<Shared>, mpsc::UnboundedReceiver<Item>) {
        // One message takes its permits at once, and their number is a u32.
        let capacity = capacity.clamp(1, 1 << 30);
        let (closing, _) = watch::channel(None);
        let shared = Arc::new(Shared {
            room: Arc::new(Semaphore::new(capacity)),
            closing,
            control: Mutex::default(),
            wake: Notify::new(),
        });
        // Every message in it holds a part of `room`, which is its upper end.
        let (queue, items) = mpsc::unbounded_channel();
        let sender = Self {
            shared: Arc::clone(&shared),
            queue,
            capacity,
        };
        (sender, shared, items)
    }

    /// Queues a message, and waits for room when the other side is slow. Returns before the
    /// message has arrived there.
    pub async fn send(&self, message: Message) -> Result<(), SendError> {
        let room = Arc::clone(&self.shared.room)
            .acquire_many_owned(self.cost(&message))
            .await
            .map_err(|_| SendError::Closed)?;
        self.put(message, room)
    }

    /// Queues a message only when there is room now. For live video: after
    /// [`SendError::Behind`] the caller drops this frame and all others up to the next key
    /// frame, and tries that one.
    pub fn try_send(&self, message: Message) -> Result<(), SendError> {
        let room = Arc::clone(&self.shared.room)
            .try_acquire_many_owned(self.cost(&message))
            .map_err(|error| match error {
                tokio::sync::TryAcquireError::NoPermits => SendError::Behind,
                tokio::sync::TryAcquireError::Closed => SendError::Closed,
            })?;
        self.put(message, room)
    }

    /// Starts the end: what waits is still sent, then the goodbye, and nothing is queued any
    /// more. A connection that is ending already keeps its first reason. A code that is never
    /// sent, such as [`super::code::NONE`], sends a goodbye without one. A reason is cut at 123
    /// bytes.
    pub fn close(&self, code: u16, reason: &str) {
        if self.shared.begin(Closed::us(code, reason)) {
            // An error means that the driver is gone, and the connection with it.
            let _ = self.queue.send(Item::Close(close_payload(code, reason)));
        }
    }

    /// Waits until the connection is over.
    pub async fn finished(&self) {
        // The driver holds the other end of the queue as long as it runs.
        self.queue.closed().await;
    }

    pub(super) fn why(&self) -> Closed {
        self.shared.why()
    }

    fn put(&self, message: Message, room: OwnedSemaphorePermit) -> Result<(), SendError> {
        self.queue
            .send(Item::Message(message, room))
            .map_err(|_| SendError::Closed)
    }

    fn cost(&self, message: &Message) -> u32 {
        let cost = message.size().saturating_add(OVERHEAD).min(self.capacity);
        u32::try_from(cost).unwrap_or(u32::MAX)
    }
}

/// Why a message was not queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendError {
    /// The other side is too slow: the queue has no room for this message now.
    Behind,
    /// The connection is over or ending. [`WebSocket::receive`] says why.
    Closed,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Behind => "the other side takes the messages too slowly",
            Self::Closed => "the connection is closed",
        })
    }
}

impl std::error::Error for SendError {}

/// What waits to be sent. A message gives its room back once it is written.
pub(super) enum Item {
    Message(Message, OwnedSemaphorePermit),
    /// The payload of the goodbye.
    Close(Vec<u8>),
}

/// What goes ahead of the queue.
#[derive(Default)]
pub(super) struct Control {
    /// Only the latest ping is answered, as the RFC allows, so a flood of them fills nothing.
    pub(super) pong: Option<Vec<u8>>,
    pub(super) ping: bool,
    /// The payload of a goodbye that does not wait for the queue.
    pub(super) close: Option<Vec<u8>>,
}

pub(super) struct Shared {
    room: Arc<Semaphore>,
    /// Why the connection ends, once it does. The first reason stays.
    closing: watch::Sender<Option<Closed>>,
    control: Mutex<Control>,
    wake: Notify,
}

impl Shared {
    /// Starts the end of the connection. `false` when it had begun already.
    pub(super) fn begin(&self, closed: Closed) -> bool {
        let first = self.closing.send_if_modified(|now| {
            let first = now.is_none();
            if first {
                *now = Some(closed);
            }
            first
        });
        self.room.close();
        first
    }

    /// Waits until the end begins.
    pub(super) async fn closing(&self) {
        let mut closing = self.closing.subscribe();
        // The sender is `self`, so this has no error.
        let _ = closing.wait_for(Option::is_some).await;
    }

    pub(super) fn why(&self) -> Closed {
        let known = self.closing.borrow().clone();
        known.unwrap_or_else(|| Closed::broken("it was cut off"))
    }

    /// Changes what goes ahead of the queue and wakes the writer.
    pub(super) fn ask(&self, change: impl FnOnce(&mut Control)) {
        change(&mut self.control.lock().unwrap_or_else(PoisonError::into_inner));
        self.wake.notify_one();
    }

    pub(super) fn asked(&self) -> Control {
        std::mem::take(&mut *self.control.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Waits for the next [`Shared::ask`]; one that came before counts.
    pub(super) async fn woken(&self) {
        self.wake.notified().await;
    }
}
