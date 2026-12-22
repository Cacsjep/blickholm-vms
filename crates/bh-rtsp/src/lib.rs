//! Our own RTSP client: signs in to a camera, says which streams it has, holds one ready without
//! sending, and hands on its H.264 or H.265 pictures as whole frames of `bh-media`. RTSP 1.0 over
//! one TCP connection, IPv4, no UDP port. It may use `bh-driver`, `bh-media`, `bh-log` and `tokio`.
//!
//! [`connect`] signs in and describes. [`Described::prepare`] gives a [`Session`] that is ready;
//! [`Session::start`] lets the frames flow into a `bh_driver::Sink`, the first of them a key
//! frame, and [`Session::pause`] stops them. Dropping the session ends it in the camera too.
//!
//! Everything a camera sends is read by plain functions over bytes, each with an upper end.

mod assemble;
mod base64;
mod bits;
mod connection;
mod h264;
mod h265;
mod message;
mod rtcp;
mod rtp;
mod sdp;
mod session;
mod sign;
mod sps;
mod target;
#[cfg(test)]
mod testing;
mod units;
mod url;

pub use sdp::{Track, TrackKind};
pub use session::{Counts, Described, Session, Started, connect};
pub use target::{Limits, Target};
pub use url::{RtspUrl, UrlError};
