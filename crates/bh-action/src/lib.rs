//! The catalogue of actions and the one function that runs an action, whoever calls: the page,
//! the smart bar or a program. It may use `bh-model`, `serde` and `serde_json`, and knows no
//! database, no HTTP and no async runtime: what it needs of the service is the trait [`Host`].
//!
//! A feature adds its constant and its handler with [`Catalogue::register`]; the service calls
//! [`Catalogue::run`]. Rights, inputs and the audit log are dealt with here, so a handler checks
//! none of them.

mod answer;
mod caller;
mod catalogue;
mod fields;
mod handler;
mod host;
mod run;
mod secrets;

use std::pin::Pin;

pub use answer::{Answer, Given, Outcome, Refusal, State};
pub use caller::{Caller, Way};
pub use catalogue::{Catalogue, CatalogueError, Fault};
pub use handler::{Done, NoInputs, Order};
pub use host::{Ended, Entry, Host, Wish};

/// How an async function is held behind a trait object.
pub type Later<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
