//! The one way every Blickholm interface speaks: HTTP/1.1 with JSON, served with the same routes
//! over HTTPS and over a local channel (a named pipe on Windows, a Unix socket on Linux), and the
//! two clients for it. It may use `hyper`, `http-body-util`, `tokio`, `ring`, `windows-sys`,
//! `bh-model`, `bh-log`, `bh-tls` and `bh-ws`; no other crate names `hyper`, and no type of it is
//! shown here.
//!
//! A service builds one [`Router`] and hands it to [`serve_https`] and [`serve_local`]. Who may
//! call a route is declared with the route ([`Access`]) and checked in one place, before the
//! handler runs. Over HTTPS only another service, calling with [`Client`], is asked for its
//! certificate; a browser never is, so [`Access::Peer`] refuses it. A route can also be a
//! WebSocket, see [`ws`].
//!
//! In a debug build only, `BH_TEST_LOCAL_ADMIN=1` at the start of [`serve_local`] makes every local
//! caller an administrator, for automatic tests; a release build has no such code.
//! The same holds for `BH_DEBUG_CHANNEL=<suffix>`: it becomes part of the name of the local channel
//! ([`LocalName::for_service`]), so that a second system can run on the same computer. Services,
//! `bh-ctl` and `bh-tray` find each other when they have the same value.

mod access;
mod adapter;
mod client;
mod files;
mod local;
mod path;
mod request;
mod response;
mod router;
mod serve;
mod session;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod win;
pub mod ws;

#[cfg(test)]
mod tests;

pub use access::{Access, Caller};
pub use client::{Client, ClientError, LocalClient, RawAnswer};
pub use local::LocalName;
pub use request::{Method, Request};
pub use response::Response;
pub use router::{RouteDescription, Router};
pub use serve::{ServeError, serve_https, serve_local};
pub use session::SESSION_COOKIE;

/// The largest body of a request or an answer that is read, in bytes.
pub const MAX_BODY: usize = 1024 * 1024;

/// Makes the handler of a route or an action of an `async fn(State, Request)` or
/// `async fn(State, Order<...>)`.
pub fn with<S, A, H, Fut>(
    state: &S,
    handler: H,
) -> impl Fn(A) -> Fut + Send + Sync + 'static + use<S, A, H, Fut>
where
    S: Clone + Send + Sync + 'static,
    A: 'static,
    H: Fn(S, A) -> Fut + Send + Sync + 'static,
    Fut: Future + Send + 'static,
{
    let state = state.clone();
    move |asked| handler(state.clone(), asked)
}
