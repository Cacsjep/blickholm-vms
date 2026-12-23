//! The one data model of Blickholm VMS: the types every service shares and the rules that say
//! which values are valid. It may use the standard library's plain types and `serde`, and no
//! I/O, async runtime, clock or randomness.
//!
//! Values that come from outside are checked while they are read, so a type that exists is a
//! type that passed its rule.

pub mod access;
pub mod action;
pub mod audit;
pub mod change;
pub mod choice;
pub mod device;
pub mod error;
pub mod fingerprint;
pub mod id;
pub mod key;
pub mod name;
pub mod number;
pub mod plan;
pub mod registration;
pub mod rule;
pub mod server;
pub mod service;
pub mod site;
pub mod source;
pub mod storage;
pub mod stream;
pub mod text;
pub mod user;
