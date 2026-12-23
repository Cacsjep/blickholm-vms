//! Ids given out by the database. Every id is a random UUID, so that two sites which are joined
//! later never hold the same one.

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, shown};

/// The kinds of things that have an id. An action names its targets by them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Site,
    Server,
    User,
    Group,
    Role,
    Grant,
    Storage,
    Device,
    Sensor,
    Stream,
    Rule,
    /// An access key of a program.
    Key,
    /// What a program asked for and a person has to confirm.
    Plan,
}

impl Kind {
    pub const ALL: [Self; 13] = [
        Self::Site,
        Self::Server,
        Self::User,
        Self::Group,
        Self::Role,
        Self::Grant,
        Self::Storage,
        Self::Device,
        Self::Sensor,
        Self::Stream,
        Self::Rule,
        Self::Key,
        Self::Plan,
    ];

    pub fn from_text(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Site => "site",
            Self::Server => "server",
            Self::User => "user",
            Self::Group => "group",
            Self::Role => "role",
            Self::Grant => "grant",
            Self::Storage => "storage",
            Self::Device => "device",
            Self::Sensor => "sensor",
            Self::Stream => "stream",
            Self::Rule => "rule",
            Self::Key => "key",
            Self::Plan => "plan",
        }
    }
}

/// Whether this is a UUID in its hyphenated text form, in either case.
pub(crate) fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.chars().enumerate().all(|(at, c)| match at {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

macro_rules! uuid_ids {
    ($($(#[$doc:meta])* $name:ident is $kind:ident;)+) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn parse(text: &str) -> Result<Self, ModelError> {
                if !is_uuid(text) {
                    return Err(ModelError::BadId {
                        kind: Kind::$kind,
                        given: shown(text),
                    });
                }
                Ok(Self(text.to_ascii_lowercase()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = ModelError;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                Self::parse(&text)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0
            }
        }
    )+};
}

uuid_ids! {
    /// The id of a site: a UUID in its hyphenated text form, kept in lower case, as every id here.
    SiteId is Site;
    /// The id of a server.
    ServerId is Server;
    /// The id of a user.
    UserId is User;
    /// The id of a user group.
    GroupId is Group;
    /// The id of a role.
    RoleId is Role;
    /// The id of a grant.
    GrantId is Grant;
    /// The id of a storage.
    StorageId is Storage;
    /// The id of a device.
    DeviceId is Device;
    /// The id of a sensor, which the page calls a camera.
    SensorId is Sensor;
    /// The id of a stream.
    StreamId is Stream;
    /// The id of a rule.
    RuleId is Rule;
    /// The id of an access key.
    KeyId is Key;
    /// The id of a plan.
    PlanId is Plan;
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOWER: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    #[test]
    fn accepts_both_cases_and_stores_lower_case() {
        let id = ServerId::parse(&LOWER.to_ascii_uppercase()).unwrap();
        assert_eq!(id.as_str(), LOWER);
        assert_eq!(id, ServerId::parse(LOWER).unwrap());
    }

    #[test]
    fn refuses_everything_that_is_not_the_hyphenated_form() {
        let bad = [
            "",
            "0f8fad5bd9cb469fa16570867728950e",
            "{0f8fad5b-d9cb-469f-a165-70867728950e}",
            "0f8fad5b-d9cb-469f-a165-70867728950",
            "0f8fad5b-d9cb-469f-a165-70867728950ee",
            "0f8fad5b-d9cb-469f-a165-70867728950g",
            "0f8fad5bd-9cb-469f-a165-70867728950e",
            "0f8fad5b-d9cb-469f-a165-7086772895é",
            " 0f8fad5b-d9cb-469f-a165-70867728950",
        ];
        for text in bad {
            assert!(ServerId::parse(text).is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn a_refused_id_says_which_kind_it_should_have_been() {
        let kind_of = |broken: ModelError| match broken {
            ModelError::BadId { kind, .. } => Some(kind),
            _ => None,
        };
        let found = [
            SiteId::parse("7").map_err(kind_of).err(),
            ServerId::parse("7").map_err(kind_of).err(),
            UserId::parse("7").map_err(kind_of).err(),
            GroupId::parse("7").map_err(kind_of).err(),
            RoleId::parse("7").map_err(kind_of).err(),
            GrantId::parse("7").map_err(kind_of).err(),
            StorageId::parse("7").map_err(kind_of).err(),
            DeviceId::parse("7").map_err(kind_of).err(),
            SensorId::parse("7").map_err(kind_of).err(),
            StreamId::parse("7").map_err(kind_of).err(),
            RuleId::parse("7").map_err(kind_of).err(),
            KeyId::parse("7").map_err(kind_of).err(),
            PlanId::parse("7").map_err(kind_of).err(),
        ];
        assert_eq!(found, Kind::ALL.map(|kind| Some(Some(kind))));
    }

    #[test]
    fn a_kind_is_written_as_its_text() {
        for kind in Kind::ALL {
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!("\"{}\"", kind.as_str()));
            assert_eq!(Kind::from_text(kind.as_str()), Some(kind));
        }
    }

    #[test]
    fn goes_through_json_as_a_plain_string() {
        let id = ServerId::parse(LOWER).unwrap();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{LOWER}\""));
        assert_eq!(serde_json::from_str::<ServerId>(&json).unwrap(), id);
    }

    #[test]
    fn reading_json_applies_the_rule() {
        assert!(serde_json::from_str::<ServerId>("\"server-1\"").is_err());
        let upper = format!("\"{}\"", LOWER.to_ascii_uppercase());
        let id = serde_json::from_str::<ServerId>(&upper).unwrap();
        assert_eq!(id.as_str(), LOWER);
    }
}
