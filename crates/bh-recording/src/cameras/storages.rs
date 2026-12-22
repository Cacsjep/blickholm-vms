//! The folders of the recordings: opened, read in the background, cleaned each minute, and tried
//! again when their disk was away.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bh_archive::Storage as Archive;
use bh_media::UtcMicros;
use bh_model::change::AppliedState;
use bh_model::error::ApiError;
use bh_model::id::{Kind, StorageId};
use bh_model::name::DisplayName;
use bh_model::storage::Storage;
use bh_model::text::StoragePath;
use bh_session::{OpenStorage, now};
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};

use super::{Cameras, lock};
use crate::config::FoundStorage;

/// The name of the health part and of the work.
pub(super) const PART: &str = "storage";
const EVERY: Duration = Duration::from_secs(60);
/// When there is more to delete than one call does.
const SOON: Duration = Duration::from_secs(5);
/// A disk in the network that is away can hold a call for minutes.
const OPEN_LIMIT: Duration = Duration::from_secs(30);
const GIGABYTE: u64 = 1024 * 1024 * 1024;
const FIRST_NAME: &str = "Recordings";
const FIRST_FOLDER: &str = "recordings";

#[derive(Default)]
pub(super) struct Archives {
    open: Mutex<BTreeMap<String, Open>>,
    /// Why the others are not open.
    failed: Mutex<BTreeMap<String, ApiError>>,
    /// One at a time opens and closes.
    turn: tokio::sync::Mutex<()>,
}

struct Open {
    id: StorageId,
    path: StoragePath,
    archive: Arc<Archive>,
    keep: bh_archive::Keep,
    is_default: bool,
}

fn keep(storage: &Storage) -> bh_archive::Keep {
    let bytes = |gigabytes: u32| u64::from(gigabytes).saturating_mul(GIGABYTE);
    bh_archive::Keep {
        days: storage.keep.days.get(),
        limit: storage.keep.limit_gb.map(|limit| bytes(limit.get())),
        reserve: Some(bytes(storage.reserve_gb.get())),
    }
}

impl Cameras {
    /// The open storages, the default one first.
    pub(crate) fn shelves(&self) -> Vec<OpenStorage> {
        let open = lock(&self.0.archives.open);
        let mut all: Vec<&Open> = open.values().collect();
        all.sort_by_key(|one| !one.is_default);
        all.into_iter()
            .map(|one| OpenStorage {
                id: one.id.clone(),
                path: one.path.clone(),
                archive: one.archive.clone(),
            })
            .collect()
    }

    /// Opens what is new, closes what is gone and takes over names, days and sizes.
    pub(super) async fn open_storages(&self) {
        let archives = &self.0.archives;
        let _turn = archives.turn.lock().await;
        let wanted = lock(&self.0.world).storages.clone();
        lock(&archives.failed).retain(|id, _| wanted.contains_key(id));
        let gone: Vec<Open> = {
            let mut open = lock(&archives.open);
            let ids: Vec<String> = open.keys().cloned().collect();
            ids.iter()
                .filter(|id| !wanted.contains_key(*id))
                .filter_map(|id| open.remove(id))
                .collect()
        };
        for one in gone {
            self.0.pipeline.remove_storage(&one.id);
        }
        for (id, storage) in &wanted {
            let done = self.open_storage(id, storage).await;
            let state = match done {
                Ok(()) => {
                    lock(&archives.failed).remove(id);
                    AppliedState::Applied
                }
                Err(error) => {
                    bh_log::error!("{}", error.error);
                    lock(&archives.failed).insert(id.clone(), error.clone());
                    AppliedState::Failed { step: None, error }
                }
            };
            let world = lock(&self.0.world);
            self.said(&world, Kind::Storage, id, state);
        }
    }

    async fn open_storage(&self, id: &str, storage: &Storage) -> Result<(), ApiError> {
        let known = {
            let open = lock(&self.0.archives.open);
            let known = open.get(id).filter(|open| open.path == storage.path);
            known.map(|open| open.archive.clone())
        };
        let is_new = known.is_none();
        let archive = match known {
            Some(archive) => archive,
            None => open(&storage.path).await?,
        };
        let (name, days) = (storage.name.clone(), storage.keep.days);
        self.0
            .pipeline
            .put_storage(storage.id.clone(), name, days, archive.clone())
            .map_err(|why| why.api_error())?;
        let open = Open {
            id: storage.id.clone(),
            path: storage.path.clone(),
            archive: archive.clone(),
            keep: keep(storage),
            is_default: storage.is_default,
        };
        lock(&self.0.archives.open).insert(id.to_owned(), open);
        if is_new {
            // It can take minutes, and recording and playing go on beside it.
            let path = storage.path.clone();
            drop(spawn_blocking(move || load(&archive, &path)));
        }
        Ok(())
    }

