//! What is said between us and an ONVIF camera, without a connection: the questions and answers of
//! the device and media services and of the search in a network, the envelope and the faults of
//! SOAP, HTTP as text. The only place with an XML parser: it may use `bh-media`, `bh-model`,
//! `tokio` for the reading, and `roxmltree`, which no other crate names.
//!
//! What a camera sends is read by plain functions over bytes, each with an upper end. The requests
//! are templates of our own in which every value is escaped.

pub mod address;
pub mod clean;
pub mod device;
pub mod discovery;
pub mod element;
pub mod fault;
pub mod guard;
pub mod http;
pub mod media1;
pub mod media2;
pub mod profile;
pub mod read;
pub mod soap;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;
pub mod time;
pub mod write;
