//! The storages of the server, each with the thread of its disk.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bh_archive::Storage;
use bh_model::id::StorageId;
use bh_model::name::DisplayName;
use bh_model::number::Days;
use bh_model::rule::Writing;

use crate::disk::Disk;

struct Known {
    name: DisplayName,
    days: Days,
    archive: Arc<Storage>,
    disk: Arc<Disk>,
}

#[derive(Default)]
pub(crate) struct Storages {
    known: Mutex<HashMap<StorageId, Known>>,
}

/// Where a recording goes.
#[derive(Clone)]
pub(crate) struct Place {
    pub disk: Arc<Disk>,
    pub name: String,
    /// As the archive takes them: `None` for those of the storage.
    pub days: Option<u16>,
}

pub(crate) struct Named {
    /// `None`: this server does not have the camera's storage either.
    pub place: Option<Place>,
    /// The name a rule gave that no storage here has.
    pub missing: Option<String>,
}

impl Storages {
    fn lock(&self) -> MutexGuard<'_, HashMap<StorageId, Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a storage or takes over its new name and days. Returns the disk that is not used any
    /// more, when the folder is another one.
    pub fn put(
        &self,
        id: StorageId,
        name: DisplayName,
        days: Days,
        archive: Arc<Storage>,
    ) -> Result<Option<Arc<Disk>>, std::io::Error> {
        let mut known = self.lock();
        if let Some(known) = known.get_mut(&id)
            && Arc::ptr_eq(&known.archive, &archive)
        {
            known.name = name;
            known.days = days;
            return Ok(None);
        }
        let disk = Arc::new(Disk::start(name.as_str(), archive.clone())?);
        let new = Known {
            name,
            days,
            archive,
            disk,
        };
        Ok(known.insert(id, new).map(|old| old.disk))
    }

    pub fn remove(&self, id: &StorageId) -> Option<Arc<Disk>> {
        self.lock().remove(id).map(|known| known.disk)
    }

    pub fn take_all(&self) -> Vec<Arc<Disk>> {
        self.lock().drain().map(|(_, known)| known.disk).collect()
    }

    /// The storage a rule names, else that of the camera.
    pub fn find(&self, writing: &Writing, of_camera: &StorageId) -> Named {
        let known = self.lock();
        let by_rule = writing
            .storage
            .as_ref()
            .and_then(|name| known.values().find(|storage| storage.name == *name));
        let missing = match (&writing.storage, by_rule) {
            (Some(name), None) => Some(name.as_str().to_owned()),
            _ => None,
        };
        let place = by_rule
            .or_else(|| known.get(of_camera))
            .map(|storage| Place {
                disk: storage.disk.clone(),
                name: storage.name.as_str().to_owned(),
                days: named_days(writing, storage.days),
            });
        Named { place, missing }
    }
}

/// The archive keeps a part as long as it was told, or as long as the storage says. When a rule
/// names days and another leaves them to the storage, the longer of both is told.
fn named_days(writing: &Writing, of_storage: Days) -> Option<u16> {
    let kept = writing.kept(of_storage);
    let is_of_storage = writing.or_storage_days && kept == of_storage;
    (writing.days.is_some() && !is_of_storage).then_some(kept.get())
}
