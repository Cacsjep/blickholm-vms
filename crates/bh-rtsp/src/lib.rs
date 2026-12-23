//! Our own RTSP client: signs in to a camera, says which streams it has, holds one ready without
//! sending, and hands on its pictures (H.264, H.265), sound or ONVIF metadata as whole frames of
//! `bh-media`. RTSP 1.0, IPv4; the frames come over UDP, TCP, HTTP, TLS or HTTPS ([`Transport`]).
//! It may use `bh-driver`, `bh-media`, `bh-model`, `bh-rtp`, `bh-rtsp-wire`, `bh-tls`, `bh-log` and
//! `tokio`.
//!
//! [`connect`] signs in and describes. [`Described::prepare`] gives a [`Session`] that is ready;
//! [`Session::start`] lets the frames flow into a `bh_driver::Sink`, the first of them a key
//! frame, and [`Session::pause`] stops them. Dropping the session ends it in the camera too.
//!
//! Encrypted RTSP has everything inside TLS, the frames too: one connection of its own (RTSPS) or
//! the tunnel through HTTPS. [`connect_encrypted`] finds which of them the camera has,
//! [`connect_secure`] takes the one it is told. Neither goes over UDP, where the frames would be
//! open to read (encrypted RTP, SRTP, is not built), nor changes to an open transport.
//!
//! Everything a camera sends is read by plain functions over bytes, each with an upper end: those
//! of `bh-rtsp-wire` for RTSP, those of `bh-rtp` for descriptions and packets. The camera of the
//! tests is `bh-fake-camera`.

mod connection;
mod secure;
mod session;
mod sign;
mod target;
mod transport;
mod tunnel;
mod udp;
mod wire;

pub use bh_rtp::sdp::{Track, TrackKind};
pub use bh_rtsp_wire::url::{RtspUrl, UrlError};
pub use secure::connect_encrypted;
pub use session::{Counts, Described, Session, Started, connect, connect_secure};
pub use target::{Limits, Target};
pub use transport::{HTTPS_PORT, InUse, SECURE_PORT, Transport, encrypted_ways};
