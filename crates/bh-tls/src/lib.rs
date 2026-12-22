//! The certificate of a service and the encrypted connection between services: the certificate
//! and its key as files in one folder, made when missing and exchangeable while the service runs,
//! and TLS in which each side is recognised by the fingerprint of the certificate it shows. It
//! may use `bh-model` and `bh-log`, the file system and TCP sockets, and it is the only crate
//! that names rustls, rcgen and the other certificate crates.
//!
//! There is no certificate authority. The handshake proves that the other side holds the private
//! key of the certificate it shows; whether that certificate is welcome is the caller's decision,
//! made by its fingerprint.

mod client;
mod current;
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
pub use error::TlsError;
pub use files::{load_or_create, replace_from_pem, replace_from_pfx};
pub use identity::Identity;
pub use info::CertInfo;
pub use server::Acceptor;
pub use stream::TlsStream;
