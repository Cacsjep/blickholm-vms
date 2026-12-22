//! Keeps the secrets of a request out of the audit log and out of errors, also when a handler was
//! careless.

use bh_model::action::{Action, Inputs, Type, Value};
use bh_model::error::ApiError;
use serde_json::Value as Json;

const HIDDEN: &str = "***";

/// The secret texts of one request. It has no `Debug`.
pub(crate) struct Secrets(Vec<String>);

impl Secrets {
    pub fn of(action: &Action, with: &Inputs) -> Self {
        let mut found = Vec::new();
        for input in action.inputs {
            if let Some(value) = with.get(input.name) {
                collect(&input.takes, value, &mut found);
            }
        }
        // The longest first: one secret can be a part of another.
        found.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        Self(found)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The value with every secret in its texts covered. A very short secret covers more than
    /// itself, which is the harmless side to be wrong on.
    pub fn hide(&self, value: Json) -> Json {
        if self.is_empty() {
            return value;
        }
        match value {
            Json::String(text) => Json::String(self.cover(text)),
            Json::Array(items) => items.into_iter().map(|item| self.hide(item)).collect(),
            Json::Object(fields) => fields
                .into_iter()
                .map(|(name, field)| (name, self.hide(field)))
                .collect(),
            other => other,
        }
    }

    /// The same for the sentence and the values of an error.
    pub fn hide_in_error(&self, mut error: ApiError) -> ApiError {
        error.error = self.cover(error.error);
        for value in error.values.values_mut() {
            *value = self.cover(std::mem::take(value));
        }
        error
    }

    fn cover(&self, text: String) -> String {
        self.0
            .iter()
            .fold(text, |text, secret| text.replace(secret, HIDDEN))
    }
}

fn collect(takes: &Type, value: &Value, found: &mut Vec<String>) {
    match (takes, value) {
        (Type::Secret { .. }, Value::Text(text)) if !text.is_empty() => found.push(text.clone()),
        (Type::List { of, .. }, Value::List(items)) => {
            for item in items {
                collect(of, item, found);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn secrets_are_covered_wherever_they_stand() {
        let secrets = Secrets(vec!["abcd".to_owned(), "abc".to_owned()]);
        let hidden = secrets.hide(json!({"a": ["abcd", 7, null], "b": {"c": "x abc y"}}));
        assert_eq!(
            hidden,
            json!({"a": ["***", 7, null], "b": {"c": "x *** y"}})
        );
    }

    #[test]
    fn a_secret_in_a_list_is_found_and_an_empty_one_is_not() {
        let takes = Type::List {
            of: &Type::Secret { longest: 9 },
            most: 9,
        };
        let value = Value::List(vec![
            Value::Text(String::new()),
            Value::Text("abc".to_owned()),
        ]);
        let mut found = Vec::new();
        collect(&takes, &value, &mut found);
        assert_eq!(found, ["abc"]);
    }
}
