//! Our own RTSP client: signs in to a camera, says which streams it has, holds one ready without
//! sending, and hands on its pictures (H.264, H.265), sound or ONVIF metadata as whole frames of
//! `bh-media`. RTSP 1.0, IPv4; the frames come over UDP, TCP, HTTP or TLS ([`Transport`]). It may use
//! `bh-driver`, `bh-media`, `bh-model`, `bh-rtp`, `bh-tls`, `bh-log` and `tokio`.
//!
//! [`connect`] signs in and describes. [`Described::prepare`] gives a [`Session`] that is ready;
//! [`Session::start`] lets the frames flow into a `bh_driver::Sink`, the first of them a key
//! frame, and [`Session::pause`] stops them. Dropping the session ends it in the camera too.
//!
//! Encrypted RTSP ([`connect_secure`]) has everything inside one TLS connection, the frames too.
//! It never goes over UDP, where they would be open to read: encrypted RTP (SRTP) is not built,
//! and neither is RTSP inside HTTPS. It never changes to an open transport by itself.
//!
//! Everything a camera sends is read by plain functions over bytes, each with an upper end.

mod connection;
mod message;
mod rtcp;
mod sdp;
mod secure;
mod session;
mod sign;
mod target;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod transport;
mod udp;
mod url;
mod wire;

pub use sdp::{Track, TrackKind};
pub use session::{Counts, Described, Session, Started, connect, connect_secure};
pub use target::{Limits, Target};
pub use transport::{InUse, SECURE_PORT, Transport};
pub use url::{RtspUrl, UrlError};
