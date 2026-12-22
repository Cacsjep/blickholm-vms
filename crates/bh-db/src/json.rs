//! Things travel to and from Postgres as JSON in the form `bh-model` gives them, so a statement
//! can take a device with everything below it, and reading applies the rules of the model.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::DbError;

pub(crate) fn write<T: Serialize>(value: &T) -> Result<String, DbError> {
    serde_json::to_string(value).map_err(|error| DbError::Other {
        said: error.to_string(),
    })
}

/// `entry` says what it is, such as `the device`. The id is taken from the JSON for the error.
pub(crate) fn read<T: DeserializeOwned>(entry: &str, json: &str) -> Result<T, DbError> {
    serde_json::from_str(json).map_err(|error| {
        let id = serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .and_then(|value| Some(value.get("id")?.as_str()?.to_owned()));
        DbError::bad_value(entry, &id.unwrap_or_default(), &format!("{error}."))
    })
}

#[cfg(test)]
mod tests {
    use bh_model::rule::Rule;

    use super::*;

    #[test]
    fn a_value_the_model_refuses_is_an_error_that_names_the_row() {
        let error = read::<Rule>("the rule", r#"{"id":"7"}"#).unwrap_err();
        assert!(matches!(error, DbError::BadValue { .. }), "{error}");
        assert!(error.to_string().contains("the rule \"7\""), "{error}");
    }
}
