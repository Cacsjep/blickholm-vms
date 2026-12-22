//! The recording servers that asked to join, one row for each.

use bh_model::error::ModelError;
use bh_model::fingerprint::Fingerprint;
use bh_model::id::{ServerId, SiteId};
use bh_model::name::DisplayName;
use bh_model::registration::{RegistrationState, check_address};
use bh_model::server::Server;
use bh_model::service::{HostName, RecordingRole};
use tokio_postgres::Row;

use crate::connect::{Db, maybe_text, text};
use crate::error::DbError;

/// The columns in the order in which [`stored`] reads them.
macro_rules! select {
    ($rest:literal) => {
        concat!(
            "select id::text, name, host_name, role, address, version, fingerprint, state,
                site_id::text from bh_server ",
            $rest
        )
    };
}

const ALL: &str = select!("order by name, id limit 10000");
const BY_ID: &str = select!("where id = $1::uuid");
const BY_FINGERPRINT: &str = select!("where fingerprint = $1");

const SAVE: &str = "insert into bh_server
        (id, name, host_name, role, address, version, fingerprint, state, site_id)
    values ($1::uuid, $2, $3, $4, $5, $6, $7, $8, nullif($9, '')::uuid)
    on conflict (id) do update set
        name = excluded.name,
        host_name = excluded.host_name,
        role = excluded.role,
        address = excluded.address,
        version = excluded.version,
        fingerprint = excluded.fingerprint,
        state = excluded.state,
        site_id = excluded.site_id";

const REMOVE: &str = "delete from bh_server where id = $1::uuid returning id::text";

const NEW_ID: &str = "select gen_random_uuid()::text";

impl Db {
    /// Ordered by name, at most 10,000.
    pub async fn servers(&self) -> Result<Vec<Server>, DbError> {
        let rows = self.rows(ALL, &[]).await?;
        rows.iter().map(read).collect()
    }

    pub async fn server(&self, id: &ServerId) -> Result<Option<Server>, DbError> {
        let rows = self.rows(BY_ID, &[id.as_str()]).await?;
        rows.first().map(read).transpose()
    }

    pub async fn server_by_fingerprint(
        &self,
        fingerprint: &Fingerprint,
    ) -> Result<Option<Server>, DbError> {
        let rows = self.rows(BY_FINGERPRINT, &[fingerprint.as_str()]).await?;
        rows.first().map(read).transpose()
    }

    /// Adds the server or replaces what is stored under its id. Another server with the same
    /// fingerprint makes it `DbError::Duplicate`.
    pub async fn save_server(&self, server: &Server) -> Result<(), DbError> {
        let values: [&str; 9] = [
            server.id.as_str(),
            server.name.as_str(),
            server.host_name.as_str(),
            role_text(server.role),
            &server.address,
            &server.version,
            server.fingerprint.as_str(),
            state_text(server.state),
            // Every parameter is a text; the statement turns the empty one into no site.
            server.site.as_ref().map_or("", SiteId::as_str),
        ];
        self.rows(SAVE, &values).await.map(drop)
    }

    /// Whether there was one to remove. A server that still has devices is
    /// `DbError::BrokenLink`.
    pub async fn remove_server(&self, id: &ServerId) -> Result<bool, DbError> {
        let rows = self.rows(REMOVE, &[id.as_str()]).await?;
        Ok(!rows.is_empty())
    }

    /// A new id for something that is not stored yet, such as a `DeviceId`.
    pub async fn new_id<T: TryFrom<String, Error = ModelError>>(&self) -> Result<T, DbError> {
        T::try_from(self.new_uuid().await?).map_err(|error| DbError::BadValue {
            entry: "a new id".to_owned(),
            said: error.to_string(),
        })
    }

    pub async fn new_server_id(&self) -> Result<ServerId, DbError> {
        self.new_id().await
    }

    pub(crate) async fn new_uuid(&self) -> Result<String, DbError> {
        let rows = self.rows(NEW_ID, &[]).await?;
        let id = rows.first().map(|row| text(row, 0)).transpose()?;
        Ok(id.unwrap_or_default().to_owned())
    }
}

/// A row as it stands in the database, before the rules of `bh-model`.
#[derive(Clone, Copy)]
struct Stored<'a> {
    id: &'a str,
    name: &'a str,
    host_name: &'a str,
    role: &'a str,
    address: &'a str,
    version: &'a str,
    fingerprint: &'a str,
    state: &'a str,
    site: Option<&'a str>,
}

fn read(row: &Row) -> Result<Server, DbError> {
    checked(stored(row)?)
}

fn stored(row: &Row) -> Result<Stored<'_>, DbError> {
    Ok(Stored {
        id: text(row, 0)?,
        name: text(row, 1)?,
        host_name: text(row, 2)?,
        role: text(row, 3)?,
        address: text(row, 4)?,
        version: text(row, 5)?,
        fingerprint: text(row, 6)?,
        state: text(row, 7)?,
        site: maybe_text(row, 8)?,
    })
}

