//! Decodes H.264 and H.265 in software to a small grey picture, for the layers that look at it.
//! The only crate that knows FFmpeg. Its libraries are loaded at run time by [`load`], never
//! linked, so building needs no FFmpeg. It may use `bh-media`, `bh-model` for the form of an
//! error and `windows-sys` to load a library. For the worker program: a fault in FFmpeg ends the
//! process it runs in.
//!
//! `unsafe` stands only in `ffi` (what FFmpeg looks like), `handle` (its objects, each with an
//! owner) and `system` (loading a library).

mod decoder;
mod error;
mod ffi;
mod handle;
mod layout;
mod library;
mod release;
mod system;
mod units;

pub use decoder::{Decoder, Grey};
pub use error::{DecodeError, LoadError};
pub use layout::MAX_SIDE;
pub use library::{Library, load};
