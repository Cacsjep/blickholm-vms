//! The part of the configuration that is for this server: `supply` asks the management server
//! for it, and `reports` tells the management server what became of each thing. What both are
//! made of is in `bh-upward`.

mod reports;
mod supply;

use bh_node::{Node, Service};

use crate::cameras::Cameras;
use crate::management::Belonging;

pub(crate) use bh_upward::{FoundStorage, Outbox, Seen, SeenSensor, SeenStream, World};

pub(crate) fn add(node: &Node, belonging: &Belonging, cameras: &Cameras, service: &mut Service) {
    let supply = supply::Supply::new(node, belonging, cameras);
    service.work("configuration", supply.run());
    let sending = reports::send(
        node.clone(),
        belonging.clone(),
        cameras.outbox().clone(),
        reports::PAUSE,
    );
    service.work("reports", sending);
}
