//! What a request for an action carries, before it is checked.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::id::SiteId;

/// The body of a request. An unknown field is refused, so nobody believes that it was heard. It
/// has no `Debug`, because a secret may be among the inputs.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub targets: Option<Targets>,
    #[serde(default)]
    pub with: Inputs,
    /// Change nothing and answer what would happen. `try` is a word of Rust.
    #[serde(default, rename = "try")]
    pub try_first: bool,
}

/// The inputs by their names.
pub type Inputs = BTreeMap<String, Value>;

/// `{"ids":["...","..."]}` or `{"where":{...}}`. The same id may be in the list twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Targets {
    Ids(Vec<String>),
    Where(Selection),
}

/// All conditions that are set have to hold.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<SiteId>,
}

impl Selection {
    /// Without a condition it would mean everything, which nobody should ask for by leaving
    /// something out.
    pub fn is_empty(&self) -> bool {
        let Self { site } = self;
        site.is_none()
    }
}

/// Any value of JSON. The order of the variants counts: the first one that fits is taken, so a whole number is never a decimal.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Null,
    YesNo(bool),
    Whole(i64),
    Decimal(f64),
    Text(String),
    List(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

/// Says only what kind of value it is, because it may be a secret.
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Null => "Null",
            Self::YesNo(_) => "YesNo(..)",
            Self::Whole(_) => "Whole(..)",
            Self::Decimal(_) => "Decimal(..)",
            Self::Text(_) => "Text(..)",
            Self::List(_) => "List(..)",
            Self::Object(_) => "Object(..)",
        })
    }
}
