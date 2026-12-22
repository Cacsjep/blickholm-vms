//! What the management server knows of recording: devices with their cameras and streams, the
//! rules, the storages, and the part of all this that each recording server is handed and reports
//! about. It may use `serde`, `tokio` and our crates of layers 0 to 2; it knows nothing of the
//! service it runs in, which gives it what it needs in one [`Config`].
//!
//! The service adds the actions with [`add_actions`] and the routes for recording servers with
//! [`add_routes`], and runs [`daily`] beside them. The way every change of the configuration takes
//! is here too ([`Queue`]), because its end wakes the recording servers that wait for one.

mod cameras;
mod changes;
mod config;
mod devices;
mod refusal;
mod rules;
mod settings;
mod state;
mod storages;
mod supply;
mod world;

use bh_action::{Catalogue, CatalogueError};

pub use changes::{Queue, queue};
pub use config::{Admit, Config};
pub use refusal::query_error;
pub use supply::{add_routes, daily};
pub use world::{Part, World};

/// Adds everything a user can do with devices, rules and storages.
pub fn add_actions(config: &Config, catalogue: &mut Catalogue) -> Result<(), CatalogueError> {
    devices::register(config, catalogue)?;
    cameras::register(config, catalogue)?;
    storages::register(config, catalogue)?;
    rules::register(config, catalogue)
}

/// Makes the handler of a route or an action of an `async fn(State, Request)` or
/// `async fn(State, Order<...>)`.
pub fn with<S, A, H, Fut>(
    state: &S,
    handler: H,
) -> impl Fn(A) -> Fut + Send + Sync + 'static + use<S, A, H, Fut>
where
    S: Clone + Send + Sync + 'static,
    A: 'static,
    H: Fn(S, A) -> Fut + Send + Sync + 'static,
    Fut: Future + Send + 'static,
{
    let state = state.clone();
    move |asked| handler(state.clone(), asked)
}
