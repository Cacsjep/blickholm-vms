//! What the settings file holds and the rules its values must pass.

use std::fmt;

use bh_model::fingerprint::Fingerprint;
use bh_model::registration::RegistrationRequest;
use bh_model::service::{HostName, RecordingRole, ServiceKind};
use serde::{Deserialize, Serialize};

use crate::error::ConfigError;

/// Read through [`crate::load`], not by `serde`: the port a file leaves out depends on the kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Settings {
    pub port: u16,
    pub database: Option<Database>,
    pub management: Option<Management>,
    /// Of a recording server, which is active when none is named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<RecordingRole>,
}

/// The Postgres of the management server.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Database {
    pub host: String,
    pub port: u16,
    pub name: String,
    pub user: String,
    pub password: String,
}

impl Default for Database {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 5432,
            name: String::new(),
            user: String::new(),
            password: String::new(),
        }
    }
}

/// By hand, so that the password never reaches a log line.
impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("name", &self.name)
            .field("user", &self.user)
            .field("password", &format_args!("***"))
            .finish()
    }
}

/// The management server a recording server belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Management {
    /// `host:port`.
    pub address: String,
    /// Remembered at first contact.
    pub fingerprint: Option<Fingerprint>,
}

pub fn default_port(kind: ServiceKind) -> u16 {
    match kind {
        ServiceKind::Management => 7443,
        ServiceKind::Recording => 7444,
    }
}

impl Settings {
    pub fn defaults(kind: ServiceKind) -> Self {
        Self {
            port: default_port(kind),
            database: None,
            management: None,
            role: None,
        }
    }

    /// Whether these can be the settings of a service of this kind.
    pub fn check(&self, kind: ServiceKind) -> Result<(), ConfigError> {
        if kind == ServiceKind::Management && self.role.is_some() {
            return Err(ConfigError::RoleOnManagement);
        }
        if self.port == 0 {
            return Err(ConfigError::ZeroPort { which: "port" });
        }
        if let Some(database) = &self.database {
            if database.port == 0 {
                return Err(ConfigError::ZeroPort {
                    which: "database port",
                });
            }
            check_text("database host", &database.host)?;
            check_text("database name", &database.name)?;
            check_text("database user", &database.user)?;
        }
        if let Some(management) = &self.management {
            check_address(&management.address)?;
        }
        Ok(())
    }
}

fn check_text(which: &'static str, text: &str) -> Result<(), ConfigError> {
    if text.is_empty() {
        return Err(ConfigError::Empty { which });
    }
    if text.chars().count() > 255 {
        return Err(ConfigError::TooLong { which });
    }
    Ok(())
}

/// `bh-model` keeps its address rule to itself and applies it when a registration is made, so one
/// is made and thrown away: a second copy of the rule here could drift from it.
fn check_address(address: &str) -> Result<(), ConfigError> {
    HostName::parse("unused")
        .and_then(|name| {
            RegistrationRequest::new(
                name,
                RecordingRole::Active,
                address.to_owned(),
                String::new(),
            )
        })
        .map(drop)
        .map_err(ConfigError::Address)
}
