//! Small checks that every part of the observation shares.
use super::*;

pub(super) fn closed_state(value: String, allowed: &[&str]) -> Result<String> {
    if !allowed.contains(&value.as_str()) {
        return Err(metadata_failure());
    }
    Ok(value)
}
pub(super) fn bounded(size: usize, maximum: usize) -> Result<()> {
    if size > maximum {
        return Err(Error::conflict(
            "The observation exceeds its explicit row bound.",
        ));
    }
    Ok(())
}
pub(super) fn increment(values: &mut BTreeMap<String, u64>, key: &str) -> Result<()> {
    let value = values.entry(key.to_owned()).or_default();
    *value = value.checked_add(1).ok_or_else(metadata_failure)?;
    Ok(())
}
pub(super) fn counts(value: Value) -> Result<BTreeMap<String, u64>> {
    value
        .as_object()
        .ok_or_else(metadata_failure)?
        .iter()
        .map(|(key, value)| Ok((key.clone(), value.as_u64().ok_or_else(metadata_failure)?)))
        .collect()
}
pub(super) fn policy(
    document: Value,
    expected_sha: &str,
    overrides: &Value,
    revision_id: i64,
) -> Result<Value> {
    let base = ValidatedConfiguration::new(document)?;
    if canonical::sha256(base.as_value())? != expected_sha {
        return Err(stage_failure(ObservationStage::ConfigurationDigest));
    }
    let resolved = base.merge(overrides)?;
    let value = resolved.as_value();
    Ok(
        json!({"revision_id":revision_id,"configuration_sha256":canonical::sha256(value)?,
        "run":value["run"],"selection":value["selection"],"publication":value["publication"],
        "browsing":value["browsing"],"config_version":value["config_version"],
        "human_filter":value["human_filter"],"person_filter":value["person_filter"],
        "timeouts":value["timeouts"],"retries":value["retries"],"limits":value["limits"],
        "processing_policy_sha256":resolved.analysis_policy()?.policy_sha256}),
    )
}
