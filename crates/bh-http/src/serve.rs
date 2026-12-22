//! Accepting connections on both channels, with their limits, and answering what comes in.

use std::convert::Infallible;
use std::fmt;
use std::io;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use bh_model::user::User;
use hyper::body::Incoming;
use hyper::http::request::Parts;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::upgrade::OnUpgrade;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

use crate::access::Caller;
use crate::adapter::{BodyError, Stream, Timer, drain, read_body};
use crate::files;
use crate::local::{LocalName, system};
use crate::path::pairs;
use crate::request::{Method, Request};
use crate::response::Response;
use crate::router::{Route, Router, Values, Work};
use crate::session::{check_origin, check_page, check_user};
use crate::ws::{self, Slot};

const MAX_CONNECTIONS: usize = 256;
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(10);
/// Also ends a connection that is kept open and sends no further request.
const HEAD_LIMIT: Duration = Duration::from_secs(10);
const REQUEST_LIMIT: Duration = Duration::from_secs(60);
/// What running requests get after the stop.
const GRACE: Duration = Duration::from_secs(10);
/// The largest request line with all headers.
const MAX_HEAD: usize = 64 * 1024;
/// The pause after a failed accept: when the system has no handles left, trying again at once
/// only burns a processor.
const ACCEPT_PAUSE: Duration = Duration::from_millis(200);

/// A local channel that could not be opened.
#[derive(Debug)]
pub struct ServeError {
    name: LocalName,
    reason: io::Error,
}

impl fmt::Display for ServeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The local channel {} could not be opened ({}): stop the program that uses it \
             already, and check that this one may create it.",
            self.name, self.reason
        )
    }
}

impl std::error::Error for ServeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.reason)
    }
}

/// Serves the routes over HTTPS until `stop` completes; running requests then get 10 seconds.
/// Returns when every connection is closed.
pub async fn serve_https(
    listener: TcpListener,
    acceptor: bh_tls::Acceptor,
    router: Arc<Router>,
    stop: impl Future<Output = ()> + Send + 'static,
) {
    let mut connections = Connections::new();
    let mut stop = pin!(stop);
    loop {
        let next = async {
            let room = connections.room().await;
            (room, listener.accept().await)
        };
        let (room, accepted) = tokio::select! {
            () = &mut stop => break,
            next = next => next,
        };
        match accepted {
            Ok((tcp, addr)) => {
                let secure = secured(
                    tcp,
                    addr,
                    acceptor.clone(),
                    Arc::clone(&router),
                    connections.stopping(),
                );
                connections.add(room, secure);
            }
            Err(error) => {
                bh_log::warn!("A network connection could not be accepted: {error}");
                sleep(ACCEPT_PAUSE).await;
            }
        }
    }
    drop(listener);
    connections.finish().await;
}