fn checked(stored: Stored<'_>) -> Result<Server, DbError> {
    let bad = |said: String| DbError::bad_value("the server", stored.id, &said);
    let role = role_of(stored.role).ok_or_else(|| {
        let given = start(stored.role);
        bad(format!(
            "{given:?} is not a role: it must be active or failover."
        ))
    })?;
    let state = state_of(stored.state).ok_or_else(|| {
        let given = start(stored.state);
        bad(format!(
            "{given:?} is not a state: it must be pending, accepted or rejected."
        ))
    })?;
    let id = ServerId::parse(stored.id).map_err(|error| bad(error.to_string()))?;
    let name = DisplayName::parse(stored.name).map_err(|error| bad(error.to_string()))?;
    let host_name = HostName::parse(stored.host_name).map_err(|error| bad(error.to_string()))?;
    let fingerprint =
        Fingerprint::parse(stored.fingerprint).map_err(|error| bad(error.to_string()))?;
    check_address(stored.address).map_err(|error| bad(error.to_string()))?;
    let site = stored
        .site
        .map(SiteId::parse)
        .transpose()
        .map_err(|error| bad(error.to_string()))?;
    Ok(Server {
        id,
        name,
        host_name,
        role,
        address: stored.address.to_owned(),
        version: stored.version.to_owned(),
        fingerprint,
        state,
        site,
    })
}

/// Enough of a wrong value to recognise it.
fn start(text: &str) -> String {
    text.chars().take(100).collect()
}

fn role_text(role: RecordingRole) -> &'static str {
    match role {
        RecordingRole::Active => "active",
        RecordingRole::Failover => "failover",
    }
}

fn role_of(text: &str) -> Option<RecordingRole> {
    [RecordingRole::Active, RecordingRole::Failover]
        .into_iter()
        .find(|role| role_text(*role) == text)
}

fn state_text(state: RegistrationState) -> &'static str {
    match state {
        RegistrationState::Pending => "pending",
        RegistrationState::Accepted => "accepted",
        RegistrationState::Rejected => "rejected",
    }
}

fn state_of(text: &str) -> Option<RegistrationState> {
    [
        RegistrationState::Pending,
        RegistrationState::Accepted,
        RegistrationState::Rejected,
    ]
    .into_iter()
    .find(|state| state_text(*state) == text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Stored<'static> = Stored {
        id: "0f8fad5b-d9cb-469f-a165-70867728950e",
        name: "Hall 1",
        host_name: "rec-01.vms.example",
        role: "failover",
        address: "192.0.2.7:8443",
        version: "0.1.0",
        fingerprint: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        state: "accepted",
        site: Some("7c9e6679-7425-40de-944b-e07fc1f90ae7"),
    };

    #[test]
    fn a_valid_row_becomes_a_server() {
        let read = checked(GOOD).unwrap();
        assert_eq!(read.id.as_str(), GOOD.id);
        assert_eq!(read.name.as_str(), GOOD.name);
        assert_eq!(read.host_name.as_str(), GOOD.host_name);
        assert_eq!(read.role, RecordingRole::Failover);
        assert_eq!(read.address, GOOD.address);
        assert_eq!(read.version, GOOD.version);
        assert_eq!(read.fingerprint.as_str(), GOOD.fingerprint);
        assert_eq!(read.state, RegistrationState::Accepted);
        assert_eq!(read.site.as_ref().map(SiteId::as_str), GOOD.site);
        let without = checked(Stored { site: None, ..GOOD }).unwrap();
        assert_eq!(without.site, None);
    }

    #[test]
    fn a_value_the_model_refuses_is_an_error_that_names_the_row() {
        let bad = [
            Stored { id: "7", ..GOOD },
            Stored { name: "", ..GOOD },
            Stored {
                host_name: "-x",
                ..GOOD
            },
            Stored {
                site: Some("7"),
                ..GOOD
            },
            Stored {
                role: "Active",
                ..GOOD
            },
            Stored {
                address: "192.0.2.7",
                ..GOOD
            },
            Stored {
                fingerprint: "abcd",
                ..GOOD
            },
            Stored { state: "", ..GOOD },
        ];
        for row in bad {
            let error = checked(row).unwrap_err();
            assert!(matches!(error, DbError::BadValue { .. }), "{error}");
            assert!(error.to_string().contains(row.id), "{error}");
        }
    }

    #[test]
    fn roles_and_states_come_back_as_they_were_written() {
        for role in [RecordingRole::Active, RecordingRole::Failover] {
            assert_eq!(role_of(role_text(role)), Some(role));
        }
        for state in [
            RegistrationState::Pending,
            RegistrationState::Accepted,
            RegistrationState::Rejected,
        ] {
            assert_eq!(state_of(state_text(state)), Some(state));
        }
    }
}