    /// Each minute: deletes what is too old and tries the storages that could not be opened.
    pub(super) async fn care(self) {
        let stop = self.0.node.stop().clone();
        let work = async {
            loop {
                if !lock(&self.0.archives.failed).is_empty() {
                    self.open_storages().await;
                    // Cameras that had no place to record to look again.
                    self.settle_cameras(None);
                }
                let is_more = self.clean().await;
                sleep(if is_more { SOON } else { EVERY }).await;
            }
        };
        tokio::select! {
            biased;
            () = stop.wait() => {}
            () = work => {}
        }
    }

    /// `true`: there is more to delete.
    async fn clean(&self) -> bool {
        let all: Vec<(String, Arc<Archive>, bh_archive::Keep)> = lock(&self.0.archives.open)
            .values()
            .map(|one| {
                let path = one.path.as_str().to_owned();
                (path, one.archive.clone(), one.keep)
            })
            .collect();
        let mut is_more = false;
        let mut problem = lock(&self.0.archives.failed).values().next().cloned();
        for (path, archive, keep) in all {
            let Ok(now) = UtcMicros::new(now()) else {
                break;
            };
            match spawn_blocking(move || archive.keep(&keep, &[], now)).await {
                Ok(Ok(kept)) => {
                    is_more |= kept.more;
                    if kept.early > 0 {
                        bh_log::warn!(
                            "{} recordings in {path} were deleted before their days were over, \
                             because there was no room.",
                            kept.early
                        );
                    }
                    if kept.stuck {
                        problem.get_or_insert(full(&path));
                    }
                }
                Ok(Err(why)) => {
                    problem.get_or_insert(why.api_error());
                }
                Err(ended) => bh_log::error!("Cleaning {path} failed: {ended}"),
            }
        }
        let health = self.0.node.health();
        match problem {
            Some(why) => health.failed(PART, why),
            None => health.ok(PART),
        }
        is_more
    }

    /// Without a storage this server makes one, in its data folder. The management server gives
    /// it an id and makes it the default.
    pub(crate) fn offer_storage(&self) {
        if !lock(&self.0.world).storages.is_empty() {
            return;
        }
        let folder = self.0.node.places().data_folder.join(FIRST_FOLDER);
        let path = std::path::absolute(&folder).unwrap_or(folder);
        let made = std::fs::create_dir_all(&path);
        let found = DisplayName::parse(FIRST_NAME)
            .and_then(|name| Ok((name, StoragePath::parse(&path.to_string_lossy())?)));
        match (made, found) {
            (Ok(()), Ok((name, path))) => self.0.outbox.storage(FoundStorage { name, path }),
            (Err(why), _) => bh_log::error!(
                "The folder {} for the recordings could not be made ({why}): add a storage at \
                 the management server.",
                path.display()
            ),
            (_, Err(why)) => bh_log::error!("{why}"),
        }
    }
}

async fn open(path: &StoragePath) -> Result<Arc<Archive>, ApiError> {
    let shown = path.as_str();
    if !Path::new(shown).is_absolute() {
        let sentence = format!(
            "The storage {shown:?} cannot be used, because it is not a whole path of this \
             recording server: enter one that begins with the drive or the root folder, such as \
             D:\\Recordings or /srv/recordings."
        );
        return Err(ApiError::new("storage.not_absolute", sentence).with("path", shown));
    }
    let folder = Path::new(shown).to_owned();
    let opening = spawn_blocking(move || Archive::open(&folder));
    match timeout(OPEN_LIMIT, opening).await {
        Ok(Ok(opened)) => opened.map_err(|why| why.api_error()),
        Ok(Err(_)) | Err(_) => {
            let sentence = format!(
                "The storage {shown} did not answer, probably because its disk is away: check \
                 the disk. It is tried again every minute."
            );
            Err(ApiError::new("storage.silent", sentence).with("path", shown))
        }
    }
}

fn load(archive: &Archive, path: &StoragePath) {
    let path = path.as_str();
    match archive.load() {
        Ok(found) => bh_log::info!(
            "The recordings in {path} are read: {} repaired, {} not ours.",
            found.repaired,
            found.refused
        ),
        Err(why) => bh_log::error!("{why}"),
    }
}

fn full(path: &str) -> ApiError {
    let sentence = format!(
        "There is no room left in {path}, and nothing there may be deleted: free some space on \
         this disk, or choose another storage for the cameras."
    );
    ApiError::new("storage.full", sentence).with("path", path)
}
