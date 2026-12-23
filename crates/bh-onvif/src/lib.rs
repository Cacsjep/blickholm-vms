//! Speaks ONVIF with a camera: signs in, says what the camera is and which streams it has, makes
//! stream profiles of our own and pulls its events. What is said stands in `bh-soap`, with the XML;
//! here are the connection, the sign-in and what we make of the answers. It may use `bh-soap`,
//! `bh-driver`, `bh-media`, `bh-model`, `bh-tls`, `bh-log`, `if-addrs`, `ring` and `tokio`.
//!
//! [`Camera::connect`] finds the way, HTTPS before HTTP, and signs in. [`Camera::profiles`] comes before the other calls for media: it
//! finds out whether the camera speaks Media2 or only the older Media. [`Camera::subscribe`] gives
//! a [`Subscription`] whose [`Subscription::next`] waits for events. [`Camera::call`] carries any
//! other question, for services that have no reader. [`plan`] makes and sets our own profiles.
//! [`search()`] finds cameras in a network.

mod call;
mod camera;
mod door;
mod events;
mod fault;
mod http;
mod judge;
pub mod plan;
mod search;
mod sign;
mod stream;
mod subscription;
#[cfg(test)]
mod tests;
mod token;
mod topics;

use bh_soap::{
    address, clean, device, discovery, element, media1, media2, profile, read, soap, time, write,
};

pub use bh_soap::device::{Information, Scopes};
pub use bh_soap::element::Element;
pub use bh_soap::profile::{Encoder, Multicast, Options, Profile, Rest, VideoSource};
pub use bh_soap::soap::{OPERATOR, Service, USER};
pub use bh_soap::write::{element, escape};
pub use camera::{Camera, Target};
pub use fault::Failure;
pub use search::{FoundCamera, search};
pub use subscription::Subscription;
pub use topics::{CameraEvent, EventSource};
