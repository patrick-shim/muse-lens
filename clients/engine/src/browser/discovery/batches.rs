//! What the server is told about the list, and what it answers.
use super::*;

/// The event of a full pass that ended below the number of posts the profile shows.
const SHORT_PASS_EVENT: &str = "full_pass_below_shown_count";
pub fn mutation<'a>(
    journal: &'a Journal,
    job: &ClaimResponse,
    s: &Settings,
    operation: &'a str,
    receipt: &'a Value,
) -> Mutation<'a> {
    Mutation {
        journal,
        run: job.run_id,
        operation,
        receipt,
        attempts: s.download_retries + 1,
        backoff: s.backoff,
        max_backoff: s.max_backoff,
        guard: None,
        response_binding: None,
    }
}
/// Whether the server closed the pass. A refusal changes nothing there: the pass stays open
/// and the same sequence number is free.
pub(super) fn closes(answer: Result<DiscoveryResponse>) -> Result<bool> {
    match answer {
        Ok(_) => Ok(true),
        Err(error) if error.kind == Kind::Conflict => Ok(false),
        Err(error) => Err(error),
    }
}
/// Tell the server that the profile shows more posts than a full pass found. It is a note
/// for the owner and decides nothing, so a refusal of the event does not matter.
pub(super) async fn record_short_pass(
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    s: &Settings,
    lease: &Lease,
    payload: Value,
) -> Result<()> {
    let mut body = lease_body(job);
    body["events"] = json!([{"event_id":Uuid::new_v4(),"sequence":1,"event_type":SHORT_PASS_EVENT,
        "occurred_at":chrono::Utc::now().to_rfc3339(),"payload":payload}]);
    let receipt = envelope(job.job_id, None, None, &body)?;
    // The route wants the idempotency key in the body as well. Asking for the key of the
    // same receipt again returns the same key.
    body["request_id"] = json!(journal.bound_key(job.run_id, "job.events", &receipt, None)?);
    let answer: Result<EventBatchResponse> = api
        .mutation(
            &mutation(journal, job, s, "job.events", &receipt).guarded(lease),
            &format!("/api/v1/jobs/{}/events", job.job_id),
            &body,
            false,
            crate::api::typed,
        )
        .await;
    match answer {
        Err(error)
            if !error.definite()
                || matches!(error.kind, Kind::LeaseLost | Kind::Authentication) =>
        {
            Err(error)
        }
        _ => Ok(()),
    }
}
pub(super) struct Batch<'a> {
    pub(super) mode: &'a str,
    pub(super) pass: i64,
    pub(super) reload: Option<Uuid>,
    pub(super) sequence: i64,
    pub(super) observations: &'a [Observation],
    pub(super) final_batch: bool,
    pub(super) reached_end: bool,
    pub(super) coverage_incomplete: bool,
    pub(super) restart_checkpoint: bool,
}
pub(super) async fn send(
    api: &ApiClient,
    job: &ClaimResponse,
    journal: &Journal,
    s: &Settings,
    lease: &Lease,
    batch: Batch<'_>,
) -> Result<DiscoveryResponse> {
    let Batch {
        mode,
        pass,
        reload,
        sequence,
        observations,
        final_batch,
        reached_end,
        coverage_incomplete,
        restart_checkpoint,
    } = batch;
    // The live header is contextual: publication cutoff and primary membership
    // evidence determine this campaign's finite coverage, never count equality.
    let mut body = lease_body(job);
    body["scan"] = json!({"mode":mode,"batch_sequence":sequence,"final_batch":final_batch,"reached_end":reached_end,"pass_number":pass,"reload_id":reload,"coverage_incomplete":coverage_incomplete});
    if restart_checkpoint {
        body["scan"]["restart_checkpoint"] = json!(true);
    }
    body["posts"]=json!(observations.iter().map(|o|json!({"shortcode":o.shortcode,"canonical_url":address::post(&o.shortcode),"position":o.position,"pin_state":o.pin_state,"membership_state":o.membership_state})).collect::<Vec<_>>());
    let receipt = envelope(job.job_id, None, None, &body)?;
    api.mutation(
        &mutation(journal, job, s, "job.discoveries", &receipt).guarded(lease),
        &format!("/api/v1/jobs/{}/discoveries", job.job_id),
        &body,
        false,
        |value| {
            let result: DiscoveryResponse = crate::api::typed(value)?;
            let expected = observations
                .iter()
                .map(|o| o.shortcode.as_str())
                .collect::<BTreeSet<_>>();
            let actual = result
                .accepted
                .iter()
                .map(|a| a.shortcode.as_str())
                .collect::<BTreeSet<_>>();
            let state = if !final_batch {
                "accepting"
            } else if mode == "full_rescan" && pass == 1 {
                "reload_required"
            } else {
                "closed"
            };
            if actual != expected
                || result.accepted.len() != observations.len()
                || result.scan_state.as_str() != state
            {
                return Err(Error::new(Kind::Protocol));
            }
            Ok(result)
        },
    )
    .await
}
