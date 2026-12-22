//! How each part of a service is, for the person in front of it: well, busy with something, or
//! failed and why.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock};

use bh_model::error::ApiError;
use serde::{Deserialize, Serialize};

use crate::clock;

/// What a part does right now. Like an [`ApiError`] it has a code, the values that belong to it
/// and the English sentence, so that it can be shown in the language of the reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub code: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
    pub sentence: String,
}

impl Activity {
    /// For example `("database.connecting", "Connecting to the database.")`.
    pub fn new(code: &str, sentence: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            values: BTreeMap::new(),
            sentence: sentence.into(),
        }
    }

    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.values.insert(name.to_owned(), value.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PartState {
    Ok,
    Working { what: Activity },
    Failed { why: ApiError },
}

impl PartState {
    /// Whether this is the same news as `other`. The sentence of a retry may differ in a detail.
    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Ok, Self::Ok) => true,
            (Self::Working { what: one }, Self::Working { what: other }) => one.code == other.code,
            (Self::Failed { why: one }, Self::Failed { why: other }) => one.code == other.code,
            _ => false,
        }
    }
}

/// One part of a service, as the status route shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    /// Since when it is like this, in seconds since 1970.
    pub since: u64,
    #[serde(flatten)]
    pub state: PartState,
}

/// The parts of a service by name. Clones are the same registry.
///
/// A change is logged here, once for each code, so whoever tries again and again can report every
/// attempt without filling the log.
#[derive(Clone, Default)]
pub struct Health {
    parts: Arc<RwLock<BTreeMap<&'static str, (u64, PartState)>>>,
}

impl Health {
    pub fn ok(&self, name: &'static str) {
        self.set(name, PartState::Ok, clock::now());
    }

    pub fn working(&self, name: &'static str, what: Activity) {
        self.set(name, PartState::Working { what }, clock::now());
    }

    pub fn failed(&self, name: &'static str, why: ApiError) {
        self.set(name, PartState::Failed { why }, clock::now());
    }

    /// For a part the service no longer has, such as a management server it was taken from.
    pub fn remove(&self, name: &'static str) {
        self.parts
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(name);
    }

    /// Every part, sorted by name.
    pub fn parts(&self) -> Vec<Part> {
        self.parts
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(name, (since, state))| Part {
                name: (*name).to_owned(),
                since: *since,
                state: state.clone(),
            })
            .collect()
    }

    fn set(&self, name: &'static str, state: PartState, now: u64) {
        let line = {
            let mut parts = self.parts.write().unwrap_or_else(PoisonError::into_inner);
            let before = parts.get(name);
            let same_since = before
                .filter(|(_, old)| old.is_like(&state))
                .map(|(since, _)| *since);
            // The first "well" of a part is no news.
            let is_news = same_since.is_none() && (before.is_some() || state != PartState::Ok);
            let line = is_news.then(|| state.clone());
            parts.insert(name, (same_since.unwrap_or(now), state));
            line
        };
        match line {
            Some(PartState::Ok) => bh_log::info!("{name}: in order."),
            Some(PartState::Working { what }) => bh_log::info!("{name}: {}", what.sentence),
            Some(PartState::Failed { why }) => bh_log::warn!("{name}: {}", why.error),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(code: &str, sentence: &str) -> PartState {
        PartState::Failed {
            why: ApiError::new(code, sentence),
        }
    }

    #[test]
    fn a_repeated_state_keeps_its_beginning_and_takes_the_new_text() {
        let health = Health::default();
        health.set("database", failed("a.b", "First."), 10);
        health.set("database", failed("a.b", "Second."), 20);
        let parts = health.parts();
        assert_eq!((parts.len(), parts[0].since), (1, 10));
        assert_eq!(parts[0].state, failed("a.b", "Second."));

        health.set("database", failed("a.c", "Other."), 30);
        assert_eq!(health.parts()[0].since, 30);
        health.set("database", PartState::Ok, 40);
        health.set("database", PartState::Ok, 50);
        assert_eq!(health.parts()[0].since, 40);
    }

    #[test]
    fn clones_share_the_parts_and_a_part_can_go() {
        let health = Health::default();
        health.clone().ok("management");
        health.ok("database");
        let names = || -> Vec<String> { health.parts().into_iter().map(|p| p.name).collect() };
        assert_eq!(names(), ["database", "management"]);
        health.remove("database");
        assert_eq!(names(), ["management"]);
    }

    #[test]
    fn a_part_goes_through_json() {
        let part = |state| Part {
            name: "database".to_owned(),
            since: 7,
            state,
        };
        let what = Activity::new("database.connecting", "Connecting.").with("host", "vms.example");
        for (state, json) in [
            (
                PartState::Ok,
                r#"{"name":"database","since":7,"state":"ok"}"#,
            ),
            (
                PartState::Working { what },
                r#"{"name":"database","since":7,"state":"working","what":{"code":"database.connecting","values":{"host":"vms.example"},"sentence":"Connecting."}}"#,
            ),
            (
                failed("a.b", "No."),
                r#"{"name":"database","since":7,"state":"failed","why":{"code":"a.b","error":"No."}}"#,
            ),
        ] {
            let part = part(state);
            assert_eq!(serde_json::to_string(&part).unwrap(), json);
            assert_eq!(serde_json::from_str::<Part>(json).unwrap(), part);
        }
    }
}
