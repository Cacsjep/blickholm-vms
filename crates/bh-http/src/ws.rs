//! WebSocket (RFC 6455), both sides of it: messages in both directions over one connection, for
//! video and for the stream of changes. No compression and no subprotocols.
//!
//! A service declares a route with [`Router::websocket`](crate::Router::websocket); another
//! service opens it with [`Client::websocket`](crate::Client::websocket). Both get a
//! [`WebSocket`]. [`join`] passes everything between two of them. The frames themselves are
//! the matter of `bh-ws`.

mod drive;
pub(crate) mod handshake;
mod join;
mod server;
mod socket;

pub use bh_ws::{Closed, ClosedBy, Limits, Message, code};
pub use join::{Joined, join};
pub use socket::{SendError, Sender, WebSocket};

pub(crate) use drive::{Io, open_client};
pub(crate) use server::{Room, Slot, SocketRoute, accept};
