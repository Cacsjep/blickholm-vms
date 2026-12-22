//! The serving side: declaring a route, answering its request, and running its handler once the
//! connection has changed.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bh_ws::Role;
use hyper::upgrade::OnUpgrade;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::sleep;

use super::drive::{Io, open};
use super::{Limits, WebSocket, code, handshake};
use crate::access::Access;
use crate::request::{Method, Request};
use crate::response::Response;
use crate::router::{RouteDescription, Router, Running, Work, contained};

/// How many WebSockets a router has at once. Fewer than the connections of a listener, so that
/// there is always room for ordinary requests.
const MAX_SOCKETS: usize = 200;
/// What a handler gets to finish after its connection ended.
const AFTER_END: Duration = Duration::from_secs(10);

type Handler = Arc<dyn Fn(Request, WebSocket) -> Running<()> + Send + Sync>;

/// What a route needs to open and serve a WebSocket.
#[derive(Clone)]
pub(crate) struct SocketRoute {
    path: String,
    limits: Limits,
    handler: Handler,
}

impl Router {
    /// Adds a route that is a WebSocket. Path and access are like those of [`Router::route`], and
    /// everything is checked before the connection changes; over the network a page of another
    /// server is refused as well. The handler gets the request that opened it, with caller, user,
    /// path values and query, and the open connection. The connection is closed when the handler
    /// returns, and the handler is stopped 10 seconds after the connection has ended.
    ///
    /// Who may call is checked only here: a connection outlives the session that opened it, so
    /// the handler closes it when that matters.
    ///
    /// # Panics
    ///
    /// Like [`Router::route`].
    pub fn websocket<F, Fut>(
        &mut self,
        path: &str,
        access: Access,
        sentence: &str,
        limits: Limits,
        handler: F,
    ) -> &mut Self
    where
        F: Fn(Request, WebSocket) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let handler: Handler =
            Arc::new(move |request: Request, socket: WebSocket| -> Running<()> {
                Box::pin(handler(request, socket))
            });
        let description = RouteDescription {
            method: Method::Get,
            path: path.to_owned(),
            access,
            sentence: sentence.to_owned(),
        };
        let route = SocketRoute {
            path: path.to_owned(),
            limits,
            handler,
        };
        self.add(description, Work::Socket(route));
        self
    }
}

/// The room for the WebSockets of a router.
pub(crate) struct Room(Arc<Semaphore>);

impl Default for Room {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(MAX_SOCKETS)))
    }
}

/// Where the answer 101 leaves what goes on after it, for the task of the connection.
#[derive(Clone, Default)]
pub(crate) struct Slot(Arc<Mutex<Option<Opened>>>);

impl Slot {
    pub(crate) fn take(&self) -> Option<Opened> {
        self.lock().take()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Opened>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A WebSocket whose request was accepted.
pub(crate) struct Opened {
    route: SocketRoute,
    request: Request,
    upgrade: OnUpgrade,
    room: OwnedSemaphorePermit,
}

/// Answers a request that may use this route. After a 101 the rest is in `slot`.
pub(crate) fn accept(
    route: &SocketRoute,
    room: &Room,
    request: Request,
    upgrade: Option<OnUpgrade>,
    slot: &Slot,
) -> Response {
    let answer = match handshake::answer(&request.headers) {
        Ok(answer) => answer,
        Err(refusal) => return refusal,
    };
    let Some(upgrade) = upgrade else {
        return Response::error(
            400,
            "http.websocket_not_possible",
            "This connection cannot become a WebSocket: it needs HTTP/1.1.",
        );
    };
    let Ok(room) = Arc::clone(&room.0).try_acquire_owned() else {
        bh_log::warn!("A WebSocket was refused: {MAX_SOCKETS} are open already.");
        return Response::error(
            503,
            "http.too_many_websockets",
            "The service has too many open connections: close some pages and try again.",
        );
    };
    *slot.lock() = Some(Opened {
        route: route.clone(),
        request,
        upgrade,
        room,
    });
    answer
}

impl Opened {
    /// Runs the handler and the connection until both are done. `stop` completes when the
    /// service stops.
    pub(crate) async fn run(self, stop: impl Future<Output = ()>) {
        let Self {
            route,
            request,
            upgrade,
            room,
        } = self;
        let SocketRoute {
            path,
            limits,
            handler,
        } = route;
        let io = match upgrade.await {
            Ok(upgraded) => Io(upgraded),
            Err(error) => {
                bh_log::debug!("The WebSocket {path} did not come about: {error}");
                return;
            }
        };
        let (socket, driver) = open(io, Role::Server, limits);
        let sender = socket.sender();
        let handled = async {
            let late = async {
                sender.finished().await;
                sleep(AFTER_END).await;
            };
            tokio::select! {
                done = contained(async move { handler(request, socket).await }) => match done {
                    Ok(()) => sender.close(code::NORMAL, ""),
                    Err(reason) => {
                        bh_log::error!("The handler of the WebSocket {path} failed: {reason}");
                        sender.close(code::FAILED, "The service failed: see its log.");
                    }
                },
                () = late => {
                    bh_log::warn!("The handler of the WebSocket {path} went on after its end.");
                }
            }
        };
        let stopping = async {
            stop.await;
            sender.close(code::GOING_AWAY, "The service stops.");
            std::future::pending::<()>().await;
        };
        tokio::select! {
            _ = async { tokio::join!(driver, handled) } => {}
            () = stopping => {}
        }
        drop(room);
    }
}
