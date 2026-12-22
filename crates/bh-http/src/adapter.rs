//! What stands between `hyper` and `tokio`: the stream, the timer, and reading a body to its
//! limit.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};

use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Incoming};
use hyper::rt::ReadBufCursor;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::MAX_BODY;

/// How long the other side may take to accept what was written, before the connection is given
/// up. Without it a client that never reads its answer would hold a connection for ever.
const WRITE_LIMIT: Duration = Duration::from_secs(60);

/// How much of a body that is not wanted is still read. A sender that is still writing when the
/// connection closes sees a broken connection instead of the refusal.
const MAX_DRAINED: usize = 8 * MAX_BODY;

/// Shows a `tokio` stream to `hyper`.
pub(crate) struct Stream<S> {
    inner: S,
    /// `hyper` lends memory that is not initialised, and filling it directly is unsafe code. A
    /// copy through this buffer is not.
    buffer: Vec<u8>,
    /// Runs from the first write that has to wait until everything is flushed.
    write_limit: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<S> Stream<S> {
    pub(crate) fn new(inner: S) -> Self {
        Self {
            inner,
            buffer: vec![0; 8 * 1024],
            write_limit: None,
        }
    }

    fn limited<T>(
        &mut self,
        cx: &mut Context<'_>,
        progress: Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        if progress.is_ready() {
            return progress;
        }
        let limit = self
            .write_limit
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(WRITE_LIMIT)));
        ready!(limit.as_mut().poll(cx));
        Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
    }
}

impl<S: AsyncRead + Unpin> hyper::rt::Read for Stream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        mut wanted: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let mut buffer = ReadBuf::new(&mut this.buffer);
        let mut part = buffer.take(wanted.remaining());
        ready!(Pin::new(&mut this.inner).poll_read(cx, &mut part))?;
        wanted.put_slice(part.filled());
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> hyper::rt::Write for Stream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let progress = Pin::new(&mut this.inner).poll_write(cx, data);
        this.limited(cx, progress)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let progress = Pin::new(&mut this.inner).poll_flush(cx);
        ready!(this.limited(cx, progress))?;
        this.write_limit = None;
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let progress = Pin::new(&mut this.inner).poll_shutdown(cx);
        this.limited(cx, progress)
    }
}

/// Gives `hyper` the clock of `tokio`, for the time limit on the head of a request.
pub(crate) struct Timer;

struct Sleep(Pin<Box<tokio::time::Sleep>>);

impl hyper::rt::Timer for Timer {
    fn sleep(&self, duration: Duration) -> Pin<Box<dyn hyper::rt::Sleep>> {
        Box::pin(Sleep(Box::pin(tokio::time::sleep(duration))))
    }

    fn sleep_until(&self, deadline: Instant) -> Pin<Box<dyn hyper::rt::Sleep>> {
        Box::pin(Sleep(Box::pin(tokio::time::sleep_until(deadline.into()))))
    }
}

impl hyper::rt::Sleep for Sleep {}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        self.0.as_mut().poll(cx)
    }
}

/// Why a body could not be read.
pub(crate) enum BodyError {
    TooLarge,
    Broken(hyper::Error),
}

/// Reads a body of at most [`MAX_BODY`] bytes.
pub(crate) async fn read_body(body: &mut Incoming) -> Result<Bytes, BodyError> {
    let mut kept = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(BodyError::Broken)?;
        // Trailers are not data, and nothing here uses them.
        let Some(data) = frame.data_ref() else {
            continue;
        };
        if data.len() > MAX_BODY.saturating_sub(kept.len()) {
            return Err(BodyError::TooLarge);
        }
        kept.extend_from_slice(data);
    }
    Ok(kept.into())
}

/// Reads what is left of a body and forgets it, up to a limit.
pub(crate) async fn drain(body: &mut Incoming) {
    if usize::try_from(body.size_hint().lower()).is_ok_and(|size| size > MAX_DRAINED) {
        return;
    }
    let mut seen: usize = 0;
    while seen <= MAX_DRAINED {
        let Some(Ok(frame)) = body.frame().await else {
            return;
        };
        seen = seen.saturating_add(frame.data_ref().map_or(0, Bytes::len));
    }
}
