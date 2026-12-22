//! The storages of the recording servers.

use bh_model::id::{ServerId, StorageId};
use bh_model::storage::Storage;

use crate::connect::{Db, text};
use crate::error::DbError;
use crate::json;

/// A row of `bh_storage` as `bh_model::storage::Storage`.
macro_rules! storage_json {
    () => {
        "jsonb_build_object('id', bh_storage.id, 'server', bh_storage.server_id,
            'name', bh_storage.name, 'path', bh_storage.path,
            'keep', jsonb_build_object('days', bh_storage.days, 'limit_gb', bh_storage.limit_gb),
            'reserve_gb', bh_storage.reserve_gb, 'is_default', bh_storage.is_default)"
    };
}
pub(crate) use storage_json;

const OF_SERVER: &str = concat!(
    "select ",
    storage_json!(),
    "::text from bh_storage where server_id = $1::uuid order by name, id limit 1000"
);

const BY_ID: &str = concat!(
    "select ",
    storage_json!(),
    "::text from bh_storage where id = $1::uuid"
);

// The first storage of a server is its default, and only another one takes that away from it.
const SAVE: &str = "with raised as (
        update bh_revision set value = value + 1 where value = $1::bigint returning value
    ), given as (
        select * from jsonb_to_record($2::jsonb) as given(id uuid, server uuid, name text,
            path text, keep jsonb, reserve_gb integer, is_default boolean)
    ), former as (
        update bh_storage set is_default = false, revision = raised.value
        from raised, given
        where bh_storage.server_id = given.server and bh_storage.id <> given.id
            and bh_storage.is_default and given.is_default
    ), saved as (
        insert into bh_storage
            (id, server_id, name, path, days, limit_gb, reserve_gb, is_default, revision)
        select given.id, given.server, given.name, given.path, (given.keep->>'days')::integer,
            (given.keep->>'limit_gb')::integer, given.reserve_gb,
            given.is_default or not exists (
                select 1 from bh_storage as other
                where other.server_id = given.server and other.id <> given.id),
            raised.value
        from given, raised
        on conflict (id) do update set
            name = excluded.name,
            path = excluded.path,
            days = excluded.days,
            limit_gb = excluded.limit_gb,
            reserve_gb = excluded.reserve_gb,
            is_default = bh_storage.is_default or excluded.is_default,
            revision = excluded.revision
    )
    select value from raised";

const REMOVE: &str = "with raised as (
        update bh_revision set value = value + 1 where value = $1::bigint returning value
    ), going as (
        select id, server_id, is_default from bh_storage where id = $2::uuid
    ), heir as (
        select bh_storage.id from bh_storage join going using (server_id)
        where going.is_default and bh_storage.id <> going.id
        order by bh_storage.name, bh_storage.id limit 1
    ), promoted as (
        update bh_storage set is_default = true, revision = raised.value
        from raised, heir where bh_storage.id = heir.id
    ), freed as (
        update bh_sensor set storage_id = null, revision = raised.value
        from raised where bh_sensor.storage_id = $2::uuid
    ), noted as (
        insert into bh_gone (server_id, kind, id, revision)
        select going.server_id, 'storage', going.id, raised.value from going, raised
        on conflict (server_id, kind, id) do update
            set revision = excluded.revision, noted_at = now()
    ), unreported as (
        delete from bh_applied using raised
        where bh_applied.kind = 'storage' and bh_applied.id = $2::uuid
    ), removed as (
        delete from bh_storage using raised where bh_storage.id = $2::uuid
        returning bh_storage.id
    )
    select (select count(*) from removed) from raised";

impl Db {
    /// Ordered by name, at most 1,000.
    pub async fn storages(&self, server: &ServerId) -> Result<Vec<Storage>, DbError> {
        let rows = self.rows(OF_SERVER, &[server.as_str()]).await?;
        rows.iter()
            .map(|row| json::read("the storage", text(row, 0)?))
            .collect()
    }

    pub async fn storage(&self, id: &StorageId) -> Result<Option<Storage>, DbError> {
        let rows = self.rows(BY_ID, &[id.as_str()]).await?;
        rows.first()
            .map(|row| json::read("the storage", text(row, 0)?))
            .transpose()
    }

    /// Adds the storage or changes the one with its id, which stays at its server. Each server
    /// has exactly one default: the first storage is it whatever `is_default` says, and it stops
    /// being it only when another one is saved as the default.
    pub async fn save_storage(&self, storage: &Storage) -> Result<(), DbError> {
        let storage = json::write(storage)?;
        self.raising(SAVE, &[&storage]).await.map(drop)
    }

    /// Whether there was one to remove. Cameras that had chosen it use the default from then
    /// on, and when it was the default itself, the next one by name takes over.
    pub async fn remove_storage(&self, id: &StorageId) -> Result<bool, DbError> {
        self.removing(REMOVE, id.as_str()).await
    }
}
