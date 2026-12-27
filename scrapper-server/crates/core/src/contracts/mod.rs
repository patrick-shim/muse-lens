//! Versioned wire objects validated against embedded local schemas and domain rules.
use crate::{Error, Result};
use chrono::{DateTime, FixedOffset, SecondsFormat, Timelike, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

pub mod agents;
pub mod common;
pub mod discovery;
pub mod jobs;
mod json;
pub mod media;
pub mod pace;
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
    pub fn as_datetime(&self) -> &DateTime<FixedOffset> {
        &self.0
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
        normalize_typed_strings(Self::NAME, &mut value)?;
        validate_shape(Self::NAME, &value)?;
        normalize_domain(Self::NAME, &mut value)?;
        let parsed: Self = serde_json::from_value(value)
            .map_err(|_| Error::invalid("Request validation failed."))?;
        parsed.validate()?;
        Ok(parsed)
    }
    fn validate(&self) -> Result<()> {
        let value =
            serde_json::to_value(self).map_err(|_| Error::invalid("Request validation failed."))?;
        validate_shape(Self::NAME, &value)?;
        semantic(Self::NAME, &value)
    }
}

fn validate_shape(name: &str, value: &Value) -> Result<()> {
    if crate::canonical::to_string(value)?.len() > MAX_JSON_BYTES {
        return Err(Error::invalid(
            "JSON document exceeds the protocol size limit.",
        ));
    }
    let validators = VALIDATORS.as_ref().map_err(Clone::clone)?;
    let validator = validators
        .get(name)
        .ok_or_else(|| Error::internal("Wire contract identity is unavailable."))?;
    if !validator.is_valid(value) {
        return Err(Error::invalid("Request validation failed."));
    }
    Ok(())
}