/// Serves the routes to programs on this computer until `stop` completes; running requests then
/// get 10 seconds. Returns when every connection is closed, or at once when the channel cannot
/// be opened.
pub async fn serve_local(
    name: &LocalName,
    router: Arc<Router>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<(), ServeError> {
    let mut listener = system::Listener::bind(name.path())
        .await
        .map_err(|reason| ServeError {
            name: name.clone(),
            reason,
        })?;
    #[cfg(debug_assertions)]
    let test_admin = local_admin(std::env::var_os("BH_TEST_LOCAL_ADMIN").as_deref(), false);
    #[cfg(debug_assertions)]
    if test_admin {
        bh_log::warn!(
            "BH_TEST_LOCAL_ADMIN is set, a setting of test builds: every local caller of {name} \
             counts as an administrator."
        );
    }
    let mut connections = Connections::new();
    let mut stop = pin!(stop);
    loop {
        let next = async {
            let room = connections.room().await;
            (room, listener.accept().await)
        };
        let (room, accepted) = tokio::select! {
            () = &mut stop => break,
            next = next => next,
        };
        match accepted {
            Ok(stream) => {
                let local = identified(
                    stream,
                    Arc::clone(&router),
                    connections.stopping(),
                    #[cfg(debug_assertions)]
                    test_admin,
                );
                connections.add(room, local);
            }
            Err(error) => {
                bh_log::warn!("A local connection could not be accepted: {error}");
                sleep(ACCEPT_PAUSE).await;
            }
        }
    }
    drop(listener);
    connections.finish().await;
    Ok(())
}

/// The connections of one listener: how many there may be, and their end.
struct Connections {
    room: Arc<Semaphore>,
    tasks: JoinSet<()>,
    stopping: watch::Sender<bool>,
}

impl Connections {
    fn new() -> Self {
        Self {
            room: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            tasks: JoinSet::new(),
            stopping: watch::Sender::new(false),
        }
    }

    /// Waits until there is room for one more. `None` never happens, because the semaphore is
    /// never closed.
    async fn room(&mut self) -> Option<OwnedSemaphorePermit> {
        while self.tasks.try_join_next().is_some() {}
        Arc::clone(&self.room).acquire_owned().await.ok()
    }

    fn stopping(&self) -> watch::Receiver<bool> {
        self.stopping.subscribe()
    }

    fn add(
        &mut self,
        room: Option<OwnedSemaphorePermit>,
        connection: impl Future<Output = ()> + Send + 'static,
    ) {
        self.tasks.spawn(async move {
            connection.await;
            drop(room);
        });
    }

    async fn finish(mut self) {
        self.stopping.send_replace(true);
        let all = async { while self.tasks.join_next().await.is_some() {} };
        if timeout(GRACE, all).await.is_err() {
            bh_log::warn!(
                "{} connections were still busy at the stop and are cut off.",
                self.tasks.len()
            );
            self.tasks.shutdown().await;
        }
    }
}

/// One network connection from its handshake to its end.
async fn secured(
    tcp: TcpStream,
    addr: std::net::SocketAddr,
    acceptor: bh_tls::Acceptor,
    router: Arc<Router>,
    stopping: watch::Receiver<bool>,
) {
    // Answers are small and written whole; waiting to fill a packet only delays them.
    let _ = tcp.set_nodelay(true);
    match timeout(HANDSHAKE_LIMIT, acceptor.accept(tcp)).await {
        Ok(Ok((stream, fingerprint))) => {
            let caller = Caller::Network { addr, fingerprint };
            connection(stream, caller, router, stopping).await;
        }
        Ok(Err(error)) => bh_log::debug!("The TLS handshake with {addr} failed: {error}"),
        Err(_) => bh_log::debug!("The TLS handshake with {addr} took too long."),
    }
}

/// Whether a local caller counts as an administrator, given the value of `BH_TEST_LOCAL_ADMIN`
/// and what the system says about the caller. Only test builds have it.
#[cfg(debug_assertions)]
fn local_admin(variable: Option<&std::ffi::OsStr>, real: bool) -> bool {
    real || variable.is_some_and(|value| value == "1")
}

/// One local connection from the question who it is to its end.
async fn identified(
    stream: system::ServerStream,
    router: Arc<Router>,
    stopping: watch::Receiver<bool>,
    #[cfg(debug_assertions)] test_admin: bool,
) {
    match system::caller_is_admin(&stream).await {
        Ok(admin) => {
            #[cfg(debug_assertions)]
            let admin = test_admin || admin;
            connection(stream, Caller::Local { admin }, router, stopping).await;
        }
        Err(error) => bh_log::debug!("A local connection sent nothing: {error}"),
    }
}

async fn connection<S>(
    stream: S,
    caller: Caller,
    router: Arc<Router>,
    mut stopping: watch::Receiver<bool>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let opened = Slot::default();
    let slot = opened.clone();
    let service = service_fn(move |request: hyper::Request<Incoming>| {
        let router = Arc::clone(&router);
        let caller = caller.clone();
        let slot = slot.clone();
        async move {
            let answer = answer(&router, caller, request, &slot).await;
            Ok::<_, Infallible>(answer.into_http())
        }
    });
    let mut builder = http1::Builder::new();
    builder
        .timer(Timer)
        .header_read_timeout(HEAD_LIMIT)
        .max_buf_size(MAX_HEAD);
    let connection = builder.serve_connection(Stream::new(stream), service);
    let mut connection = pin!(connection.with_upgrades());
    let ended = tokio::select! {
        ended = connection.as_mut() => ended,
        () = stopped(&mut stopping) => {
            connection.as_mut().graceful_shutdown();
            connection.await
        }
    };
    if let Err(error) = ended {
        bh_log::debug!("A connection ended early: {error}");
        return;
    }
    if let Some(socket) = opened.take() {
        socket.run(stopped(&mut stopping)).await;
    }
}

async fn stopped(stopping: &mut watch::Receiver<bool>) {
    // An error means that the listener is gone, which is a stop too.
    let _ = stopping.wait_for(|stop| *stop).await;
}

async fn answer(
    router: &Router,
    caller: Caller,
    request: hyper::Request<Incoming>,
    slot: &Slot,
) -> Response {
    match timeout(REQUEST_LIMIT, handle(router, caller, request, slot)).await {
        Ok(answer) => answer,
        Err(_) => {
            bh_log::warn!(
                "A request was given up after {} s.",
                REQUEST_LIMIT.as_secs()
            );
            Response::error(
                503,
                "http.timed_out",
                "The request took too long and was given up: try it again.",
            )
        }
    }
}

async fn handle(
    router: &Router,
    caller: Caller,
    request: hyper::Request<Incoming>,
    slot: &Slot,
) -> Response {
    let (mut head, mut body) = request.into_parts();
    // Everything that can refuse comes before the body is kept.
    let Accepted {
        route,
        values,
        query,
        user,
    } = match accept(router, &caller, &head).await {
        Ok(accepted) => accepted,
        Err(refusal) => {
            drain(&mut body).await;
            return refusal;
        }
    };
    let content = match read_body(&mut body).await {
        Ok(content) => content,
        Err(BodyError::TooLarge) => {
            drain(&mut body).await;
            return Response::error(
                413,
                "http.body_too_large",
                "The body of the request is larger than 1 MiB.",
            );
        }
        Err(BodyError::Broken(_)) => {
            return Response::error(
                400,
                "http.body_incomplete",
                "The body of the request could not be read to its end.",
            );
        }
    };
    let request = Request {
        method: route.method(),
        path: head.uri.path().to_owned(),
        values,
        query,
        headers: head.headers,
        body: content,
        caller,
        user,
    };
    match route.work() {
        Work::Answer(handler) => route.run(handler, request).await,
        Work::Socket(socket) => {
            let upgrade = head.extensions.remove::<OnUpgrade>();
            ws::accept(socket, router.sockets(), request, upgrade, slot)
        }
    }
}

/// What is known of a request that may reach its handler.
struct Accepted<'a> {
    route: &'a Route,
    values: Values,
    query: Values,
    user: Option<User>,
}

