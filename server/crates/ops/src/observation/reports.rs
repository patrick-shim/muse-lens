//! What the analysis reports of a job say, and whether each one follows its policy.
use super::*;

#[derive(Default, Serialize)]
pub struct AnalysisObservation {
    pub reports: u64,
    pub receipts: u64,
    pub current_reports: u64,
    pub disabled: u64,
    pub had_error: u64,
    pub decisions: BTreeMap<String, u64>,
    pub components: BTreeMap<String, BTreeMap<String, u64>>,
}
#[derive(Default, Serialize)]
pub struct PersonAnalysisObservation {
    pub reports: u64,
    pub had_error: u64,
    pub decisions: BTreeMap<String, u64>,
    pub runtime_providers: BTreeMap<String, u64>,
    pub uploads: u64,
    pub uploaded_bytes: u64,
    pub ineligible_uploads: u64,
}
pub(super) fn analysis_disabled(value: Option<Value>, person_only: bool) -> Result<bool> {
    match value {
        None | Some(Value::Null) if person_only => Ok(false),
        Some(Value::Bool(value)) => Ok(value),
        _ => Err(metadata_failure()),
    }
}

pub(super) struct JobReports {
    pub(super) identity_sha256: String,
    pub(super) analysis: AnalysisObservation,
    pub(super) person_analysis: PersonAnalysisObservation,
}

pub(super) async fn job_reports(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_policies: &BTreeMap<Uuid, AnalysisPolicy>,
) -> Result<JobReports> {
    let reports = sqlx::query(include_str!(
        "../../../../operations/sql/observation/compact/reports.sql"
    ))
    .bind(job_id)
    .bind(i64::try_from(MAX_ROWS + 1).map_err(|_| metadata_failure())?)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_failure)?;
    bounded(reports.len(), MAX_ROWS)?;
    let mut analysis = AnalysisObservation::default();
    let mut person_analysis = PersonAnalysisObservation::default();
    let mut report_ids = Vec::with_capacity(reports.len());
    let mut receipt_ids = std::collections::BTreeSet::new();
    for report in reports {
        let run_id: Uuid = report.try_get("run_id").map_err(database_failure)?;
        let report_policy = run_policies.get(&run_id).ok_or_else(metadata_failure)?;
        let person_only = report_policy.contract_version >= 2;
        let decision: String = report.try_get("decision").map_err(database_failure)?;
        if !["human", "no_human", "uncertain"].contains(&decision.as_str()) {
            return Err(metadata_failure());
        }
        increment(&mut analysis.decisions, &decision)?;
        analysis.reports += 1;
        let disabled = analysis_disabled(
            report
                .try_get("analysis_disabled")
                .map_err(database_failure)?,
            person_only,
        )?;
        let error: Value = report.try_get("had_error").map_err(database_failure)?;
        let error = error.as_bool().ok_or_else(metadata_failure)?;
        analysis.disabled += u64::from(disabled);
        analysis.had_error += u64::from(error);
        if person_only {
            person_analysis.reports += 1;
            person_analysis.had_error += u64::from(error);
            increment(&mut person_analysis.decisions, &decision)?;
            let provider: String = report
                .try_get("runtime_provider")
                .map_err(database_failure)?;
            if !["onnx_cpu", "onnx_cuda", "onnx_coreml"].contains(&provider.as_str()) {
                return Err(metadata_failure());
            }
            increment(&mut person_analysis.runtime_providers, &provider)?;
        }
        analysis.current_reports += u64::from(
            report
                .try_get::<bool, _>("current_report")
                .map_err(database_failure)?,
        );
        let receipt: Uuid = report.try_get("receipt_id").map_err(database_failure)?;
        receipt_ids.insert(receipt);
        count_components(&report, person_only, disabled, &mut analysis.components)?;
        let policy_sha: String = report.try_get("policy_sha256").map_err(database_failure)?;
        if report_policy.policy_sha256 != policy_sha {
            return Err(metadata_failure());
        }
        report_ids.push(json!([
            report.try_get::<Uuid, _>("id").map_err(database_failure)?,
            receipt,
            report
                .try_get::<Uuid, _>("run_id")
                .map_err(database_failure)?,
            policy_sha,
            report
                .try_get::<String, _>("report_sha256")
                .map_err(database_failure)?
        ]));
    }
    analysis.receipts = u64::try_from(receipt_ids.len()).map_err(|_| metadata_failure())?;
    count_uploads(tx, job_id, &mut person_analysis).await?;
    Ok(JobReports {
        identity_sha256: canonical::sha256(&report_ids)?,
        analysis,
        person_analysis,
    })
}

/// Every program that the policy names must have answered once, with its model checked.
fn count_components(
    report: &sqlx::postgres::PgRow,
    person_only: bool,
    disabled: bool,
    counted: &mut BTreeMap<String, BTreeMap<String, u64>>,
) -> Result<()> {
    let components: Value = report.try_get("components").map_err(database_failure)?;
    let components = components.as_array().ok_or_else(metadata_failure)?;
    let expected_components: &[&str] = if person_only {
        &["yolo11_person"]
    } else {
        &["yolox_person", "yunet_face", "mediapipe_palm", "pphumanseg"]
    };
    if (disabled && !components.is_empty())
        || (!disabled && components.len() != expected_components.len())
    {
        return Err(metadata_failure());
    }
    let mut seen = std::collections::BTreeSet::new();
    for component in components {
        let name = component["component"]
            .as_str()
            .ok_or_else(metadata_failure)?;
        let state = component["state"].as_str().ok_or_else(metadata_failure)?;
        let decision = component["decision"]
            .as_str()
            .ok_or_else(metadata_failure)?;
        if !expected_components.contains(&name)
            || !["ok", "error"].contains(&state)
            || !["human", "no_human", "uncertain"].contains(&decision)
            || component["model_verified"] != true
            || !seen.insert(name)
        {
            return Err(metadata_failure());
        }
        increment(
            counted.entry(name.to_owned()).or_default(),
            &format!("{state}:{decision}"),
        )?;
    }
    Ok(())
}

async fn count_uploads(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    person_analysis: &mut PersonAnalysisObservation,
) -> Result<()> {
    let upload_counts = sqlx::query(include_str!(
        "../../../../operations/sql/observation/compact/person_uploads.sql"
    ))
    .bind(job_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_failure)?;
    let count = |name: &str| {
        let value: i64 = upload_counts.try_get(name).map_err(database_failure)?;
        u64::try_from(value).map_err(|_| metadata_failure())
    };
    person_analysis.uploads = count("uploads")?;
    person_analysis.uploaded_bytes = count("uploaded_bytes")?;
    person_analysis.ineligible_uploads = count("ineligible_uploads")?;
    Ok(())
}
