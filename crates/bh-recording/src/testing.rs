//! What the tests of several features share: the configuration and the device of the crates below,
//! and cameras made of them.

use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};

use bh_cameras::testing::{Fake, Told};
use bh_driver::Driver;
use bh_model::change::Put;
use bh_model::error::ApiError;
use bh_model::fingerprint::Fingerprint;
use bh_model::service::ServiceKind;
use bh_node::Node;
use bh_node::testing::{Folder, node};
use bh_pipeline::Pipeline;

use crate::cameras::Cameras;

pub(crate) use bh_cameras::testing::{
    DARK, FULL, LOCKED_OUT, METADATA, PARTED, SOUND, fake, with_parts,
};
pub(crate) use bh_upward::testing::{
    DEVICE, LARGE, PASSWORD, SENSOR, SMALL, STORAGE, handed, puts, puts_at,
};

/// Cameras whose devices are played by [`Fake`].
pub(crate) struct Rig {
    pub(crate) cameras: Cameras,
    pub(crate) node: Node,
    pub(crate) folder: Folder,
    /// How often a device was asked for profiles of ours.
    pub(crate) asked: Arc<AtomicU32>,
    /// The certificate the devices show.
    pub(crate) shown: Arc<Mutex<Option<Fingerprint>>>,
    pub(crate) told: Told,
}

impl Rig {
    pub(crate) fn new() -> Self {
        let (node, folder) = node(ServiceKind::Recording);
        let played = Fake::default();
        let (asked, shown) = (played.asked.clone(), played.shown.clone());
        let told = played.told.clone();
        let driver = move |_: &bh_model::device::Device| -> Result<Box<dyn Driver>, ApiError> {
            Ok(Box::new(played.clone()))
        };
        Self {
            cameras: Cameras::new(&node, Arc::new(driver), Pipeline::new()),
            node,
            folder,
            asked,
            shown,
            told,
        }
    }

    /// The camera of [`puts`], with a storage in the folder of this test.
    pub(crate) fn puts(&self) -> Vec<Put> {
        puts_at(&self.folder.0.join("video").to_string_lossy())
    }
}
