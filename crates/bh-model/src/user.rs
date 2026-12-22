//! The users of the product and the rules for their names and passwords.

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, shown};

const MAX_NAME_CHARS: usize = 64;
const MIN_PASSWORD_CHARS: usize = 10;
const MAX_PASSWORD_CHARS: usize = 256;

/// The id of a user, given out by the database: a number from 1 upwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "i64", into = "i64")]
pub struct UserId(i64);

impl UserId {
    pub fn new(id: i64) -> Result<Self, ModelError> {
        if id < 1 {
            return Err(ModelError::BadUserId {
                given: id.to_string(),
            });
        }
        Ok(Self(id))
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

impl TryFrom<i64> for UserId {
    type Error = ModelError;

    fn try_from(id: i64) -> Result<Self, Self::Error> {
        Self::new(id)
    }
}

impl From<UserId> for i64 {
    fn from(id: UserId) -> Self {
        id.0
    }
}

/// What a user may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UserRole {
    /// Everything.
    Administrator,
}

impl UserRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Administrator => "administrator",
        }
    }

    pub fn parse(text: &str) -> Result<Self, ModelError> {
        match text {
            "administrator" => Ok(Self::Administrator),
            _ => Err(ModelError::BadUserRole { given: shown(text) }),
        }
    }
}

/// A user as an interface shows it, without anything of the password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub name: String,
    pub role: UserRole,
}

/// The name has to be trimmed already: 1 to 64 characters, none of them a control character.
pub fn check_user_name(name: &str) -> Result<(), ModelError> {
    let good = !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(char::is_control);
    if good {
        Ok(())
    } else {
        Err(ModelError::BadUserName { given: shown(name) })
    }
}

/// Only the length counts, 10 to 256 characters: rules on kinds of characters lead to worse
/// passwords.
pub fn check_password(password: &str) -> Result<(), ModelError> {
    if (MIN_PASSWORD_CHARS..=MAX_PASSWORD_CHARS).contains(&password.chars().count()) {
        Ok(())
    } else {
        Err(ModelError::WeakPassword)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_goes_through_json() {
        let user = User {
            id: UserId::new(7).unwrap(),
            name: "Jörg".to_owned(),
            role: UserRole::Administrator,
        };
        let json = serde_json::to_string(&user).unwrap();
        assert_eq!(json, r#"{"id":7,"name":"Jörg","role":"administrator"}"#);
        assert_eq!(serde_json::from_str::<User>(&json).unwrap(), user);
    }

    #[test]
    fn an_id_is_positive() {
        for bad in [0, -1, i64::MIN] {
            assert!(UserId::new(bad).is_err(), "{bad}");
            assert!(serde_json::from_str::<UserId>(&bad.to_string()).is_err());
        }
        assert_eq!(UserId::new(i64::MAX).unwrap().get(), i64::MAX);
    }

    #[test]
    fn a_role_goes_through_its_text() {
        let role = UserRole::Administrator;
        assert_eq!(UserRole::parse(role.as_str()).unwrap(), role);
        for bad in ["", "Administrator", "viewer"] {
            assert!(UserRole::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_user_name_has_its_rule() {
        for good in ["a", "Jörg Müller", &"é".repeat(64)] {
            assert!(check_user_name(good).is_ok(), "{good}");
        }
        for bad in ["", " ", " a", "a ", "a\nb", "a\0", &"é".repeat(65)] {
            assert!(check_user_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_password_has_its_length() {
        for (length, good) in [
            (0, false),
            (9, false),
            (10, true),
            (256, true),
            (257, false),
        ] {
            assert_eq!(
                check_password(&"é".repeat(length)).is_ok(),
                good,
                "{length}"
            );
        }
    }
}
