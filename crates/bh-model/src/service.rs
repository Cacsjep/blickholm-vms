//! What a running service says about itself.

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, shown};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceKind {
    Management,
    Recording,
}

/// The failover server is the recording server in a second role, the same program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingRole {
    Active,
    Failover,
}

/// A host name as it is compared and stored: lower case.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HostName(String);

impl HostName {
    pub fn parse(text: &str) -> Result<Self, ModelError> {
        let edge = ['-', '.'];
        let valid = (1..=253).contains(&text.len())
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || edge.contains(&c))
            && !text.starts_with(edge)
            && !text.ends_with(edge);
        if !valid {
            return Err(ModelError::BadHostName { given: shown(text) });
        }
        Ok(Self(text.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for HostName {
    type Error = ModelError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<HostName> for String {
    fn from(name: HostName) -> Self {
        name.0
    }
}

/// The fields are private so that no value exists with a role that does not fit its kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ServiceInfoWire")]
pub struct ServiceInfo {
    kind: ServiceKind,
    role: Option<RecordingRole>,
    name: HostName,
    version: String,
}

impl ServiceInfo {
    pub fn new(
        kind: ServiceKind,
        role: Option<RecordingRole>,
        name: HostName,
        version: String,
    ) -> Result<Self, ModelError> {
        match (kind, role) {
            (ServiceKind::Management, Some(role)) => Err(ModelError::RoleOnManagement { role }),
            (ServiceKind::Recording, None) => Err(ModelError::MissingRole),
            _ => Ok(Self {
                kind,
                role,
                name,
                version,
            }),
        }
    }

    pub fn kind(&self) -> ServiceKind {
        self.kind
    }

    pub fn role(&self) -> Option<RecordingRole> {
        self.role
    }

    pub fn name(&self) -> &HostName {
        &self.name
    }

    pub fn version(&self) -> &str {
        &self.version
    }
}

/// What is read before the rule between kind and role is applied.
#[derive(Deserialize)]
struct ServiceInfoWire {
    kind: ServiceKind,
    role: Option<RecordingRole>,
    name: HostName,
    version: String,
}

impl TryFrom<ServiceInfoWire> for ServiceInfo {
    type Error = ModelError;

    fn try_from(wire: ServiceInfoWire) -> Result<Self, Self::Error> {
        Self::new(wire.kind, wire.role, wire.name, wire.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name() -> HostName {
        HostName::parse("vms.example").unwrap()
    }

    fn info(kind: ServiceKind, role: Option<RecordingRole>) -> Result<ServiceInfo, ModelError> {
        ServiceInfo::new(kind, role, name(), "0.1.0".to_owned())
    }

    #[test]
    fn host_names_are_stored_lower_case() {
        let name = HostName::parse("Rec-01.VMS.Example").unwrap();
        assert_eq!(name.as_str(), "rec-01.vms.example");
        assert!(HostName::parse("a").is_ok());
        assert!(HostName::parse(&"a".repeat(253)).is_ok());
    }

    #[test]
    fn host_names_outside_the_rule_are_refused() {
        let long = "a".repeat(254);
        let bad = [
            "", &long, "-vms", "vms-", ".vms", "vms.", "v ms", "v_ms", "vms:1", "vmsé",
        ];
        for text in bad {
            assert!(HostName::parse(text).is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn host_name_goes_through_json() {
        let json = serde_json::to_string(&name()).unwrap();
        assert_eq!(json, "\"vms.example\"");
        assert_eq!(serde_json::from_str::<HostName>(&json).unwrap(), name());
        assert!(serde_json::from_str::<HostName>("\"-vms\"").is_err());
    }

    #[test]
    fn role_must_fit_the_kind() {
        assert!(info(ServiceKind::Management, None).is_ok());
        assert!(info(ServiceKind::Recording, Some(RecordingRole::Active)).is_ok());
        assert!(info(ServiceKind::Recording, Some(RecordingRole::Failover)).is_ok());
        assert_eq!(
            info(ServiceKind::Management, Some(RecordingRole::Active)),
            Err(ModelError::RoleOnManagement {
                role: RecordingRole::Active
            })
        );
        assert_eq!(
            info(ServiceKind::Recording, None),
            Err(ModelError::MissingRole)
        );
    }

    #[test]
    fn info_goes_through_json() {
        let sent = info(ServiceKind::Recording, Some(RecordingRole::Failover)).unwrap();
        let json = serde_json::to_string(&sent).unwrap();
        assert_eq!(
            json,
            r#"{"kind":"recording","role":"failover","name":"vms.example","version":"0.1.0"}"#
        );
        let back = serde_json::from_str::<ServiceInfo>(&json).unwrap();
        assert_eq!(back, sent);
        assert_eq!(back.kind(), ServiceKind::Recording);
        assert_eq!(back.role(), Some(RecordingRole::Failover));
        assert_eq!(back.name(), &name());
        assert_eq!(back.version(), "0.1.0");
    }

    #[test]
    fn reading_json_applies_the_role_rule() {
        let bad = [
            r#"{"kind":"management","role":"active","name":"vms.example","version":"1"}"#,
            r#"{"kind":"recording","role":null,"name":"vms.example","version":"1"}"#,
            r#"{"kind":"recording","name":"vms.example","version":"1"}"#,
        ];
        for json in bad {
            assert!(serde_json::from_str::<ServiceInfo>(json).is_err(), "{json}");
        }
    }
}
