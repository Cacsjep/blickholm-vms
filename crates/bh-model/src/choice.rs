//! A choice a person may leave to the system.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A choice nobody made is kept as `Automatic` and not as what the system picked, so it follows
/// when things change. In JSON automatic is `null`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Choice<T> {
    #[default]
    Automatic,
    This(T),
}

impl<T: Serialize> Serialize for Choice<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Automatic => serializer.serialize_none(),
            Self::This(value) => serializer.serialize_some(value),
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Choice<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let given = Option::<T>::deserialize(deserializer)?;
        Ok(given.map_or(Self::Automatic, Self::This))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_is_null() {
        for (choice, json) in [(Choice::Automatic, "null"), (Choice::This(7), "7")] {
            assert_eq!(serde_json::to_string(&choice).unwrap(), json);
            assert_eq!(serde_json::from_str::<Choice<u8>>(json).unwrap(), choice);
        }
    }
}
