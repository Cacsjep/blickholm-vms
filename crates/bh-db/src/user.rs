//! The users who sign in on the page, and their sessions.

use bh_model::error::ModelError;
use bh_model::user::{User, UserId, UserRole};
use tokio_postgres::Row;

use crate::connect::{Db, text};
use crate::error::DbError;

/// The constraint that keeps a name from being taken twice.
const NAME_ONCE: &str = "bh_user_name_once";

const COUNT: &str = "select count(*) from bh_user";

// Every hash has a salt of its own, so a row that holds this very hash was stored by an earlier
// run of the same call, and the call has succeeded.
const CREATE: &str = "insert into bh_user (name, name_key, password_hash, role)
    values ($1, $2, $3, $4)
    on conflict (name_key) do update set name = bh_user.name
        where bh_user.password_hash = excluded.password_hash
    returning id, name, role";

// A statement does not see a row that another one is just storing. The fixed id makes the second
// of two set-ups wait for the first at the primary key and then find it taken.
const CREATE_FIRST: &str = "insert into bh_user (id, name, name_key, password_hash, role)
    overriding system value
    select 1, $1, $2, $3, $4
        where not exists (select 1 from bh_user where password_hash <> $3)
    on conflict (id) do update set name = bh_user.name
        where bh_user.password_hash = excluded.password_hash
    returning id, name, role";

const LOGIN: &str = "select id, name, role, password_hash from bh_user where name_key = $1";

const CREATE_SESSION: &str = "insert into bh_session (token_hash, user_id, expires_at)
    values ($1, $2::bigint, now() + make_interval(secs => $3::double precision))
    on conflict (token_hash) do nothing";

// The length goes through seconds, because an interval of days is an hour longer or shorter when
// the clocks change.
const SESSION_USER: &str = "with seen as (
        update bh_session set
            last_seen = now(),
            expires_at = now() + make_interval(
                secs => extract(epoch from expires_at - last_seen)::double precision)
        where token_hash = $1 and expires_at > now()
            and last_seen < now() - interval '1 minute'
    )
    select bh_user.id, bh_user.name, bh_user.role
        from bh_session join bh_user on bh_user.id = bh_session.user_id
        where bh_session.token_hash = $1 and bh_session.expires_at > now()";

const END_SESSION: &str = "delete from bh_session where token_hash = $1 returning token_hash";

const END_EXPIRED: &str = "with ended as (
        delete from bh_session where expires_at <= now() returning token_hash
    )
    select count(*) from ended";

impl Db {
    pub async fn user_count(&self) -> Result<u64, DbError> {
        count(&self.rows(COUNT, &[]).await?)
    }

    /// Adds a user. A name that is taken, in any case, is `DbError::Duplicate`, except by a user
    /// with this very hash: that is this call, run a second time after a lost connection.
    pub async fn create_user(
        &self,
        name: &str,
        password_hash: &str,
        role: UserRole,
    ) -> Result<User, DbError> {
        let values: [&str; 4] = [name, &name_key(name), password_hash, role.as_str()];
        match self.rows(CREATE, &values).await?.first() {
            Some(row) => read(row),
            None => Err(DbError::Duplicate {
                rule: NAME_ONCE.to_owned(),
            }),
        }
    }

    /// Adds a user when there is none yet; `None` when there is one. Of several calls at once
    /// exactly one adds its user.
    pub async fn create_first_user(
        &self,
        name: &str,
        password_hash: &str,
        role: UserRole,
    ) -> Result<Option<User>, DbError> {
        let values: [&str; 4] = [name, &name_key(name), password_hash, role.as_str()];
        match self.rows(CREATE_FIRST, &values).await {
            Ok(rows) => rows.first().map(read).transpose(),
            // The other one of two at once had the same name, and Postgres saw that first.
            Err(DbError::Duplicate { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The user with this name, in any case, and the stored hash of the password.
    pub async fn user_login(&self, name: &str) -> Result<Option<(User, String)>, DbError> {
        let rows = self.rows(LOGIN, &[&name_key(name)]).await?;
        rows.first()
            .map(|row| Ok((read(row)?, text(row, 3)?.to_owned())))
            .transpose()
    }

    /// `valid_seconds` is how long the session lives without being used.
    pub async fn create_session(
        &self,
        token_hash: &str,
        user: UserId,
        valid_seconds: u32,
    ) -> Result<(), DbError> {
        let (user, seconds) = (user.get().to_string(), valid_seconds.to_string());
        self.rows(CREATE_SESSION, &[token_hash, &user, &seconds])
            .await
            .map(drop)
    }

    /// The user of a session that has not expired. The session then lives for its whole length
    /// again; that is written at most once a minute.
    pub async fn session_user(&self, token_hash: &str) -> Result<Option<User>, DbError> {
        let rows = self.rows(SESSION_USER, &[token_hash]).await?;
        rows.first().map(read).transpose()
    }

    /// Whether there was one to end.
    pub async fn end_session(&self, token_hash: &str) -> Result<bool, DbError> {
        let rows = self.rows(END_SESSION, &[token_hash]).await?;
        Ok(!rows.is_empty())
    }

    /// Removes what has expired and says how many sessions that were.
    pub async fn end_expired_sessions(&self) -> Result<u64, DbError> {
        count(&self.rows(END_EXPIRED, &[]).await?)
    }
}

/// Made here and not by Postgres, whose `lower` depends on the locale of the database.
fn name_key(name: &str) -> String {
    name.to_lowercase()
}

fn count(rows: &[Row]) -> Result<u64, DbError> {
    let counted = rows.first().map(|row| number(row, 0)).transpose()?;
    // A count is never negative.
    Ok(counted.and_then(|n| u64::try_from(n).ok()).unwrap_or(0))
}

fn number(row: &Row, at: usize) -> Result<i64, DbError> {
    row.try_get(at).map_err(|error| DbError::from_query(&error))
}

/// The first three columns: id, name and role.
fn read(row: &Row) -> Result<User, DbError> {
    checked(number(row, 0)?, text(row, 1)?, text(row, 2)?)
}

fn checked(id: i64, name: &str, role: &str) -> Result<User, DbError> {
    let bad = |error: ModelError| DbError::BadValue {
        entry: format!("the user {id}"),
        said: error.to_string(),
    };
    Ok(User {
        id: UserId::new(id).map_err(bad)?,
        name: name.to_owned(),
        role: UserRole::parse(role).map_err(bad)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valid_row_becomes_a_user() {
        let user = checked(7, "Jörg", "administrator").unwrap();
        assert_eq!((user.id.get(), user.name.as_str()), (7, "Jörg"));
        assert_eq!(user.role, UserRole::Administrator);
    }

    #[test]
    fn a_value_the_model_refuses_is_an_error_that_names_the_row() {
        for (id, role) in [(0, "administrator"), (7, "king")] {
            let error = checked(id, "Jörg", role).unwrap_err();
            assert!(matches!(error, DbError::BadValue { .. }), "{error}");
            assert!(error.to_string().contains(&format!("the user {id}")));
        }
    }

    #[test]
    fn a_name_is_the_same_in_any_case() {
        assert_eq!(name_key("JÖRG"), name_key("jörg"));
        assert_ne!(name_key("jorg"), name_key("jörg"));
    }
}
