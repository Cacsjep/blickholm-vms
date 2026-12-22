//! What a service adds to the node: its routes and its background work.

use std::pin::Pin;

use bh_http::Router;

pub(crate) type Work = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Filled by the features of a service, one after the other, before anything runs.
#[derive(Default)]
pub struct Service {
    pub(crate) router: Router,
    pub(crate) work: Vec<(&'static str, Work)>,
}

impl Service {
    pub fn new() -> Self {
        Self::default()
    }

    /// The routes of the service. The node adds its own: `/api/info` and those that begin with
    /// `/local/status`, `/local/restart`, `/local/settings`, `/local/certificate` and `/local/log`.
    pub fn routes(&mut self) -> &mut Router {
        &mut self.router
    }

    /// Adds work that runs beside the routes, from the opening of the port on. It returns when it
    /// has nothing more to do, at the latest soon after [`crate::Node::stop`] completes: after 15
    /// seconds it is cut off. When it panics, the health part `name` becomes failed.
    pub fn work(
        &mut self,
        name: &'static str,
        work: impl Future<Output = ()> + Send + 'static,
    ) -> &mut Self {
        self.work.push((name, Box::pin(work)));
        self
    }
}
