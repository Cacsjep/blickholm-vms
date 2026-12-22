//! How a recording server asks a management server to join. What is kept of it afterwards is in
//! [`crate::server`].

use std::net::Ipv6Addr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::error::{ModelError, shown};
use crate::service::{HostName, RecordingRole};

/// What a recording server sends to join.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistrationRequest {
    name: HostName,
    role: RecordingRole,
    /// Where the management server reaches the recording server, `host:port`.
    #[serde(deserialize_with = "read_address")]
    address: String,
    version: String,
}

impl RegistrationRequest {
    pub fn new(
        name: HostName,
        role: RecordingRole,
        address: String,
        version: String,
    ) -> Result<Self, ModelError> {
        check_address(&address)?;
        Ok(Self {
            name,
            role,
            address,
            version,
        })
    }

    pub fn name(&self) -> &HostName {
        &self.name
    }

    pub fn role(&self) -> RecordingRole {
        self.role
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn version(&self) -> &str {
        &self.version
    }
}

/// How far a server is with joining.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistrationState {
    Pending,
    Accepted,
    Rejected,
}

/// The rule for `host:port`. An IPv6 literal needs brackets, or its last group could not be told
/// from the port.
pub fn check_address(text: &str) -> Result<(), ModelError> {
    let bracketed = text.strip_prefix('[');
    let parts = match bracketed {
        Some(rest) => rest.split_once("]:"),
        None => text.rsplit_once(':'),
    };
    let Some((host, port)) = parts else {
        return Err(ModelError::BadAddress { given: shown(text) });
    };
    // An IPv4 literal passes the host name rule, so it needs no case of its own.
    let host_valid = if bracketed.is_some() {
        host.parse::<Ipv6Addr>().is_ok()
    } else {
        HostName::parse(host).is_ok()
    };
    if !host_valid {
        return Err(ModelError::BadAddressHost { given: shown(text) });
    }
    // The number parser alone would take a leading `+` and any count of zeros.
    let digits = port.len() <= 5 && port.chars().all(|c| c.is_ascii_digit());
    if !digits || !matches!(port.parse::<u16>(), Ok(1..)) {
        return Err(ModelError::BadPort { given: shown(text) });
    }
    Ok(())
}

pub(crate) fn read_address<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    check_address(&text).map_err(D::Error::custom)?;
    Ok(text)
}

#[cfg(test)]
mod tests;
