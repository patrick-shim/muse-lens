//! What the shape of a message cannot say: fields that must agree with one another.
use crate::{Error, Result};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) fn check(name: &str, value: &Value) -> Result<()> {
    for field in ["capabilities", "progress", "summary", "payload"] {
        if let Some(object) = value.get(field) {
            crate::base::security::reject_sensitive_json(object)?;
        }
    }
    match name {
        "EnrollmentRequest" => enrollment(value),
        "AgentHeartbeatRequest" | "ClaimRequest" => within(&value["capabilities"], 32768),
        "ClaimResponse" => claim(value),
        "JobWorklistResponse" => worklist(value),
        "AgentProfilesQuery" => profiles_query(value),
        "JobHeartbeatRequest" => within(&value["progress"], 32768),
        "JobCompleteRequest" => within(&value["summary"], 65536),
        "EventDocument" => within(&value["payload"], 65536),
        "AgentProfileChoice" => profile_choice(value),
        "AgentProfilesResponse" => profiles(value),
        "EventBatchRequest" => events(value),
        "IdempotencyReconcileResponse" => reconcile(value),
        "DiscoveryRequest" => discovery(value),
        "DiscoveryScan" => discovery_scan(value),
        "ProcessingUpgradeResponse" => processing_upgrade(value),
        "PostDeferRequest" | "PostSkipRequest" => post_left(name, value),
        "PostResumeResponse" => post_resume(value),
        "PostSealRequest" => post_seal(value),
        "UploadInitRequest" => upload(value),
        "AssetPreflightRequest" => preflight(value),
        "AssetAnalysisRequest" => analysis(value),
        _ => Ok(()),
    }
}

fn contradiction() -> Error {
    Error::invalid("Request fields contradict their contract.")
}

fn within(value: &Value, bytes: usize) -> Result<()> {
    if crate::base::canonical::to_string(value)?.len() > bytes {
        return Err(contradiction());
    }
    Ok(())
}

fn distinct(values: &[Value], field: &str) -> bool {
    let mut seen = BTreeSet::new();
    values
        .iter()
        .all(|value| seen.insert(value[field].to_string()))
}

fn enrollment(value: &Value) -> Result<()> {
    let name = value["name"].as_str().ok_or_else(contradiction)?;
    // The server keeps what is readable of it, as of a computer that asks without a code.
    if name.chars().any(char::is_control)
        || crate::names::computer_names::shown_name(name).is_empty()
    {
        return Err(contradiction());
    }
    if value["os_name"] != "macos"
        && (value["capabilities"]["browser"] == "webkit"
            || value["capabilities"]["browsers"]
                .as_array()
                .is_some_and(|v| v.contains(&Value::String("webkit".into()))))
    {
        return Err(contradiction());
    }
    within(&value["capabilities"], 32768)?;
    Ok(())
}

fn claim(value: &Value) -> Result<()> {
    if let Some(checkpoint) = value.get("resume_discovery") {
        let full = checkpoint["mode"] == "full_rescan";
        let passes = checkpoint["passes"].as_array().ok_or_else(contradiction)?;
        if full != (value["job_type"] == "scan")
            || (checkpoint["reached_end"] != true
                && (checkpoint["mode"] != "head" || checkpoint["state"] != "closed")
                && (full || checkpoint["state"] != "refresh" || value["open_list_contract"] != 1))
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
            return Err(contradiction());
        }
    }
    Ok(())
}

/// Only a post of the profile is opened and then left out, unless it was left out because nobody
/// could tell whose it is.
fn worklist(value: &Value) -> Result<()> {
    let posts = value["posts"].as_array().ok_or_else(contradiction)?;
    if posts.iter().any(|post| {
        post["acquisition_skipped"] == true
            && post["skip_stage"] != "membership"
            && post["membership_state"] != "verified"
    }) {
        return Err(contradiction());
    }
    Ok(())
}

fn profiles_query(value: &Value) -> Result<()> {
    let search = value["search"].as_str().ok_or_else(contradiction)?;
    if search.len() > 30
        || !search
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._".contains(&c))
    {
        return Err(contradiction());
    }
    Ok(())
}

fn profile_choice(value: &Value) -> Result<()> {
    if [".", ".."].contains(&value["username"].as_str().unwrap_or_default()) {
        return Err(contradiction());
    }
    if let Some(folder) = value.get("folder") {
        crate::names::profiles::validate_profile_folder(folder.as_str().ok_or_else(contradiction)?)
            .map_err(|_| contradiction())?;
    }
    Ok(())
}

fn profiles(value: &Value) -> Result<()> {
    let rows = value["profiles"].as_array().ok_or_else(contradiction)?;
    for row in rows {
        check("AgentProfileChoice", row)?;
    }
    if !distinct(rows, "id")
        || !distinct(rows, "username")
        || rows
            .windows(2)
            .any(|v| v[0]["id"].as_i64() >= v[1]["id"].as_i64())
    {
        return Err(contradiction());
    }
    if !value["next_after_profile_id"].is_null()
        && rows.last().map(|r| &r["id"]) != Some(&value["next_after_profile_id"])
    {
        return Err(contradiction());
    }
    Ok(())
}

