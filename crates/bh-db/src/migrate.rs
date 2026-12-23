//! Bringing the tables to the version this program knows.
//!
//! A migration that was released is never changed: the next change is a new file, added to
//! [`FILES`].

use std::time::Duration;

use tokio::time::timeout;
use tokio_postgres::Client;
use tokio_postgres::types::{ToSql, Type};

use crate::connect::{Db, Live};
use crate::error::DbError;

/// In order, numbered from 1 without a gap.
const FILES: &[(&str, &str)] = &[
    ("0001_base.sql", include_str!("../migrations/0001_base.sql")),
    (
        "0002_users.sql",
        include_str!("../migrations/0002_users.sql"),
    ),
    (
        "0003_places_and_access.sql",
        include_str!("../migrations/0003_places_and_access.sql"),
    ),
    (
        "0004_devices_and_rules.sql",
        include_str!("../migrations/0004_devices_and_rules.sql"),
    ),
    (
        "0005_stream_kinds.sql",
        include_str!("../migrations/0005_stream_kinds.sql"),
    ),
    (
        "0006_keys_and_plans.sql",
        include_str!("../migrations/0006_keys_and_plans.sql"),
    ),
];

/// Rebuilding a large table takes longer than a query may. The wait for another service that
/// migrates at the same time counts too.
const LIMIT: Duration = Duration::from_secs(300);

/// Any number, as long as nothing else in this database locks the same one.
const LOCK: i64 = 0x0062_685F_6462;

const TABLE: &str = "create table if not exists bh_migration (
    version int primary key,
    applied_at timestamptz not null default now()
)";

struct Migration {
    version: i32,
    name: &'static str,
    sql: &'static str,
}

impl Db {
    /// Applies the migrations this database does not have yet and returns how many that were.
    /// It uses a connection of its own, whose end releases the lock whatever happens.
    pub async fn migrate(&self) -> Result<u32, DbError> {
        let known = numbered(FILES)?;
        let mut live = Live::open(self.options(), LIMIT).await?;
        timeout(LIMIT, apply(&mut live.client, &known))
            .await
            .unwrap_or(Err(DbError::TimedOut))
    }
}

async fn apply(client: &mut Client, known: &[Migration]) -> Result<u32, DbError> {
    let failed = |error: tokio_postgres::Error| DbError::from_query(&error);
    client
        .query_typed("select pg_advisory_lock($1)", &[(&LOCK, Type::INT8)])
        .await
        .map_err(failed)?;
    client.batch_execute(TABLE).await.map_err(failed)?;
    let applied: Vec<i32> = client
        .query_typed("select version from bh_migration", &[])
        .await
        .and_then(|rows| rows.iter().map(|row| row.try_get(0)).collect())
        .map_err(failed)?;

    let mut count = 0;
    for migration in missing(known, &applied)? {
        bh_log::info!("Applying the database migration {}.", migration.name);
        let version: &(dyn ToSql + Sync) = &migration.version;
        let transaction = client.transaction().await.map_err(failed)?;
        transaction
            .batch_execute(migration.sql)
            .await
            .map_err(failed)?;
        transaction
            .query_typed(
                "insert into bh_migration (version) values ($1)",
                &[(version, Type::INT4)],
            )
            .await
            .map_err(failed)?;
        transaction.commit().await.map_err(failed)?;
        count += 1;
    }
    Ok(count)
}

/// What is known and not applied, in order.
fn missing<'a>(known: &'a [Migration], applied: &[i32]) -> Result<Vec<&'a Migration>, DbError> {
    let highest = known.last().map_or(0, |migration| migration.version);
    if let Some(&found) = applied.iter().max().filter(|found| **found > highest) {
        return Err(DbError::SchemaNewer {
            found,
            known: highest,
        });
    }
    Ok(known
        .iter()
        .filter(|migration| !applied.contains(&migration.version))
        .collect())
}

/// A list out of order is a mistake in this program; the tests find it before anybody else.
fn numbered(files: &[(&'static str, &'static str)]) -> Result<Vec<Migration>, DbError> {
    (1..)
        .zip(files)
        .map(|(expected, &(name, sql))| match version_of(name) {
            Some(version) if version == expected => Ok(Migration { version, name, sql }),
            _ => Err(DbError::Other {
                said: format!("the migration {name} is not number {expected}"),
            }),
        })
        .collect()
}

/// The number in `0001_<what>.sql`.
fn version_of(name: &str) -> Option<i32> {
    let (digits, what) = name.strip_suffix(".sql")?.split_once('_')?;
    let shaped = digits.len() == 4 && digits.chars().all(|c| c.is_ascii_digit());
    if !shaped || what.is_empty() {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREE: &[(&str, &str)] = &[("0001_a.sql", ""), ("0002_b.sql", ""), ("0003_c.sql", "")];

    fn versions(applied: &[i32]) -> Vec<i32> {
        let known = numbered(THREE).ok().unwrap();
        let missing = missing(&known, applied).ok().unwrap();
        missing.iter().map(|migration| migration.version).collect()
    }

    #[test]
    fn a_name_gives_its_number() {
        assert_eq!(version_of("0001_base.sql"), Some(1));
        assert_eq!(version_of("0120_more_tables.sql"), Some(120));
        for name in [
            "1_a.sql",
            "00001_a.sql",
            "+001_a.sql",
            "0001.sql",
            "0001_.sql",
            "0001_a",
        ] {
            assert_eq!(version_of(name), None, "{name}");
        }
    }

    #[test]
    fn only_what_is_missing_is_applied_in_order() {
        assert_eq!(versions(&[]), [1, 2, 3]);
        assert_eq!(versions(&[1]), [2, 3]);
        assert_eq!(versions(&[3, 1]), [2]);
        assert!(versions(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn a_newer_database_is_refused() {
        let known = numbered(THREE).ok().unwrap();
        assert_eq!(
            missing(&known, &[1, 2, 3, 5]).err(),
            Some(DbError::SchemaNewer { found: 5, known: 3 })
        );
    }

    #[test]
    fn a_gap_or_a_wrong_order_is_refused() {
        assert!(numbered(&[("0002_b.sql", "")]).is_err());
        assert!(numbered(&[("0001_a.sql", ""), ("0003_c.sql", "")]).is_err());
        assert!(numbered(&[("0001_a.sql", ""), ("0001_b.sql", "")]).is_err());
    }

    #[test]
    fn every_file_in_the_folder_is_in_the_list() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let mut found: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        found.sort();
        let listed: Vec<&str> = FILES.iter().map(|(name, _)| *name).collect();
        assert_eq!(found, listed);
        assert!(numbered(FILES).is_ok());
    }
}
