//! Versioned wire objects validated against embedded local schemas and domain rules.
use crate::{Error, Result};
use chrono::{DateTime, FixedOffset, SecondsFormat, Timelike, Utc};
use misfit::Misfit;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;
use std::{collections::BTreeMap, sync::LazyLock};

pub mod agents;
pub mod app_settings;
pub mod archive_check;
pub mod captions;
pub mod chosen;
pub mod cleanup;
pub mod common;
pub mod computers;
pub mod discovery;
pub mod gallery;
pub mod jobs;
mod json;
pub mod logs;
pub mod maintenance;
pub mod media;
pub mod misfit;
pub mod pace;
pub mod phones;
pub mod records_check;
mod rules;
pub mod updates;
pub mod web;

pub use json::decode as decode_json_value;

pub const MAX_JSON_BYTES: usize = 1_048_576;
pub fn empty_object() -> Value {
    serde_json::json!({})
}

/// Aware, microsecond-precision protocol instant, preserving its explicit offset.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp(DateTime<FixedOffset>);
impl Timestamp {
    pub fn parse(value: &str) -> Result<Self> {
        let parsed = DateTime::parse_from_rfc3339(value)
            .map_err(|_| Error::invalid("Timestamp must be an aware ISO8601 value."))?;
        let micros = parsed.nanosecond() / 1000 * 1000;
        Ok(Self(parsed.with_nanosecond(micros).ok_or_else(|| {
            Error::invalid("Timestamp precision is invalid.")
        })?))
    }
    pub fn utc(&self) -> DateTime<Utc> {
        self.0.with_timezone(&Utc)
    }
}
impl std::fmt::Display for Timestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let format = if self.0.nanosecond() == 0 {
            SecondsFormat::Secs
        } else {
            SecondsFormat::Micros
        };
        f.write_str(&self.0.to_rfc3339_opts(format, true))
    }
}
impl From<DateTime<Utc>> for Timestamp {
    fn from(value: DateTime<Utc>) -> Self {
        Self(value.fixed_offset())
    }
}
impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}
impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(|_| serde::de::Error::custom("Invalid aware timestamp."))
    }
}

static SCHEMAS: LazyLock<Result<BTreeMap<String, Value>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../contracts/server-api-v1.json"))
        .map_err(|_| Error::internal("Embedded wire schema is invalid."))
});
static VALIDATORS: LazyLock<Result<BTreeMap<String, jsonschema::Validator>>> =
    LazyLock::new(|| {
        SCHEMAS
            .as_ref()
            .map_err(Clone::clone)?
            .iter()
            .map(|(name, rule)| {
                jsonschema::options()
                    .should_validate_formats(true)
                    .build(rule)
                    .map(|validator| (name.clone(), validator))
                    .map_err(|_| Error::internal("Embedded wire schema could not be compiled."))
            })
            .collect()
    });

fn schema(name: &str) -> Result<&'static Value> {
    SCHEMAS
        .as_ref()
        .map_err(Clone::clone)?
        .get(name)
        .ok_or_else(|| Error::internal("Wire schema identity is unavailable."))
}

