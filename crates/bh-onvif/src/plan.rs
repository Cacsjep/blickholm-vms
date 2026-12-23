//! What we make of the media of a camera: profiles of our own for video and metadata, the sound in
//! them, and the settings of their encoders. Decisions are plain functions over the camera's
//! answers; what asks the camera is thin around them.

pub mod carried;
pub mod choose;
pub mod keys;
pub mod metadata;
pub mod own;
pub mod parts;
pub mod sound;
pub mod streams;
