//! The recording server, also in the failover role, which is the same program: it belongs to a
//! management server, takes its cameras from there, records them and gives live video and
//! recordings. It may use every crate below it except `bh-db`, and `serde` and
//! `tokio`; it never reaches the database itself.
//!
//! Start, settings, certificate, role, log and the common routes come from `bh-node`. Each feature
//! is a module with its routes, its background work and its tests, named once in [`features`]:
//! `management` is the link, `config` asks for what the management server wants of this one,
//! `cameras` does it, `search` of `bh-cameras` looks for new ones, and `viewing` lets
//! `bh-session` show the result.

mod cameras;
mod config;
mod management;
#[cfg(test)]
mod testing;
mod viewing;

use std::sync::Arc;

use bh_cameras::search::{self, Place};
use bh_node::{Node, Service};
use bh_pipeline::Pipeline;
use bh_worker_link::Workers;

pub use management::{LinkState, LinkView, ManagementChange};

/// With the worker beside this program. Where the folder of the program is not known, the name
/// alone stands in the notice that it does not start.
fn pipeline() -> Pipeline {
    let name = format!("bh-worker{}", std::env::consts::EXE_SUFFIX);
    let ours = std::env::current_exe().unwrap_or_default();
    Pipeline::with_analysis(Arc::new(Workers::new(ours.with_file_name(name))))
}

/// The routes and the background work of a recording server.
pub fn features(node: &Node) -> Service {
    let mut service = Service::new();
    let belonging = management::add(node, &mut service);
    let cameras = cameras::Cameras::new(node, Arc::new(cameras::driver), pipeline());
    cameras.add(&mut service);
    config::add(node, &belonging, &cameras, &mut service);
    let (ours, named) = (belonging.clone(), node.clone());
    let place = Place {
        is_ours: Box::new(move |shown| ours.is_ours(shown)),
        name: Box::new(move || named.info().name().as_str().to_owned()),
        log: node.places().log_folder.display().to_string(),
    };
    search::add(service.routes(), place, cameras::all_drivers());
    bh_session::add(
        service.routes(),
        node.stop(),
        Arc::new(belonging),
        Arc::new(cameras),
    );
    service
}
