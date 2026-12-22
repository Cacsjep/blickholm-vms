//! What the features that configure recording have in common: reading the world, changing a
//! device as a whole, and the passwords of devices, which are sealed.

use std::sync::Arc;

use bh_action::Later;
use bh_auth::{SealError, SealKey};
use bh_db::{Db, SealedPassword};
use bh_http::{Request, Response};
use bh_model::device::DeviceTree;
use bh_model::error::ApiError;
use bh_model::id::DeviceId;
use bh_model::server::Server;
use serde::Serialize;
use serde_json::Value as Json;

use crate::changes::Queue;
use crate::query_error;
use crate::settings;
use crate::world::{World, Worlds};

/// The database in use, and a number that is another one after the database was exchanged.
type Database = Arc<dyn Fn() -> Result<(u64, Db), ApiError> + Send + Sync>;

/// Who calls, when it is an accepted recording server; otherwise the refusal.
pub type Admit = for<'a> fn(&'a Db, &'a Request) -> Later<'a, Result<Server, Response>>;

/// All that the features here need of the service. Clones are the same one.
#[derive(Clone)]
pub struct Config {
    database: Database,
    pub(crate) admit: Admit,
    /// Completes when the service stops.
    pub(crate) stop: Arc<dyn Fn() -> Later<'static, ()> + Send + Sync>,
    pub(crate) changes: Queue,
    worlds: Worlds,
    key: Arc<Result<SealKey, SealError>>,
}

/// What becomes of the password of a device.
pub(crate) enum Password {
    Keep,
    Clear,
    Sealed(Vec<u8>),
}

impl Config {
    /// `key` seals the passwords of the devices; without one no password can be stored or handed
    /// out.
    pub fn new(
        database: impl Fn() -> Result<(u64, Db), ApiError> + Send + Sync + 'static,
        changes: &Queue,
        key: Result<SealKey, SealError>,
        admit: Admit,
        stop: impl Fn() -> Later<'static, ()> + Send + Sync + 'static,
    ) -> Self {
        if let Err(why) = &key {
            bh_log::error!("{why}");
        }
        Self {
            database: Arc::new(database),
            admit,
            stop: Arc::new(stop),
            changes: changes.clone(),
            worlds: Worlds::default(),
            key: Arc::new(key),
        }
    }

    pub fn db(&self) -> Result<Db, ApiError> {
        (self.database)().map(|(_, db)| db)
    }

    /// What is configured now.
    pub async fn world(&self) -> Result<Arc<World>, ApiError> {
        let (generation, db) = (self.database)()?;
        self.worlds.now(generation, &db).await
    }

    /// Runs a change in its turn.
    pub(crate) async fn change<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, ApiError>> + Send + 'static,
    ) -> Result<T, ApiError> {
        self.changes.run(work).await?
    }

    /// Changes a device with what lies below it, and answers it before and after. A `trial`
    /// stores nothing.
    pub(crate) async fn edit(
        &self,
        id: DeviceId,
        trial: bool,
        password: Password,
        edit: impl FnOnce(&mut DeviceTree) -> Result<(), ApiError> + Send + 'static,
    ) -> Result<(DeviceTree, DeviceTree), ApiError> {
        let this = self.clone();
        self.change(async move {
            let db = this.db()?;
            let before = db.device(&id).await.map_err(|why| query_error(&why))?;
            let before = before.ok_or_else(|| not_found(&id))?;
            let mut after = before.clone();
            edit(&mut after)?;
            settings::prune(&mut after);
            after.check().map_err(|broken| broken.api_error())?;
            if !trial && (after != before || !matches!(password, Password::Keep)) {
                save(&db, &after, &password).await?;
            }
            Ok((before, after))
        })
        .await
    }

    pub(crate) fn seal(&self, id: &DeviceId, password: &str) -> Result<Vec<u8>, ApiError> {
        let key = (*self.key).as_ref().map_err(|why| why.api_error())?;
        key.seal(id.as_str(), password)
            .map_err(|why| why.api_error())
    }

    pub(crate) fn open(&self, id: &DeviceId, sealed: &[u8]) -> Result<String, ApiError> {
        let key = (*self.key).as_ref().map_err(|why| why.api_error())?;
        key.open(id.as_str(), sealed).map_err(|why| why.api_error())
    }
}

pub(crate) async fn save(db: &Db, tree: &DeviceTree, password: &Password) -> Result<(), ApiError> {
    let password = match password {
        Password::Keep => SealedPassword::Keep,
        Password::Clear => SealedPassword::Clear,
        Password::Sealed(sealed) => SealedPassword::Set(sealed),
    };
    let saved = db.save_device(tree, password).await;
    saved.map_err(|why| query_error(&why))
}

pub(crate) fn not_found(id: &DeviceId) -> ApiError {
    let id = id.as_str();
    let sentence = format!(
        "There is no device with the id {id}, perhaps because it was removed in the meantime: \
         load the list again."
    );
    ApiError::new("device.not_found", sentence).with("id", id)
}

/// A thing for the audit log and for the answer to a trial. It cannot fail for our types, which
/// are plain fields with names.
pub(crate) fn json(thing: &impl Serialize) -> Json {
    serde_json::to_value(thing).unwrap_or_default()
}
