//! The database of a service: the connection to Postgres, the migrations that build its tables,
//! and the queries, which take and return the types of `bh-model`. It may use `bh-model` and
//! `bh-log`, and it is the only crate that names Postgres.
//!
//! It stores and reads and decides nothing: whether a registration may be accepted or a server
//! may connect is a rule of `bh-model`. Each feature is a module with its own SQL. The connection
//! is not encrypted, so the database has to run on the same computer.

mod connect;
mod error;
mod migrate;
mod registration;
mod setting;
mod user;

pub use connect::{ConnectOptions, Db};
pub use error::DbError;
