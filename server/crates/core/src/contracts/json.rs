//! Reject ambiguous object keys before constructing a normal protocol value.
use crate::{Error, Result};
use serde::{
    Deserialize, Deserializer,
    de::{Error as _, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::{collections::BTreeSet, fmt};

struct UniqueKeys;
impl<'de> Deserialize<'de> for UniqueKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        deserializer.deserialize_any(UniqueKeysVisitor)
    }
}
struct UniqueKeysVisitor;
impl<'de> Visitor<'de> for UniqueKeysVisitor {
    type Value = UniqueKeys;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("JSON without duplicate object keys")
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> std::result::Result<UniqueKeys, E> {
        Ok(UniqueKeys)
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> std::result::Result<UniqueKeys, E> {
        Ok(UniqueKeys)
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> std::result::Result<UniqueKeys, E> {
        Ok(UniqueKeys)
    }
    fn visit_f64<E: serde::de::Error>(self, value: f64) -> std::result::Result<UniqueKeys, E> {
        if value.is_finite() {
            Ok(UniqueKeys)
        } else {
            Err(E::custom("Nonfinite JSON number"))
        }
    }
    fn visit_str<E: serde::de::Error>(self, _: &str) -> std::result::Result<UniqueKeys, E> {
        Ok(UniqueKeys)
    }
    fn visit_string<E: serde::de::Error>(self, _: String) -> std::result::Result<UniqueKeys, E> {
        Ok(UniqueKeys)
    }
    fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<UniqueKeys, E> {
        Ok(UniqueKeys)
    }
    fn visit_seq<A: SeqAccess<'de>>(
        self,
        mut sequence: A,
    ) -> std::result::Result<UniqueKeys, A::Error> {
        while sequence.next_element::<UniqueKeys>()?.is_some() {}
        Ok(UniqueKeys)
    }
    fn visit_map<A: MapAccess<'de>>(
        self,
        mut object: A,
    ) -> std::result::Result<UniqueKeys, A::Error> {
        let mut keys = BTreeSet::new();
        while let Some(key) = object.next_key::<String>()? {
            if !keys.insert(key) {
                return Err(A::Error::custom("Duplicate JSON object key"));
            }
            object.next_value::<UniqueKeys>()?;
        }
        Ok(UniqueKeys)
    }
}

pub fn decode(bytes: &[u8]) -> Result<Value> {
    let invalid = || Error::invalid("Request validation failed.");
    if bytes.is_empty() || bytes.len() > super::MAX_JSON_BYTES {
        return Err(invalid());
    }
    // Validate first so Value cannot collapse duplicates. Keeping its ordinary
    // decoder preserves the established arbitrary-precision number semantics.
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    UniqueKeys::deserialize(&mut decoder).map_err(|_| invalid())?;
    decoder.end().map_err(|_| invalid())?;
    serde_json::from_slice(bytes).map_err(|_| invalid())
}