/// The route of a request, or the finished answer: a refusal, or a file of the page.
async fn accept<'a>(
    router: &'a Router,
    caller: &Caller,
    head: &Parts,
) -> Result<Accepted<'a>, Response> {
    let (method, path) = (head.method.as_str(), head.uri.path());
    let (route, values) = match router.find(Method::parse(method), path, caller) {
        Ok(found) => found,
        Err(refusal) if refusal.status() == 404 => {
            let Some(wanted) = router.file(method, path) else {
                return Err(refusal);
            };
            return Err(files::read(wanted).await.unwrap_or(refusal));
        }
        Err(refusal) => return Err(refusal),
    };
    let Some(query) = pairs(head.uri.query().unwrap_or("")) else {
        return Err(Response::error(
            400,
            "http.bad_query",
            "The query of the request is not valid.",
        ));
    };
    if matches!(caller, Caller::Network { .. }) {
        match route.work() {
            Work::Answer(_) => check_origin(route.method(), &head.headers)?,
            // A browser lets any page open one, with the cookies of this server.
            Work::Socket(_) => check_page(&head.headers)?,
        }
    }
    let user = router.user(caller, &head.headers).await;
    check_user(route.access(), user.as_ref())?;
    Ok(Accepted {
        route,
        values,
        query,
        user,
    })
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use std::ffi::OsStr;

    use super::local_admin;

    #[test]
    fn a_test_build_can_count_every_local_caller_as_administrator() {
        assert!(local_admin(Some(OsStr::new("1")), false));
        for unset in [None, Some(OsStr::new("")), Some(OsStr::new("0"))] {
            assert!(!local_admin(unset, false), "{unset:?}");
            assert!(local_admin(unset, true), "{unset:?}");
        }
    }
}
