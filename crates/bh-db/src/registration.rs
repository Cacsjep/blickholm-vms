//! The recording servers that asked to join, one row for each.

use bh_model::fingerprint::Fingerprint;
use bh_model::id::ServerId;
use bh_model::registration::{Registration, RegistrationRequest, RegistrationState};
use bh_model::service::{HostName, RecordingRole};
use tokio_postgres::Row;

use crate::connect::{Db, text};
use crate::error::DbError;

/// The columns in the order in which [`stored`] reads them.
macro_rules! select {
    ($rest:literal) => {
        concat!(
            "select id, name, role, address, version, fingerprint, state from bh_registration ",
            $rest
        )
    };
}

const ALL: &str = select!("order by name, id limit 10000");
const BY_ID: &str = select!("where id = $1");
const BY_FINGERPRINT: &str = select!("where fingerprint = $1");

const SAVE: &str = "insert into bh_registration
        (id, name, role, address, version, fingerprint, state)
    values ($1, $2, $3, $4, $5, $6, $7)
    on conflict (id) do update set
        name = excluded.name,
        role = excluded.role,
        address = excluded.address,
        version = excluded.version,
        fingerprint = excluded.fingerprint,
        state = excluded.state";

const REMOVE: &str = "delete from bh_registration where id = $1 returning id";

const NEW_ID: &str = "select gen_random_uuid()::text";

impl Db {
    /// Ordered by name, at most 10,000.
    pub async fn registrations(&self) -> Result<Vec<Registration>, DbError> {
        let rows = self.rows(ALL, &[]).await?;
        rows.iter().map(read).collect()
    }

    pub async fn registration(&self, id: &ServerId) -> Result<Option<Registration>, DbError> {
        let rows = self.rows(BY_ID, &[id.as_str()]).await?;
        rows.first().map(read).transpose()
    }

    pub async fn registration_by_fingerprint(
        &self,
        fingerprint: &Fingerprint,
    ) -> Result<Option<Registration>, DbError> {
        let rows = self.rows(BY_FINGERPRINT, &[fingerprint.as_str()]).await?;
        rows.first().map(read).transpose()
    }

    /// Adds the server or replaces what is stored under its id. Another server with the same
    /// fingerprint makes it `DbError::Duplicate`.
    pub async fn save_registration(&self, registration: &Registration) -> Result<(), DbError> {
        let values: [&str; 7] = [
            registration.id.as_str(),
            registration.name.as_str(),
            role_text(registration.role),
            &registration.address,
            &registration.version,
            registration.fingerprint.as_str(),
            state_text(registration.state),
        ];
        self.rows(SAVE, &values).await.map(drop)
    }

    /// Whether there was one to remove.
    pub async fn remove_registration(&self, id: &ServerId) -> Result<bool, DbError> {
        let rows = self.rows(REMOVE, &[id.as_str()]).await?;
        Ok(!rows.is_empty())
    }

    /// A new id for a server that is not stored yet.
    pub async fn new_server_id(&self) -> Result<ServerId, DbError> {
        let rows = self.rows(NEW_ID, &[]).await?;
        let id = rows.first().map(|row| text(row, 0)).transpose()?;
        ServerId::parse(id.unwrap_or_default()).map_err(|error| DbError::BadValue {
            entry: "a new server id".to_owned(),
            said: error.to_string(),
        })
    }
}

/// A row as it stands in the database, before the rules of `bh-model`.
#[derive(Clone, Copy)]
struct Stored<'a> {
    id: &'a str,
    name: &'a str,
    role: &'a str,
    address: &'a str,
    version: &'a str,
    fingerprint: &'a str,
    state: &'a str,
}

fn read(row: &Row) -> Result<Registration, DbError> {
    checked(stored(row)?)
}

fn stored(row: &Row) -> Result<Stored<'_>, DbError> {
    Ok(Stored {
        id: text(row, 0)?,
        name: text(row, 1)?,
        role: text(row, 2)?,
        address: text(row, 3)?,
        version: text(row, 4)?,
        fingerprint: text(row, 5)?,
        state: text(row, 6)?,
    })
}

fn checked(stored: Stored<'_>) -> Result<Registration, DbError> {
    let bad = |said: String| DbError::BadValue {
        entry: format!("the registration {:?}", start(stored.id)),
        said,
    };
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
    let name = HostName::parse(stored.name).map_err(|error| bad(error.to_string()))?;
    let fingerprint =
        Fingerprint::parse(stored.fingerprint).map_err(|error| bad(error.to_string()))?;
    // The rule for an address is reached only through a request.
    let request = RegistrationRequest::new(
        name.clone(),
        role,
        stored.address.to_owned(),
        stored.version.to_owned(),
    )
    .map_err(|error| bad(error.to_string()))?;
    Ok(Registration {
        id,
        name,
        role,
        address: request.address().to_owned(),
        version: request.version().to_owned(),
        fingerprint,
        state,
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
        name: "rec-01.vms.example",
        role: "failover",
        address: "192.0.2.7:8443",
        version: "0.1.0",
        fingerprint: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        state: "accepted",
    };

    #[test]
    fn a_valid_row_becomes_a_registration() {
        let read = checked(GOOD).unwrap();
        assert_eq!(read.id.as_str(), GOOD.id);
        assert_eq!(read.name.as_str(), GOOD.name);
        assert_eq!(read.role, RecordingRole::Failover);
        assert_eq!(read.address, GOOD.address);
        assert_eq!(read.version, GOOD.version);
        assert_eq!(read.fingerprint.as_str(), GOOD.fingerprint);
        assert_eq!(read.state, RegistrationState::Accepted);
    }

    #[test]
    fn a_value_the_model_refuses_is_an_error_that_names_the_row() {
        let bad = [
            Stored { id: "7", ..GOOD },
            Stored { name: "-x", ..GOOD },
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
