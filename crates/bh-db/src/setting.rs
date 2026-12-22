//! Settings a service keeps in the database: a text for each key.

use crate::connect::{Db, text};
use crate::error::DbError;

const READ: &str = "select value from bh_setting where key = $1";

const WRITE: &str = "insert into bh_setting (key, value) values ($1, $2)
    on conflict (key) do update set value = excluded.value";

impl Db {
    pub async fn setting(&self, key: &str) -> Result<Option<String>, DbError> {
        let rows = self.rows(READ, &[key]).await?;
        rows.first()
            .map(|row| text(row, 0).map(str::to_owned))
            .transpose()
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<(), DbError> {
        self.rows(WRITE, &[key, value]).await.map(drop)
    }
}
