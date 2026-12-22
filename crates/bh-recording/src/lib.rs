//! The recording server, also in the failover role, which is the same program. In V1 it records
//! nothing: its one feature is that it belongs to a management server. It may use `bh-node` and
//! the crates below it except `bh-db`, `serde` and `tokio`; it never reaches the database itself.
//!
//! Start, settings, certificate, role, log and the common routes come from `bh-node`. Each feature
//! is a module with its routes, its background work and its tests, named once in [`features`].

mod management;

use bh_node::{Node, Service};

pub use management::{LinkState, LinkView, ManagementChange};

/// The routes and the background work of a recording server.
pub fn features(node: &Node) -> Service {
    let mut service = Service::new();
    management::add(node, &mut service);
    service
}
