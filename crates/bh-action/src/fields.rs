//! The names of the fields a type reads. Without them an input that the constant describes and
//! the handler does not know would be dropped in silence.

use serde::de::value::Error;
use serde::de::{DeserializeOwned, Deserializer, Error as _, Visitor};
use serde::forward_to_deserialize_any;

type Names = &'static [&'static str];

/// Nothing for a type that is not a plain struct with named fields.
pub(crate) fn names_of<I: DeserializeOwned>() -> Option<Names> {
    let mut found = None;
    // It always ends in an error: the type is asked what it wants and is given nothing.
    let _: Result<I, Error> = serde::Deserialize::deserialize(Ask(&mut found));
    found
}

struct Ask<'a>(&'a mut Option<Names>);

impl<'de> Deserializer<'de> for Ask<'_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
        Err(Error::custom("not a struct"))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: Names,
        _: V,
    ) -> Result<V::Value, Error> {
        *self.0 = Some(fields);
        Err(Error::custom("only the names were asked for"))
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        option unit unit_struct newtype_struct seq tuple tuple_struct map enum identifier
        ignored_any
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Two {
        one: String,
        #[serde(rename = "zwei")]
        two: Option<i64>,
    }

    #[test]
    fn a_struct_says_its_names_as_they_are_read() {
        assert_eq!(names_of::<Two>(), Some(["one", "zwei"].as_slice()));
    }

    #[test]
    fn what_is_no_struct_has_no_names() {
        assert_eq!(names_of::<()>(), None);
        assert_eq!(names_of::<String>(), None);
        assert_eq!(names_of::<BTreeMap<String, String>>(), None);
    }
}
