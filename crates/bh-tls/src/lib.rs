//! The certificate of a service and the encrypted connection between services: the certificate
//! and its key as files in one folder, made when missing and exchangeable while the service runs,
//! and TLS in which each side is recognised by the fingerprint of the certificate it shows. It
//! may use `bh-model` and `bh-log`, the file system and TCP sockets, and it is the only crate
//! that names rustls, rcgen and the other certificate crates.
//!
//! There is no certificate authority. The handshake proves that the other side holds the private
//! key of the certificate it shows; whether that certificate is welcome is the caller's decision,
//! made by its fingerprint.
//!
//! Only a service is asked for a certificate. [`Connector`] offers a protocol name of our own in
//! the first message of the handshake (ALPN), and [`Acceptor`] asks whoever offers it. Everybody
//! else, a browser above all, is never asked and has no fingerprint.
//!
//! [`connect_device`] is the way to a camera or another device that is not ours: the same trust by
//! fingerprint, without showing it a certificate.

mod client;
mod current;
mod device;
mod error;
mod files;
mod identity;
mod info;
mod make;
mod pem;
mod server;
mod stream;
#[cfg(test)]
mod tests;
mod verify;

pub use client::{Connector, Trust};
pub use device::{DeviceTlsError, connect_device};
pub use error::TlsError;
pub use files::{load_or_create, replace_from_pem, replace_from_pfx};
pub use identity::Identity;
pub use info::CertInfo;
pub use server::Acceptor;
pub use stream::TlsStream;

/// The protocol name (ALPN) by which one of our services is told from a browser. It proves
/// nothing: who a service is, its certificate says.
pub(crate) const PEER_PROTOCOL: &[u8] = b"bh-peer/1";
