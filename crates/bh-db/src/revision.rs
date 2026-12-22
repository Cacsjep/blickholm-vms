//! The counter every write of the configuration raises, and what is remembered of removed things.

use bh_model::change::Revision;
use tokio_postgres::Row;

use crate::connect::{Db, number, text};
use crate::error::DbError;

/// How often a write starts again because another one was faster.
const TRIES: usize = 20;

const READ: &str = "select value::text from bh_revision";

const FORGET: &str = "with old as (
        delete from bh_gone
        where noted_at < now() - make_interval(days => $1::integer)
        returning revision
    )
    update bh_revision
        set forgotten = greatest(forgotten, (select max(revision) from old))
        where exists (select 1 from old)";

impl Db {
    /// The revision of the last write.
    pub async fn revision(&self) -> Result<Revision, DbError> {
        let rows = self.rows(READ, &[]).await?;
        let value = rows.first().map(|row| text(row, 0)).transpose()?;
        let value = value.and_then(|value| value.parse().ok());
        value.map(Revision).ok_or_else(|| DbError::Other {
            said: "the table bh_revision has no valid row".to_owned(),
        })
    }

    /// Forgets which things are gone when that is longer ago than `days`. A recording server
    /// that was away for longer is then sent everything.
    pub async fn forget_gone(&self, days: u16) -> Result<(), DbError> {
        self.rows(FORGET, &[&days.to_string()]).await.map(drop)
    }

    /// Runs a statement that writes a part of the configuration. Its `$1` is the revision it
    /// builds on, and `values` follow from `$2`. It raises the counter only while that is still
    /// the last one, does nothing when it is not, and gives back a row only when it was done.
    ///
    /// So a write never works on rows another one is just changing: Postgres would let it wait
    /// for the counter, and then go on with what it had read before.
    pub(crate) async fn raising(&self, sql: &str, values: &[&str]) -> Result<Row, DbError> {
        for _ in 0..TRIES {
            let before = self.revision().await?.0.to_string();
            let mut all = vec![before.as_str()];
            all.extend(values);
            if let Some(row) = self.rows(sql, &all).await?.into_iter().next() {
                return Ok(row);
            }
        }
        Err(DbError::TimedOut)
    }

    /// Runs such a statement when its answer is how many things it removed.
    pub(crate) async fn removing(&self, sql: &str, id: &str) -> Result<bool, DbError> {
        Ok(number(&self.raising(sql, &[id]).await?, 0)? > 0)
    }
}
