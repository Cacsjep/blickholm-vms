//! The servers a management server knows, who of them may connect, and how one is let in.

use serde::{Deserialize, Serialize};

use crate::error::ModelError;
use crate::fingerprint::Fingerprint;
use crate::id::{ServerId, SiteId};
use crate::name::DisplayName;
use crate::registration::{RegistrationState, read_address};
use crate::service::{HostName, RecordingRole};

/// What the management server keeps of a recording server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    pub id: ServerId,
    /// What people call it.
    pub name: DisplayName,
    /// What the server says it is called. Nothing is addressed by it.
    pub host_name: HostName,
    pub role: RecordingRole,
    #[serde(deserialize_with = "read_address")]
    pub address: String,
    pub version: String,
    pub fingerprint: Fingerprint,
    pub state: RegistrationState,
    /// Set while the server is accepted, and only then.
    pub site: Option<SiteId>,
}

/// Why a server that shows a certificate is turned away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    NotAcceptedYet,
    Rejected,
    OtherCertificate,
}

/// What a person does with a server that asked to join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Accept { site: SiteId },
    Reject,
}

impl Server {
    /// The server after a decision. Every decision may be taken back; taking the same one twice
    /// is reported, not ignored.
    pub fn decided(&self, decision: Decision) -> Result<Self, ModelError> {
        let (state, site) = match decision {
            Decision::Accept { site } => (RegistrationState::Accepted, Some(site)),
            Decision::Reject => (RegistrationState::Rejected, None),
        };
        if state == self.state {
            return Err(ModelError::AlreadyInState { state });
        }
        Ok(Self {
            state,
            site,
            ..self.clone()
        })
    }
}

/// The state is looked at first: who is not accepted learns nothing about the stored certificate.
pub fn may_connect(server: &Server, presented: &Fingerprint) -> Result<(), Refusal> {
    match server.state {
        RegistrationState::Pending => Err(Refusal::NotAcceptedYet),
        RegistrationState::Rejected => Err(Refusal::Rejected),
        RegistrationState::Accepted if server.fingerprint == *presented => Ok(()),
        RegistrationState::Accepted => Err(Refusal::OtherCertificate),
    }
}

#[cfg(test)]
mod tests;
