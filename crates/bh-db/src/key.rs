//! The access keys of programs. Only the hash of a key is stored.

use bh_model::id::{KeyId, UserId};
use bh_model::key::{AccessKey, MAX_KEYS};
use bh_model::name::DisplayName;

use crate::connect::{Db, number, text};
use crate::error::DbError;
use crate::json;

/// A row of `bh_access_key` with its user as `bh_model::key::AccessKey`.
macro_rules! key_json {
    () => {
        "jsonb_build_object('id', bh_access_key.id,
            'user', jsonb_build_object('id', bh_user.id, 'name', bh_user.name),
            'name', bh_access_key.name,
            'made_at', floor(extract(epoch from bh_access_key.made_at) * 1000)::bigint,
            'ends_at', floor(extract(epoch from bh_access_key.ends_at) * 1000)::bigint,
            'is_over', bh_access_key.ends_at <= now(),
            'last_used_at',
                floor(extract(epoch from bh_access_key.last_used_at) * 1000)::bigint)::text
        from bh_access_key join bh_user on bh_user.id = bh_access_key.user_id"
    };
}

const ALL: &str = concat!(
    "select ",
    key_json!(),
    " order by bh_user.name, bh_access_key.name, bh_access_key.id limit 1000"
);

const BY_ID: &str = concat!("select ", key_json!(), " where bh_access_key.id = $1::uuid");

// A key is random, so a row with this very hash was stored by an earlier run of the same call.
const ADD: &str = "insert into bh_access_key (user_id, name, name_key, token_hash, ends_at)
    select $1::uuid, $2, $3, $4,
        now() + make_interval(secs => $5::double precision * 86400)
    where (select count(*) from bh_access_key
        where user_id = $1::uuid and token_hash <> $4) < $6::bigint
    on conflict (token_hash) do update set name = bh_access_key.name
    returning id::text";

const SEEN: &str = concat!(
    "with seen as (
        update bh_access_key set last_used_at = now()
        where token_hash = $1 and ends_at > now()
            and (last_used_at is null or last_used_at < now() - interval '1 minute')
    )
    select ",
    key_json!(),
    " where bh_access_key.token_hash = $1 and bh_access_key.ends_at > now()"
);

// What still waits of this key would otherwise wait for somebody who trusts it no longer.
const END: &str = "with plans as (
        update bh_plan set state = 'refused', ended_at = now(), ended_by = $2, sealed = null
        where key_id = $1::uuid and state = 'waiting'
    ), gone as (
        delete from bh_access_key where id = $1::uuid returning id
    )
    select count(*) from gone";

impl Db {
    /// The keys of all users, ordered by user and name, at most 1,000.
    pub async fn access_keys(&self) -> Result<Vec<AccessKey>, DbError> {
        let rows = self.rows(ALL, &[]).await?;
        rows.iter()
            .map(|row| json::read("the access key", text(row, 0)?))
            .collect()
    }

    pub async fn access_key(&self, id: &KeyId) -> Result<Option<AccessKey>, DbError> {
        self.one_key(BY_ID, id.as_str()).await
    }

    /// Stores a key and gives its id; `None` when the user has [`MAX_KEYS`] already. A name that
    /// the user has given to another key, in any case, is `DbError::Duplicate`.
    pub async fn add_access_key(
        &self,
        user: &UserId,
        name: &DisplayName,
        token_hash: &str,
        days: u16,
    ) -> Result<Option<KeyId>, DbError> {
        let (key, days, most) = (
            name.as_str().to_lowercase(),
            days.to_string(),
            MAX_KEYS.to_string(),
        );
        let values: [&str; 6] = [user.as_str(), name.as_str(), &key, token_hash, &days, &most];
        let rows = self.rows(ADD, &values).await?;
        let id = rows.first().map(|row| text(row, 0)).transpose()?;
        id.map(|id| {
            KeyId::parse(id)
                .map_err(|error| DbError::bad_value("the access key", id, &error.to_string()))
        })
        .transpose()
    }

    /// The key with this hash whose time is not over, and notes that it was used, at most once a
    /// minute.
    pub async fn use_access_key(&self, token_hash: &str) -> Result<Option<AccessKey>, DbError> {
        self.one_key(SEEN, token_hash).await
    }

    /// Removes a key and refuses its plans that wait, in the name of `by`. Whether there was one.
    pub async fn end_access_key(&self, id: &KeyId, by: &str) -> Result<bool, DbError> {
        let rows = self.rows(END, &[id.as_str(), by]).await?;
        let count = rows.first().map(|row| number(row, 0)).transpose()?;
        Ok(count.unwrap_or(0) > 0)
    }

    async fn one_key(&self, sql: &str, value: &str) -> Result<Option<AccessKey>, DbError> {
        let rows = self.rows(sql, &[value]).await?;
        rows.first()
            .map(|row| json::read("the access key", text(row, 0)?))
            .transpose()
    }
}
