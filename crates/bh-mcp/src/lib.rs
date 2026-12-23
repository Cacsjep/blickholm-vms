//! Programs that use the product over MCP, the Model Context Protocol: their access keys, the
//! tools made from the actions, and the plans, in which everything they want to change waits for
//! a person. It may use `serde` and our crates of layers 0 to 2; it knows nothing of the service
//! it runs in, which gives it the database and its actions ([`House`]).
//!
//! The service adds the actions for keys and plans with [`add_actions`] and the one address for
//! programs with [`add_route`].

mod door;
mod keys;
mod plans;
mod protocol;
mod said;
mod tools;

use bh_action::{Catalogue, CatalogueError};
use bh_db::{Db, DbError};
use bh_model::error::ApiError;

pub use door::{House, PATH, add_route};
pub use plans::Plans;

/// The database in use.
type Database = std::sync::Arc<dyn Fn() -> Result<Db, ApiError> + Send + Sync>;

/// Adds what a person can do with access keys and plans.
pub fn add_actions(plans: &Plans, catalogue: &mut Catalogue) -> Result<(), CatalogueError> {
    keys::register(plans.database(), catalogue)?;
    plans::register(plans, catalogue)
}

/// Why a query failed, which is written to the log on the way.
fn query_error(problem: &DbError) -> ApiError {
    bh_log::warn!(
        "A request failed in the database ({}): {problem}",
        problem.code()
    );
    problem.api_error()
}