/// Normalize declared text fields without changing arbitrary evidence dictionaries.
fn normalize_typed_strings(name: &str, value: &mut Value) -> Result<()> {
    fn visit(owner: &str, rule: &Value, root: &Value, value: &mut Value) {
        if let Some(reference) = rule["$ref"].as_str() {
            if let Some(target) = reference.strip_prefix("#/$defs/")
                && let Some(rule) = root.get("$defs").and_then(|v| v.get(target))
            {
                visit(target, rule, root, value);
            }
            return;
        }
        if let Some(variants) = rule["anyOf"].as_array() {
            for variant in variants {
                if (value.is_string() && variant["type"] == "string")
                    || (value.is_object() && variant["type"] == "object")
                    || variant.get("$ref").is_some()
                {
                    visit(owner, variant, root, value);
                    break;
                }
            }
            return;
        }
        if rule["type"] == "string"
            && rule.get("enum").is_none()
            && rule.get("const").is_none()
            && rule.get("format").is_none()
        {
            if let Some(text) = value.as_str() {
                *value = Value::String(
                    text.trim_matches(|c: char| {
                        c.is_whitespace() || ('\u{001c}'..='\u{001f}').contains(&c)
                    })
                    .to_owned(),
                );
            }
            return;
        }
        if let Some(properties) = rule["properties"].as_object() {
            if let Some(object) = value.as_object_mut() {
                for (key, child) in object {
                    // These before-validators reject noncanonical spelling itself.
                    if (owner == "AgentProfilesQuery" && key == "search")
                        || (owner == "AgentProfileChoice"
                            && matches!(key.as_str(), "username" | "folder"))
                        || (owner == "ObservedSlide" && key == "stable_key")
                    {
                        continue;
                    }
                    if let Some(rule) = properties.get(key) {
                        visit(owner, rule, root, child);
                    }
                }
            }
        } else if let Some(items) = rule.get("items")
            && let Some(values) = value.as_array_mut()
        {
            for child in values {
                visit(owner, items, root, child);
            }
        }
    }
    let rule = schema(name)?;
    visit(name, rule, rule, value);
    Ok(())
}
/// What the server says to an app. The rest are bodies that an app sends.
pub fn is_answer(name: &str) -> bool {
    name.ends_with("Response") || matches!(name, "PaceAnswer" | "ConnectionReply")
}
/// A newer server says more than this app knows. The app leaves out what it has no name for, so
/// a server may add a field to an answer without a word to the apps before it. A request is not
/// treated so: what the server does not know, it must not accept in silence.
fn leave_out_unknown(rule: &Value, value: &mut Value) {
    fn visit(rule: &Value, root: &Value, value: &mut Value) {
        if let Some(name) = rule["$ref"]
            .as_str()
            .and_then(|name| name.strip_prefix("#/$defs/"))
        {
            return visit(&root["$defs"][name], root, value);
        }
        // An object or nothing. No answer has two kinds of objects in one place.
        for variant in rule["anyOf"].as_array().into_iter().flatten() {
            visit(variant, root, value);
        }
        match value {
            Value::Object(object) => {
                if let Some(known) = rule["properties"].as_object() {
                    if rule["additionalProperties"] == false {
                        object.retain(|key, _| known.contains_key(key));
                    }
                    for (key, child) in object {
                        if let Some(rule) = known.get(key) {
                            visit(rule, root, child);
                        }
                    }
                }
            }
            Value::Array(values) => {
                if let Some(items) = rule.get("items") {
                    for child in values {
                        visit(items, root, child);
                    }
                }
            }
            _ => {}
        }
    }
    visit(rule, rule, value);
}
pub use schemars::JsonSchema;
/// An answer that has no [`Validate`]. An app reads each of them here, for the same reason.
pub fn read_answer<T: DeserializeOwned + JsonSchema>(mut value: Value) -> Result<T> {
    let rule = schemars::schema_for!(T).to_value();
    leave_out_unknown(&rule, &mut value);
    T::deserialize(&value).map_err(|_| {
        let place = match jsonschema::options().build(&rule) {
            Ok(validator) => Misfit::of_shape(&T::schema_name(), &rule, &validator, &value),
            Err(_) => T::schema_name().into_owned(),
        };
        Error::invalid("The answer cannot be read.").at_misfit(place, true)
    })
}
fn normalize_domain(name: &str, value: &mut Value) -> Result<()> {
    match name {
        "JobFailRequest" => {
            if let Some(message) = value["error_message"].as_str() {
                value["error_message"] = Value::String(crate::security::redact_diagnostic(message));
            }
        }
        "AssetPreflightRequest" => {
            let descriptor: crate::media::AssetDescriptor =
                serde_json::from_value(value["descriptor"].clone())
                    .map_err(|_| Error::invalid("Invalid processing descriptor."))?;
            value["descriptor"] = serde_json::to_value(descriptor.normalized()?)
                .map_err(|_| Error::internal("Processing descriptor could not be encoded."))?;
            let identity: crate::media::ByteIdentity =
                serde_json::from_value(value["byte_identity"].clone())
                    .map_err(|_| Error::invalid("Invalid processing identity."))?;
            identity.validate()?;
            value["byte_identity"] = serde_json::to_value(identity)
                .map_err(|_| Error::internal("Processing identity could not be encoded."))?;
        }
        "AssetAnalysisRequest" => {
            let report: crate::media::ProcessingReport =
                serde_json::from_value(value["report"].clone())
                    .map_err(|_| Error::invalid("Invalid processing report."))?;
            report.validate()?;
            value["report"] = serde_json::to_value(report)
                .map_err(|_| Error::internal("Processing report could not be encoded."))?;
        }
        _ => {}
    }
    Ok(())
}

pub trait Validate: Serialize + DeserializeOwned + Sized {
    const NAME: &'static str;
    fn decode_json(bytes: &[u8]) -> Result<Self> {
        Self::decode(json::decode(bytes)?)
    }
    fn decode(mut value: Value) -> Result<Self> {
        if is_answer(Self::NAME) {
            leave_out_unknown(schema(Self::NAME)?, &mut value);
        }
        normalize_typed_strings(Self::NAME, &mut value)?;
        validate_shape(Self::NAME, &value)?;
        normalize_domain(Self::NAME, &mut value)?;
        let parsed: Self = serde_json::from_value(value).map_err(|_| {
            Error::invalid("Request validation failed.")
                .at_misfit(format!("{}:unread", Self::NAME), is_answer(Self::NAME))
        })?;
        parsed.validate()?;
        Ok(parsed)
    }
    fn validate(&self) -> Result<()> {
        let value =
            serde_json::to_value(self).map_err(|_| Error::invalid("Request validation failed."))?;
        validate_shape(Self::NAME, &value)?;
        rules::check(Self::NAME, &value).map_err(|error| match error.misfit() {
            Some(_) => error,
            None => error.at_misfit(Misfit::together(Self::NAME), is_answer(Self::NAME)),
        })
    }
}

fn validate_shape(name: &str, value: &Value) -> Result<()> {
    if crate::canonical::to_string(value)?.len() > MAX_JSON_BYTES {
        return Err(
            Error::invalid("JSON document exceeds the protocol size limit.")
                .at_misfit(format!("{name}:size"), is_answer(name)),
        );
    }
    let validators = VALIDATORS.as_ref().map_err(Clone::clone)?;
    let validator = validators
        .get(name)
        .ok_or_else(|| Error::internal("Wire contract identity is unavailable."))?;
    if !validator.is_valid(value) {
        let place = Misfit::of_shape(name, schema(name)?, validator, value);
        return Err(Error::invalid("Request validation failed.").at_misfit(place, is_answer(name)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timestamp_canonical_precision() {
        assert_eq!(
            Timestamp::parse("2026-01-01T00:00:00.123Z")
                .expect("valid")
                .to_string(),
            "2026-01-01T00:00:00.123000Z"
        );
        assert!(Timestamp::parse("2026-01-01T00:00:00").is_err());
    }
    #[test]
    fn omitted_objects_have_contract_defaults() {
        let value = serde_json::json!({"run_id":"11111111-1111-4111-8111-111111111111","lease_token":"01234567890123456789012345678901","fence_generation":1});
        let request: jobs::JobHeartbeatRequest = serde_json::from_value(value).expect("shape");
        assert_eq!(request.progress, serde_json::json!({}));
    }
}
