//! Speaks ONVIF with a camera: signs in, says what the camera is and which streams it has, makes
//! stream profiles of our own and pulls its events. The only place with XML. It may use
//! `bh-driver`, `bh-media`, `bh-model`, `bh-tls`, `bh-log`, `ring`, `tokio` and `roxmltree`, which
//! no other crate names.
//!
//! [`Camera::connect`] finds the way, HTTPS before HTTP, and signs in. [`Camera::profiles`] comes before the other calls for media: it
//! finds out whether the camera speaks Media2 or only the older Media. [`Camera::subscribe`] gives
//! a [`Subscription`] whose [`Subscription::next`] waits for events. [`Camera::call`] carries any
//! other question, for services that have no reader here.
//!
//! What a camera sends is read by plain functions over bytes, each with an upper end. The requests
//! are templates of our own in which every value is escaped.

mod address;
mod camera;
mod clean;
mod device;
mod door;
mod element;
mod events;
mod fault;
mod guard;
mod http;
mod judge;
mod media1;
mod media2;
mod profile;
mod read;
mod sign;
mod soap;
mod stream;
mod subscription;
#[cfg(test)]
mod tests;
mod time;
mod token;
mod topics;
mod write;

pub use camera::{Camera, Target};
pub use device::{Information, Scopes};
pub use element::Element;
pub use fault::Failure;
pub use profile::{Encoder, Multicast, Options, Profile, Rest, VideoSource};
pub use soap::{OPERATOR, Service, USER};
pub use subscription::Subscription;
pub use topics::{CameraEvent, EventSource};
pub use write::{element, escape};