fn events(value: &Value) -> Result<()> {
    let events = value["events"].as_array().ok_or_else(contradiction)?;
    if !distinct(events, "event_id")
        || events.windows(2).any(|v| {
            v[0]["sequence"].as_i64().and_then(|x| x.checked_add(1)) != v[1]["sequence"].as_i64()
        })
    {
        return Err(contradiction());
    }
    for event in events {
        check("EventDocument", event)?;
    }
    Ok(())
}

fn reconcile(value: &Value) -> Result<()> {
    if value["found"].as_bool() != Some(!value["response_status"].is_null())
        || (value["found"] == false && !value["response_body"].is_null())
    {
        return Err(contradiction());
    }
    Ok(())
}

fn discovery(value: &Value) -> Result<()> {
    check("DiscoveryScan", &value["scan"])?;
    let posts = value["posts"].as_array().ok_or_else(contradiction)?;
    // A pass that could not see everything ends without the end of the list, and says so.
    let ends = ["final_batch", "reached_end", "coverage_incomplete"]
        .iter()
        .any(|word| value["scan"][word] == true);
    if !distinct(posts, "shortcode") || !distinct(posts, "position") || (posts.is_empty() && !ends)
    {
        return Err(contradiction());
    }
    Ok(())
}

fn discovery_scan(value: &Value) -> Result<()> {
    let final_batch = value["final_batch"] == true;
    let reached = value["reached_end"] == true;
    if value["restart_checkpoint"] == true
        && (value["batch_sequence"] != 1 || value["pass_number"] != 1)
    {
        return Err(contradiction());
    }
    if value["mode"] == "full_rescan" {
        if value["reload_id"].is_null() || (final_batch && !reached) {
            return Err(contradiction());
        }
    } else if value["pass_number"] != 1 || !value["reload_id"].is_null() {
        return Err(contradiction());
    }
    Ok(())
}

fn processing_upgrade(value: &Value) -> Result<()> {
    let policy: crate::photos::media::AnalysisPolicy =
        serde_json::from_value(value["policy"].clone()).map_err(|_| contradiction())?;
    policy.validate_supported()?;
    if value["model_manifest_sha256"] != policy.model_manifest_sha256
        || value["previous_model_manifest_sha256"] == value["model_manifest_sha256"]
    {
        return Err(contradiction());
    }
    Ok(())
}

fn post_left(name: &str, value: &Value) -> Result<()> {
    if value["stage"] == "membership" {
        return match value["reason"].as_str() {
            Some("membership_unverified") => Ok(()),
            Some("membership_unavailable") if name == "PostSkipRequest" => Ok(()),
            _ => Err(contradiction()),
        };
    }
    let expected = match value["stage"].as_str() {
        Some("analysis") => "analysis_failed",
        Some("navigation") => "navigation_failed",
        Some("publication") => "publication_unavailable",
        Some("media") => "media_unavailable",
        Some("carousel") => "carousel_incomplete",
        Some("download") => "download_failed",
        Some("ownership") => "ownership_unverified",
        _ => return Err(contradiction()),
    };
    if value["reason"] != expected
        || (name == "PostSkipRequest" && expected == "ownership_unverified")
    {
        return Err(contradiction());
    }
    Ok(())
}

fn post_resume(value: &Value) -> Result<()> {
    if value["carousel_complete"].as_bool() != Some(!value["expected_assets"].is_null()) {
        return Err(contradiction());
    }
    Ok(())
}

fn post_seal(value: &Value) -> Result<()> {
    let slides = value["slides"].as_array().ok_or_else(contradiction)?;
    // Together they are every record, without a gap.
    let there: Vec<_> = slides.iter().map(|s| s["slide_index"].as_u64()).collect();
    let gone = value.get("absent").and_then(Value::as_array);
    let gone: Vec<_> = gone.into_iter().flatten().map(Value::as_u64).collect();
    let mut every = [there.as_slice(), gone.as_slice()].concat();
    every.sort_unstable();
    if !distinct(slides, "stable_key")
        || !there.is_sorted()
        || every
            .iter()
            .enumerate()
            .any(|(index, number)| *number != Some(index as u64 + 1))
    {
        return Err(contradiction());
    }
    Ok(())
}

fn upload(value: &Value) -> Result<()> {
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
        return Err(contradiction());
    }
    if value["carousel_complete"].as_bool() != Some(!value["expected_assets"].is_null())
        || value["expected_assets"]
            .as_i64()
            .is_some_and(|n| n < value["slide_index"].as_i64().unwrap_or(0))
    {
        return Err(contradiction());
    }
    Ok(())
}

fn preflight(value: &Value) -> Result<()> {
    let descriptor: crate::photos::media::AssetDescriptor =
        serde_json::from_value(value["descriptor"].clone()).map_err(|_| contradiction())?;
    descriptor.validate()?;
    let identity: crate::photos::media::ByteIdentity =
        serde_json::from_value(value["byte_identity"].clone()).map_err(|_| contradiction())?;
    identity.validate()?;
    Ok(())
}

fn analysis(value: &Value) -> Result<()> {
    let report: crate::photos::media::ProcessingReport =
        serde_json::from_value(value["report"].clone()).map_err(|_| contradiction())?;
    report.validate()?;
    Ok(())
}
