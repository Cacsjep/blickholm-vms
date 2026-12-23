//! How a person gets into the management server: signing in and out, the sessions, the limits on
//! failed tries, and the first set-up, which makes the first administrator. It may use `serde`,
//! `tokio` and our crates of layers 0 to 2; it knows nothing of the service it runs in, which gives
//! it the [`Database`].
//!
//! The service adds the routes with [`session::add`] and [`setup::add`], and runs
//! [`session::clean`] and [`setup::remind`] beside them.

mod password;
pub mod session;
pub mod setup;

use std::sync::Arc;

use bh_db::{Db, DbError};
use bh_http::Response;
use bh_model::error::ApiError;

/// Asks the service for the database in use, anew every time, because it can be exchanged. Clones
/// are the same one.
#[derive(Clone)]
pub struct Database(Arc<dyn Fn() -> Result<Db, ApiError> + Send + Sync>);

impl Database {
    pub fn new(state: impl Fn() -> Result<Db, ApiError> + Send + Sync + 'static) -> Self {
        Self(Arc::new(state))
    }

    /// The database, or why there is none right now.
    fn state(&self) -> Result<Db, ApiError> {
        (self.0)()
    }

    /// The database, or the finished 503 that says why there is none right now.
    fn get(&self) -> Result<Db, Response> {
        self.state().map_err(|why| Response::from_error(503, why))
    }
}

/// The answer to a request whose query failed, which is written to the log on the way.
fn query_failed(problem: &DbError) -> Response {
    bh_log::warn!(
        "A request failed in the database ({}): {problem}",
        problem.code()
    );
    let status = match problem {
        DbError::Duplicate { .. } => 409,
        DbError::BadValue { .. } | DbError::Other { .. } => 500,
        _ => 503,
    };
    Response::from_error(status, problem.api_error())
}
