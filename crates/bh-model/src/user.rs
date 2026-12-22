//! The users of the product and the rules for their names and passwords.

use serde::{Deserialize, Serialize};

use crate::error::{ModelError, shown};
use crate::id::UserId;
use crate::name::is_name;

const MIN_PASSWORD_CHARS: usize = 10;
const MAX_PASSWORD_CHARS: usize = 256;

/// A user as an interface shows it, without anything of the password. What they may do comes from
/// their groups ([`crate::access`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub name: String,
}

/// The name has to be trimmed already: 1 to 64 characters, none of them a control character.
pub fn check_user_name(name: &str) -> Result<(), ModelError> {
    if is_name(name) {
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
            id: UserId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap(),
            name: "Jörg".to_owned(),
        };
        let json = serde_json::to_string(&user).unwrap();
        assert_eq!(
            json,
            r#"{"id":"0f8fad5b-d9cb-469f-a165-70867728950e","name":"Jörg"}"#
        );
        assert_eq!(serde_json::from_str::<User>(&json).unwrap(), user);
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