fn distinct(values: &[Value], field: &str) -> bool {
    let mut seen = BTreeSet::new();
    values
        .iter()
        .all(|value| seen.insert(value[field].to_string()))
}
fn semantic(name: &str, value: &Value) -> Result<()> {
    let bad = || Error::invalid("Request fields contradict their contract.");
    for field in ["capabilities", "progress", "summary", "payload"] {
        if let Some(object) = value.get(field) {
            crate::security::reject_sensitive_json(object)?;
        }
    }
    match name {
        "CaptionClaimRequest" | "CaptionCompleteRequest" => {
            for (key, max) in [("caption", 4096), ("model", 128), ("prompt_revision", 80)] {
                if value[key].as_str().is_some_and(|s| {
                    s.len() > max || s.trim() != s || s.chars().any(char::is_control)
                }) {
                    return Err(bad());
                }
            }
        }
        "EnrollmentRequest" => {
            let name = value["name"].as_str().ok_or_else(bad)?;
            if !name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._ -".contains(&c))
            {
                return Err(bad());
            }
            if value["os_name"] != "macos"
                && (value["capabilities"]["browser"] == "webkit"
                    || value["capabilities"]["browsers"]
                        .as_array()
                        .is_some_and(|v| v.contains(&Value::String("webkit".into()))))
            {
                return Err(bad());
            }
            if crate::canonical::to_string(&value["capabilities"])?.len() > 32768 {
                return Err(bad());
            }
        }
        "AgentHeartbeatRequest" | "ClaimRequest" => {
            if crate::canonical::to_string(&value["capabilities"])?.len() > 32768 {
                return Err(bad());
            }
        }
        "ClaimResponse" => {
            if let Some(checkpoint) = value.get("resume_discovery") {
                let full = checkpoint["mode"] == "full_rescan";
                let passes = checkpoint["passes"].as_array().ok_or_else(bad)?;
                if full != (value["job_type"] == "scan")
                    || (checkpoint["mode"] != "head" && checkpoint["reached_end"] != true)
                    || passes
                        .iter()
                        .any(|pass| pass["reload_id"].is_null() == full)
                    || (!full && passes.iter().any(|pass| pass["pass_number"] != 1))
                    || (full && passes.len() == 1 && passes[0]["pass_number"] != 2)
                    || (passes.len() == 2
                        && (passes[0]["pass_number"] != 1
                            || passes[1]["pass_number"] != 2
                            || passes[0]["reload_id"] == passes[1]["reload_id"]))
                {
                    return Err(bad());
                }
            }
        }
        "AgentProfilesQuery" => {
            let search = value["search"].as_str().ok_or_else(bad)?;
            if search.len() > 30
                || !search
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._".contains(&c))
            {
                return Err(bad());
            }
        }
        "JobHeartbeatRequest" => {
            if crate::canonical::to_string(&value["progress"])?.len() > 32768 {
                return Err(bad());
            }
        }
        "JobCompleteRequest" => {
            if crate::canonical::to_string(&value["summary"])?.len() > 65536 {
                return Err(bad());
            }
        }
        "EventDocument" => {
            if crate::canonical::to_string(&value["payload"])?.len() > 65536 {
                return Err(bad());
            }
        }
        "AgentProfileChoice" => {
            if [".", ".."].contains(&value["username"].as_str().unwrap_or_default()) {
                return Err(bad());
            }
            if let Some(folder) = value.get("folder") {
                crate::profiles::validate_profile_folder(folder.as_str().ok_or_else(bad)?)
                    .map_err(|_| bad())?;
            }
        }
        "AgentProfilesResponse" => {
            let rows = value["profiles"].as_array().ok_or_else(bad)?;
            for row in rows {
                semantic("AgentProfileChoice", row)?;
            }
            if !distinct(rows, "id")
                || !distinct(rows, "username")
                || rows
                    .windows(2)
                    .any(|v| v[0]["id"].as_i64() >= v[1]["id"].as_i64())
            {
                return Err(bad());
            }
            if !value["next_after_profile_id"].is_null()
                && rows.last().map(|r| &r["id"]) != Some(&value["next_after_profile_id"])
            {
                return Err(bad());
            }
        }
        "EventBatchRequest" => {
            let events = value["events"].as_array().ok_or_else(bad)?;
            if !distinct(events, "event_id")
                || events.windows(2).any(|v| {
                    v[0]["sequence"].as_i64().and_then(|x| x.checked_add(1))
                        != v[1]["sequence"].as_i64()
                })
            {
                return Err(bad());
            }
            for event in events {
                semantic("EventDocument", event)?;
            }
        }
        "IdempotencyReconcileResponse" => {
            if value["found"].as_bool() != Some(!value["response_status"].is_null())
                || (value["found"] == false && !value["response_body"].is_null())
            {
                return Err(bad());
            }
        }
        "DiscoveryRequest" => {
            semantic("DiscoveryScan", &value["scan"])?;
            let posts = value["posts"].as_array().ok_or_else(bad)?;
            if !distinct(posts, "shortcode")
                || !distinct(posts, "position")
                || (posts.is_empty()
                    && value["scan"]["final_batch"] != true
                    && value["scan"]["reached_end"] != true)
            {
                return Err(bad());
            }
        }
        "DiscoveryScan" => {
            let final_batch = value["final_batch"] == true;
            let reached = value["reached_end"] == true;
            if value["restart_checkpoint"] == true
                && (value["batch_sequence"] != 1 || value["pass_number"] != 1)
            {
                return Err(bad());
            }
            if value["mode"] == "full_rescan" {
                if value["reload_id"].is_null() || (final_batch && !reached) {
                    return Err(bad());
                }
            } else if value["pass_number"] != 1 || !value["reload_id"].is_null() {
                return Err(bad());
            }
        }
        "ProcessingUpgradeResponse" => {
            let policy: crate::media::AnalysisPolicy =
                serde_json::from_value(value["policy"].clone()).map_err(|_| bad())?;
            policy.validate_supported()?;
            if value["model_manifest_sha256"] != policy.model_manifest_sha256
                || value["previous_model_manifest_sha256"] == value["model_manifest_sha256"]
            {
                return Err(bad());
            }
        }
        "PostDeferRequest" | "PostSkipRequest" => {
            if value["stage"] == "membership" {
                if name != "PostSkipRequest"
                    || !matches!(
                        value["reason"].as_str(),
                        Some("membership_unverified" | "membership_unavailable")
                    )
                {
                    return Err(bad());
                }
                return Ok(());
            }
            let expected = match value["stage"].as_str() {
                Some("analysis") => "analysis_failed",
                Some("navigation") => "navigation_failed",
                Some("publication") => "publication_unavailable",
                Some("media") => "media_unavailable",
                Some("carousel") => "carousel_incomplete",
                Some("download") => "download_failed",
                Some("ownership") => "ownership_unverified",
                _ => return Err(bad()),
            };
            if value["reason"] != expected
                || (name == "PostSkipRequest" && expected == "ownership_unverified")
            {
                return Err(bad());
            }
        }
        "PostResumeResponse" => {
            if value["carousel_complete"].as_bool() != Some(!value["expected_assets"].is_null()) {
                return Err(bad());
            }
        }
        "PostSealRequest" => {
            let slides = value["slides"].as_array().ok_or_else(bad)?;
            if !distinct(slides, "stable_key")
                || slides
                    .iter()
                    .enumerate()
                    .any(|(index, slide)| slide["slide_index"].as_u64() != Some(index as u64 + 1))
            {
                return Err(bad());
            }
        }
        "UploadInitRequest" => {
            let photo = value["kind"] == "photo";
            let receipt = !value["receipt_id"].is_null();
            let report = !value["report_id"].is_null();
            if (photo
                && (!receipt
                    || !report
                    || value["declared_byte_size"].is_null()
                    || value["declared_content_type"].is_null()))
                || (!photo
                    && (receipt
                        || report
                        || !value["declared_byte_size"].is_null()
                        || !value["declared_content_type"].is_null()))
            {
                return Err(bad());
            }
            if value["carousel_complete"].as_bool() != Some(!value["expected_assets"].is_null())
                || value["expected_assets"]
                    .as_i64()
                    .is_some_and(|n| n < value["slide_index"].as_i64().unwrap_or(0))
            {
                return Err(bad());
            }
        }
        "AssetPreflightRequest" => {
            let descriptor: crate::media::AssetDescriptor =
                serde_json::from_value(value["descriptor"].clone()).map_err(|_| bad())?;
            descriptor.validate()?;
            let identity: crate::media::ByteIdentity =
                serde_json::from_value(value["byte_identity"].clone()).map_err(|_| bad())?;
            identity.validate()?;
        }
        "AssetAnalysisRequest" => {
            let report: crate::media::ProcessingReport =
                serde_json::from_value(value["report"].clone()).map_err(|_| bad())?;
            report.validate()?;
        }
        _ => {}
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
