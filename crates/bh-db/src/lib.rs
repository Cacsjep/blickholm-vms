//! The database of a service: the connection to Postgres, the migrations that build its tables,
//! and the queries, which take and return the types of `bh-model`. It may use `bh-model` and
//! `bh-log`, and it is the only crate that names Postgres.
//!
//! It stores and reads and decides nothing: whether a server may be accepted or may connect, and
//! what a user is allowed, is a rule of `bh-model`. Each feature is a module with its own SQL.
//! The connection is not encrypted, so the database has to run on the same computer.

mod access;
mod audit;
mod config;
mod connect;
mod device;
mod error;
mod json;
mod key;
mod migrate;
mod plan;
mod revision;
mod rule;
mod server;
mod setting;
mod site;
mod storage;
mod user;

pub use audit::AUDIT_PAGE;
pub use config::ServerPart;
pub use connect::{ConnectOptions, Db};
pub use device::{DEVICE_PAGE, SealedPassword};
pub use error::DbError;
