//! Durable discovery generations, independent scan passes and trusted frontier proof.
use super::{
    audit::{AuditEvent, record},
    covered_posts::{ProfileCoverage, negotiated},
    idempotency::{self, MutationIdentity, ReplayDecoration},
    jobs::{ownership_skip_enabled, post_skip_contract},
    leases::{self, LeaseIdentity},
};
use chrono::{DateTime, Utc};
use scrapper_core::{
    Error, Result, canonical,
    configuration::ValidatedConfiguration,
    contracts::{
        Validate,
        discovery::*,
        jobs::{ResumeDiscovery, ResumeDiscoveryMode, ResumeDiscoveryPass},
    },
    control::{Discovery, MutationReply},
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

const PACING_DELAY_FIELDS: [&str; 4] = [
    "navigation_delay_seconds",
    "scroll_delay_seconds",
    "post_delay_seconds",
    "carousel_delay_seconds",
];

pub(crate) struct DiscoveryReclaim<'a> {
    pub(crate) job_id: Uuid,
    pub(crate) run_id: Uuid,
    pub(crate) agent_id: Uuid,
    pub(crate) fence: i64,
    pub(crate) browser: &'a str,
    pub(crate) job_type: &'a str,
    pub(crate) cutoff: DateTime<Utc>,
    pub(crate) configuration: &'a ValidatedConfiguration,
    pub(crate) storage: &'a Value,
}

#[derive(sqlx::FromRow)]
struct ReclaimPass {
    pass_number: i32,
    reload_id: Option<Uuid>,
    last_batch_sequence: i32,
    reached_end: bool,
    discovery_closed: bool,
    coverage_incomplete: bool,
    canonical_shortcode_count: Option<i32>,
    canonical_shortcode_sha256: Option<String>,
}

pub(crate) async fn reclaim_checkpoint(
    transaction: &mut Transaction<'_, Postgres>,
    reclaim: DiscoveryReclaim<'_>,
) -> Result<Option<ResumeDiscovery>> {
    let candidate = sqlx::query(include_str!(
        "../sql/compact/discovery/reclaim_checkpoint.sql"
    ))
    .bind(reclaim.job_id)
    .bind(reclaim.agent_id)
    .bind(reclaim.fence)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(super::database_error)?;
    let Some(candidate) = candidate else {
        return Ok(None);
    };
    let previous_config: Value = candidate.get("resolved_config");
    if candidate.get::<String, _>("browser_name") != reclaim.browser
        || &candidate.get::<Value, _>("storage_snapshot") != reclaim.storage
        || canonical::sha256(&previous_config)?
            != candidate.get::<String, _>("resolved_config_sha256")
        || !same_discovery_policy(&previous_config, reclaim.configuration.as_value())
    {
        return Ok(None);
    }
    let scan: i64 = candidate.get("scan_id");
    let mode: DiscoveryScanMode = candidate
        .get::<String, _>("mode")
        .parse()
        .map_err(|_| Error::conflict("The retained discovery mode is invalid."))?;
    let full = mode == DiscoveryScanMode::FullRescan;
    if full != (reclaim.job_type == "scan") {
        return Ok(None);
    }
    let reached_end: bool = candidate.get("reached_end");
    let closed: bool = candidate.get("discovery_closed");
    if !reached_end && (!closed || mode != DiscoveryScanMode::Head) {
        return Ok(None);
    }
    let passes = sqlx::query_as::<_, ReclaimPass>(include_str!(
        "../sql/compact/discovery/reclaim_passes.sql"
    ))
    .bind(reclaim.job_id)
    .bind(scan)
    .fetch_all(&mut **transaction)
    .await
    .map_err(super::database_error)?;
    let required_passes = if full { 2 } else { 1 };
    if passes.is_empty()
        || passes.len() > required_passes
        || passes.iter().enumerate().any(|(index, pass)| {
            pass.pass_number != index as i32 + 1
                || pass.last_batch_sequence < 1
                || pass.reload_id.is_some() != full
                || pass.reload_id.is_some_and(|id| id.is_nil())
        })
        || (full
            && passes.len() == 2
            && (passes[0].reload_id == passes[1].reload_id
                || (!passes[0].discovery_closed && passes[1].discovery_closed)))
        || reached_end != passes.iter().any(|pass| pass.reached_end)
    {
        return Ok(None);
    }
    let complete_passes = passes.len() == required_passes
        && (!reached_end || passes.iter().all(|pass| pass.reached_end))
        && !candidate.get::<bool, _>("coverage_incomplete")
        && !passes.iter().any(|pass| pass.coverage_incomplete);
    let scan_limit = reclaim.configuration.as_value()["run"]["scan_post_limit"]
        .as_i64()
        .ok_or_else(|| Error::conflict("Pinned scan policy is invalid."))?;
    let blocked = sqlx::query_scalar::<_, bool>(include_str!(
        "../sql/compact/discovery/reclaim_coverage.sql"
    ))
    .bind(reclaim.job_id)
    .bind(scan)
    .bind(scan_limit)
    .fetch_one(&mut **transaction)
    .await
    .map_err(super::database_error)?;
    let state = if closed {
        if !complete_passes
            || blocked
            || !passes.iter().all(|pass| {
                pass.discovery_closed
                    && pass.canonical_shortcode_count.is_some()
                    && pass.canonical_shortcode_sha256.is_some()
            })
            || (full
                && (passes[0].canonical_shortcode_count != passes[1].canonical_shortcode_count
                    || passes[0].canonical_shortcode_sha256
                        != passes[1].canonical_shortcode_sha256))
        {
            return Ok(None);
        }
        ResumeDiscoveryMode::Closed
    } else if complete_passes
        && !blocked
        && !passes.last().is_some_and(|pass| pass.discovery_closed)
    {
        let incompatible_passes = full
            && sqlx::query_scalar::<_, bool>(include_str!(
                "../sql/compact/discovery/reclaim_eligible_difference.sql"
            ))
            .bind(reclaim.job_id)
            .bind(scan)
            .bind(reclaim.cutoff)
            .fetch_one(&mut **transaction)
            .await
            .map_err(super::database_error)?;
        if incompatible_passes
            || passes
                .iter()
                .any(|pass| !pass.discovery_closed && pass.last_batch_sequence == i32::MAX)
        {
            ResumeDiscoveryMode::Refresh
        } else {
            ResumeDiscoveryMode::Finalize
        }
    } else {
        ResumeDiscoveryMode::Refresh
    };
    let pending = if state == ResumeDiscoveryMode::Finalize {
        passes
            .into_iter()
            .filter(|pass| !pass.discovery_closed)
            .map(|pass| ResumeDiscoveryPass {
                pass_number: i64::from(pass.pass_number),
                next_batch_sequence: i64::from(pass.last_batch_sequence) + 1,
                reload_id: pass.reload_id,
            })
            .collect()
    } else {
        Vec::new()
    };
    let updated = sqlx::query(include_str!("../sql/compact/discovery/discovery_1.sql"))
        .bind(reclaim.run_id)
        .bind(reclaim.job_id)
        .bind(candidate.get::<Uuid, _>("run_id"))
        .bind(scan)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?
        .rows_affected();
    if updated != 1 {
        return Err(Error::conflict(
            "The retained discovery checkpoint changed.",
        ));
    }
    reactivate_older_deferrals(transaction, reclaim.job_id, reclaim.run_id).await?;
    Ok(Some(ResumeDiscovery {
        mode,
        reached_end,
        state,
        passes: pending,
    }))
}

fn same_discovery_policy(previous: &Value, current: &Value) -> bool {
    // The supported idle pacing and processing upgrades can change these
    // fields without changing what constitutes complete discovery.
    let normalize = |value: &Value| {
        let mut value = value.clone();
        if let Some(document) = value.as_object_mut() {
            for field in ["config_version", "human_filter", "person_filter"] {
                document.remove(field);
            }
            if let Some(browsing) = document.get_mut("browsing").and_then(Value::as_object_mut) {
                for field in PACING_DELAY_FIELDS {
                    browsing.remove(field);
                }
            }
        }
        value
    };
    normalize(previous) == normalize(current)
}

async fn reactivate_older_deferrals(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    run_id: Uuid,
) -> Result<()> {
    sqlx::query(include_str!("../sql/compact/discovery/discovery_2.sql"))
        .bind(job_id)
        .bind(run_id)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    Ok(())
}

pub(crate) async fn restore_retained_scan(
    transaction: &mut Transaction<'_, Postgres>,
    scan_id: i64,
) -> Result<()> {
    sqlx::query(include_str!("../sql/compact/discovery/discovery_3.sql"))
        .bind(scan_id)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    Ok(())
}

#[derive(Clone)]
pub struct DiscoveryRepository {
    pool: PgPool,
}
impl DiscoveryRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl Discovery for DiscoveryRepository {
    async fn discover_posts(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        request: &DiscoveryRequest,
    ) -> Result<MutationReply<DiscoveryResponse>> {
        request.validate()?;
        let batch = i32::try_from(request.scan.batch_sequence)
            .map_err(|_| Error::invalid("Discovery batch sequence exceeds its durable bound."))?;
        let pass = request.scan.pass_number as i32;
        let mode = request.scan.mode.as_str();
        let restart = request.scan.restart_checkpoint == Some(true);
        if restart && (pass != 1 || batch != 1) {
            return Err(Error::invalid(
                "Discovery restart requires pass one batch one.",
            ));
        }
        let mut document = serde_json::to_value(request)
            .map_err(|_| Error::invalid("Discovery request cannot be encoded."))?;
        document["job_id"] = json!(job_id);
        let digest = canonical::request_digest("job.discoveries", &document)?;
        let mutation = MutationIdentity {
            agent_id,
            request_id,
            operation: "job.discoveries",
            request_sha256: &digest,
        };
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(replay) =
            idempotency::load(&mut transaction, &mutation, ReplayDecoration::Duplicate).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            return Ok(MutationReply::Replayed(replay));
        }
        let coverage_incomplete = request.scan.coverage_incomplete.ok_or_else(|| {
            Error::invalid("Fresh discovery requires explicit primary coverage state.")
        })?;
        if request
            .posts
            .iter()
            .any(|post| post.membership_state.is_none())
        {
            return Err(Error::invalid(
                "Fresh discovery requires explicit membership state.",
            ));
        }
        leases::lock_writable(
            &mut transaction,
            LeaseIdentity {
                job_id,
                agent_id,
                run_id: request.run_id,
                lease_token: &request.lease_token,
                fence_generation: request.fence_generation,
            },
            &[],
        )
        .await?;
        let context = sqlx::query(include_str!("../sql/compact/discovery/discovery_4.sql"))
            .bind(job_id)
            .bind(request.run_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
            .ok_or_else(|| Error::not_found("Job run does not exist."))?;
        let profile_id: i64 = context.get("profile_id");
        let config = ValidatedConfiguration::new(context.get("resolved_config"))?;
        let config_digest: String = context.get("resolved_config_sha256");
        let job_type: String = context.get("job_type");
        let cutoff: DateTime<Utc> = context.get("scope_cutoff");
        if (mode == "full_rescan") != (job_type == "scan") {
            return Err(Error::conflict(
                "Discovery mode must match the pinned scan or sync job.",
            ));
        }
        let bootstrap: Option<String> =
            sqlx::query_scalar(include_str!("../sql/compact/discovery/discovery_5.sql"))
                .bind(profile_id)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(super::database_error)?;
        // The covered posts decide whether a scan for new posts may begin and may stop.
        let covered =
            mode == "head" && negotiated(&mut transaction, job_id, request.run_id).await?;
        let coverage = if covered && (batch == 1 || request.scan.final_batch) {
            let date_from = config.as_value()["selection"]["date_from"].as_str();
            Some(ProfileCoverage::load(&mut transaction, profile_id, date_from).await?)
        } else {
            None
        };
        let ready = match &coverage {
            Some(coverage) => !coverage.full_pass_owed,
            None => covered || bootstrap.as_deref() == Some("ready"),
        };
        if mode == "head" && !ready {
            return Err(Error::conflict(
                "Head discovery requires a ready committed frontier.",
            ));
        }
        let ownership_skips =
            ownership_skip_enabled(&mut transaction, job_id, request.run_id).await?;
        let post_skip_contract =
            post_skip_contract(&mut transaction, job_id, request.run_id).await?;
        let post_skips = post_skip_contract.is_some();
        let old_session = sqlx::query(include_str!("../sql/compact/discovery/discovery_6.sql"))
            .bind(job_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let now = Utc::now().to_rfc3339();
        let (session, retained) = if let Some(session) = old_session {
            if session
                .get::<Option<DateTime<Utc>>, _>("browser_sealed_at")
                .is_some()
            {
                return Err(Error::conflict("Browser ingestion is already sealed."));
            }
            let previous_run: Uuid = session.get("run_id");
            let previous_scan: i64 = session.get("scan_id");
            let same_run = previous_run == request.run_id;
            let retained = if same_run
                && (session.get::<bool, _>("reached_end")
                    || session.get::<bool, _>("discovery_closed"))
            {
                sqlx::query_scalar::<_, bool>(include_str!(
                    "../sql/compact/discovery/discovery_7.sql"
                ))
                .bind(previous_scan)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?
            } else {
                false
            };
            if restart && (!retained || session.get::<bool, _>("discovery_closed")) {
                return Err(Error::conflict(
                    "Discovery restart requires an open retained checkpoint.",
                ));
            }
            if same_run && !restart {
                if retained
                    && (session.get::<bool, _>("discovery_closed")
                        || session.get::<bool, _>("coverage_incomplete")
                        || !request.scan.final_batch
                        || !request.scan.reached_end
                        || coverage_incomplete
                        || !request.posts.is_empty())
                {
                    return Err(Error::conflict(
                        "A retained scan only accepts final proof or an explicit discovery restart.",
                    ));
                }
                (session, retained)
            } else {
                sqlx::query(include_str!("../sql/compact/discovery/discovery_8.sql"))
                    .bind(&now)
                    .bind(previous_scan)
                    .execute(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
                let scan = start_scan(
                    &mut transaction,
                    profile_id,
                    &config,
                    &config_digest,
                    mode,
                    &now,
                )
                .await?;
                let session = sqlx::query(include_str!("../sql/compact/discovery/discovery_9.sql"))
                    .bind(request.run_id)
                    .bind(scan)
                    .bind(job_id)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
                if post_skips {
                    super::reopened_posts::rest(&mut transaction, job_id, request.run_id).await?;
                }
                reactivate_older_deferrals(&mut transaction, job_id, request.run_id).await?;
                sqlx::query(include_str!("../sql/compact/discovery/discovery_10.sql"))
                    .bind(scan)
                    .bind(job_id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
                if restart {
                    record(
                        &mut transaction,
                        AuditEvent {
                            actor_type: "agent",
                            actor_id: &agent_id.to_string(),
                            action: "job.discovery_restart",
                            target_type: "job",
                            target_id: Some(&job_id.to_string()),
                            detail: json!({"run_id":request.run_id,"fence_generation":request.fence_generation,"previous_scan_id":previous_scan,"scan_id":scan}),
                        },
                    )
                    .await?;
                }
                (session, false)
            }
        } else {
            if restart {
                return Err(Error::conflict(
                    "Discovery restart requires an open retained checkpoint.",
                ));
            }
            let scan = start_scan(
                &mut transaction,
                profile_id,
                &config,
                &config_digest,
                mode,
                &now,
            )
            .await?;
            let session = sqlx::query(include_str!("../sql/compact/discovery/discovery_11.sql"))
                .bind(job_id)
                .bind(request.run_id)
                .bind(scan)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            // First, because the next one leaves these posts as they are.
            super::reopened_posts::adopt(&mut transaction, job_id, scan).await?;
            adopt_pending_source_posts(
                &mut transaction,
                job_id,
                scan,
                profile_id,
                ownership_skips,
                post_skip_contract == Some(2),
            )
            .await?;
            if post_skips {
                apply_remembered_acquisition_skips(&mut transaction, job_id, scan).await?;
            }
            (session, false)
        };
        let scan_id: i64 = session.get("scan_id");
        let actual_mode: String =
            sqlx::query_scalar(include_str!("../sql/compact/discovery/discovery_12.sql"))
                .bind(scan_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
        if actual_mode != mode {
            return Err(Error::conflict(
                "Discovery mode conflicts with this scan generation.",
            ));
        }
        if retained {
            let required = if mode == "full_rescan" { 2_i64 } else { 1_i64 };
            let proven: bool = sqlx::query_scalar(include_str!(
                "../sql/compact/discovery/retained_finalization_ready.sql"
            ))
            .bind(job_id)
            .bind(scan_id)
            .bind(required)
            .bind(pass)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
            if !proven {
                return Err(Error::conflict(
                    "The retained scan has no complete proof for this pass.",
                ));
            }
        }
        let old_pass = sqlx::query(include_str!("../sql/compact/discovery/discovery_13.sql"))
            .bind(job_id)
            .bind(scan_id)
            .bind(pass)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let scan_pass = if let Some(previous) = old_pass {
            if previous.get::<Option<Uuid>, _>("reload_id") != request.scan.reload_id {
                return Err(Error::conflict(
                    "Discovery reload identity conflicts with this pass.",
                ));
            }
            if previous.get::<bool, _>("discovery_closed") {
                return Err(Error::conflict("Discovery pass is already closed."));
            }
            previous
        } else {
            if pass == 2 {
                let first = sqlx::query(include_str!("../sql/compact/discovery/discovery_14.sql"))
                    .bind(job_id)
                    .bind(scan_id)
                    .fetch_optional(&mut *transaction)
                    .await
                    .map_err(super::database_error)?
                    .ok_or_else(|| {
                        Error::conflict("Full-scan pass one is not durably complete.")
                    })?;
                if mode != "full_rescan"
                    || !first.get::<bool, _>("reached_end")
                    || first.get::<Option<Uuid>, _>("reload_id") == request.scan.reload_id
                {
                    return Err(Error::conflict(
                        "Full-scan passes require a stable first bottom and independent reload identities.",
                    ));
                }
            }
            sqlx::query(include_str!("../sql/compact/discovery/discovery_15.sql"))
                .bind(job_id)
                .bind(scan_id)
                .bind(pass)
                .bind(request.scan.reload_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?
        };
        if scan_pass
            .get::<i32, _>("last_batch_sequence")
            .checked_add(1)
            != Some(batch)
        {
            return Err(Error::conflict("Discovery batches must be contiguous."));
        }
        let mut accepted = Vec::with_capacity(request.posts.len());
        for post in &request.posts {
            let membership = post
                .membership_state
                .ok_or_else(|| Error::invalid("Membership state is required."))?;
            let previous = sqlx::query(include_str!(
                "../sql/compact/discovery/existing_source_post.sql"
            ))
            .bind(profile_id)
            .bind(job_id)
            .bind(&post.shortcode)
            .bind(ownership_skips)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
            let previously_verified = previous.as_ref().is_some_and(|row| {
                row.get::<Option<String>, _>("membership_state").as_deref() == Some("verified")
            });
            let verified = membership == MembershipState::Verified || previously_verified;
            let publication = previous
                .as_ref()
                .and_then(|row| row.get::<Option<String>, _>("published_at_utc"))
                .and_then(|value| DateTime::parse_from_rfc3339(&value).ok())
                .map(|value| value.with_timezone(&Utc));
            let previous_status = previous.as_ref().map(|row| row.get::<String, _>("status"));
            let already_skipped = previous.as_ref().is_some_and(|row| {
                matches!(
                    row.get::<Option<String>, _>("job_state").as_deref(),
                    Some("ownership_skipped" | "acquisition_skipped")
                )
            });
            let disposition = if verified
                && !already_skipped
                && previous_status.as_deref() == Some("complete")
                && publication.is_some_and(|instant| instant <= cutoff)
            {
                AcceptedPostDisposition::KnownTerminal
            } else if previous.is_none() {
                AcceptedPostDisposition::New
            } else {
                AcceptedPostDisposition::KnownPending
            };
            let post_id: i64 =
                sqlx::query_scalar(include_str!("../sql/compact/discovery/discovery_16.sql"))
                    .bind(profile_id)
                    .bind(&post.shortcode)
                    .bind(&post.canonical_url)
                    .bind(post.position as i32)
                    .bind(scan_id)
                    .bind(&now)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            if pass == 1 {
                sqlx::query(include_str!("../sql/compact/discovery/discovery_17.sql"))
                    .bind(scan_id)
                    .bind(post_id)
                    .bind(post.position as i32)
                    .bind(post.pin_state.as_str())
                    .bind(i32::from(previous.is_none()))
                    .bind(&now)
                    .execute(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            }
            sqlx::query(include_str!("../sql/compact/discovery/discovery_18.sql"))
                .bind(job_id)
                .bind(scan_id)
                .bind(pass)
                .bind(post_id)
                .bind(&post.shortcode)
                .bind(post.position as i32)
                .bind(post.pin_state.as_str())
                .bind(membership.as_str())
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            let state = if disposition == AcceptedPostDisposition::KnownTerminal {
                "history_terminal"
            } else if previous.as_ref().is_some_and(|row| {
                row.get::<Option<String>, _>("job_state").as_deref() == Some("acquisition_skipped")
            }) {
                "discovered"
            } else if already_skipped
                || previous
                    .as_ref()
                    .is_some_and(|row| row.get("remembered_skip"))
            {
                "ownership_skipped"
            } else {
                "discovered"
            };
            let frontier: bool = !already_skipped
                && !["ownership_skipped", "acquisition_skipped"].contains(&state)
                && sqlx::query_scalar(include_str!("../sql/compact/discovery/discovery_19.sql"))
                    .bind(profile_id)
                    .bind(post_id)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            sqlx::query(include_str!(
                "../sql/compact/discovery/upsert_job_post_state.sql"
            ))
            .bind(job_id)
            .bind(scan_id)
            .bind(post_id)
            .bind(post.position as i32)
            .bind(disposition.as_str())
            .bind(frontier)
            .bind(state)
            .bind(if verified { "verified" } else { "unresolved" })
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
            if disposition == AcceptedPostDisposition::KnownTerminal {
                let instant = publication
                    .ok_or_else(|| Error::conflict("Historical publication is unavailable."))?;
                sqlx::query(include_str!("../sql/compact/discovery/discovery_20.sql"))
                    .bind(instant)
                    .bind(config.publication_date(&instant)?)
                    .bind(job_id)
                    .bind(post_id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            }
            accepted.push(AcceptedPost {
                post_id,
                shortcode: post.shortcode.clone(),
                disposition,
                frontier_member: frontier,
            });
        }
        if post_skips {
            apply_remembered_acquisition_skips(&mut transaction, job_id, scan_id).await?;
        }
        sqlx::query(include_str!("../sql/compact/discovery/discovery_21.sql"))
            .bind(batch)
            .bind(request.scan.reached_end)
            .bind(coverage_incomplete)
            .bind(job_id)
            .bind(scan_id)
            .bind(pass)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        sqlx::query(include_str!("../sql/compact/discovery/discovery_22.sql"))
            .bind(batch)
            .bind(request.scan.reached_end)
            .bind(coverage_incomplete)
            .bind(job_id)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let mut scan_state = DiscoveryResponseScanState::Accepting;
        if request.scan.final_batch {
            let blocked: bool = sqlx::query_scalar(include_str!(
                "../sql/compact/discovery/finalization_blocked.sql"
            ))
            .bind(job_id)
            .bind(pass)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
            if blocked {
                return Err(Error::conflict(
                    "Discovery still has unresolved primary membership or coverage.",
                ));
            }
            let total: i64 =
                sqlx::query_scalar(include_str!("../sql/compact/discovery/discovery_23.sql"))
                    .bind(job_id)
                    .bind(scan_id)
                    .bind(pass)
                    .fetch_one(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
            let ceiling = config.as_value()["run"]["scan_post_limit"]
                .as_i64()
                .ok_or_else(|| Error::conflict("Pinned scan policy is invalid."))?;
            if ceiling > 0 && total >= ceiling {
                return Err(Error::conflict(
                    "Discovery at the hard scan ceiling cannot close or commit a frontier.",
                ));
            }
            if matches!(mode, "bootstrap" | "full_rescan") && !request.scan.reached_end {
                return Err(Error::conflict(
                    "Complete discovery requires a trustworthy grid bottom.",
                ));
            }
            let may_stop = if mode != "head" || request.scan.reached_end {
                true
            } else if let Some(coverage) = &coverage {
                coverage
                    .may_stop(&mut transaction, job_id, scan_id, pass)
                    .await?
            } else {
                trusted_head_boundary(&mut transaction, job_id, scan_id, pass, profile_id, &config)
                    .await?
            };
            if !may_stop {
                return Err(Error::conflict(
                    "Head discovery did not prove its committed frontier.",
                ));
            }
            let shortcodes = if mode == "full_rescan" {
                let unclassified: bool =
                    sqlx::query_scalar(include_str!("../sql/compact/discovery/discovery_24.sql"))
                        .bind(job_id)
                        .bind(scan_id)
                        .bind(pass)
                        .fetch_one(&mut *transaction)
                        .await
                        .map_err(super::database_error)?;
                if unclassified {
                    return Err(Error::conflict(
                        "Full-scan publication boundaries are not fully inspected.",
                    ));
                }
                sqlx::query_scalar::<_, String>(include_str!(
                    "../sql/compact/discovery/discovery_25.sql"
                ))
                .bind(job_id)
                .bind(scan_id)
                .bind(pass)
                .bind(cutoff)
                .fetch_all(&mut *transaction)
                .await
                .map_err(super::database_error)?
            } else {
                sqlx::query_scalar::<_, String>(include_str!(
                    "../sql/compact/discovery/discovery_26.sql"
                ))
                .bind(job_id)
                .bind(scan_id)
                .bind(pass)
                .fetch_all(&mut *transaction)
                .await
                .map_err(super::database_error)?
            };
            let count = i32::try_from(shortcodes.len())
                .map_err(|_| Error::conflict("Discovery evidence exceeds its durable bound."))?;
            let hash = canonical::sha256(&shortcodes)?;
            sqlx::query(include_str!("../sql/compact/discovery/discovery_27.sql"))
                .bind(count)
                .bind(&hash)
                .bind(job_id)
                .bind(scan_id)
                .bind(pass)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            if mode == "full_rescan" && pass == 1 {
                scan_state = DiscoveryResponseScanState::ReloadRequired;
            } else {
                if mode == "full_rescan" {
                    let first =
                        sqlx::query(include_str!("../sql/compact/discovery/discovery_28.sql"))
                            .bind(job_id)
                            .bind(scan_id)
                            .fetch_one(&mut *transaction)
                            .await
                            .map_err(super::database_error)?;
                    if !first.get::<bool, _>("discovery_closed")
                        || !first.get::<bool, _>("reached_end")
                        || first.get::<Option<i32>, _>("canonical_shortcode_count") != Some(count)
                        || first
                            .get::<Option<String>, _>("canonical_shortcode_sha256")
                            .as_deref()
                            != Some(hash.as_str())
                    {
                        return Err(Error::conflict(
                            "Full-scan passes did not produce the same eligible post set.",
                        ));
                    }
                }
                scan_state = DiscoveryResponseScanState::Closed;
                sqlx::query(include_str!("../sql/compact/discovery/discovery_29.sql"))
                    .bind(job_id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(super::database_error)?;
                if retained {
                    restore_retained_scan(&mut transaction, scan_id).await?;
                }
            }
        }
        sqlx::query(include_str!("../sql/compact/discovery/discovery_30.sql"))
            .bind(scan_id)
            .bind(scan_state == DiscoveryResponseScanState::Closed && request.scan.reached_end)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let response = DiscoveryResponse {
            accepted,
            scan_state,
            duplicate: false,
        };
        idempotency::store(&mut transaction, &mutation, 200, &response).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(MutationReply::Fresh(response))
    }
}
async fn start_scan(
    connection: &mut PgConnection,
    profile_id: i64,
    config: &ValidatedConfiguration,
    digest: &str,
    mode: &str,
    now: &str,
) -> Result<i64> {
    let limit = config.as_value()["run"]["scan_post_limit"]
        .as_i64()
        .ok_or_else(|| Error::conflict("Pinned scan limit is invalid."))?;
    sqlx::query_scalar(include_str!("../sql/compact/discovery/discovery_31.sql"))
        .bind(profile_id)
        .bind(if limit == 0 { None } else { Some(limit as i32) })
        .bind(
            config.as_value()["limits"]["max_scrolls"]
                .as_i64()
                .ok_or_else(|| Error::conflict("Pinned scroll bound is invalid."))?
                as i32,
        )
        .bind(digest)
        .bind(mode)
        .bind(now)
        .fetch_one(connection)
        .await
        .map_err(super::database_error)
}
async fn apply_remembered_acquisition_skips(
    connection: &mut PgConnection,
    job_id: Uuid,
    scan_id: i64,
) -> Result<()> {
    sqlx::query(include_str!(
        "../sql/compact/discovery/remembered_acquisition_skips.sql"
    ))
    .bind(job_id)
    .bind(scan_id)
    .execute(connection)
    .await
    .map_err(super::database_error)?;
    Ok(())
}

async fn adopt_pending_source_posts(
    connection: &mut PgConnection,
    job_id: Uuid,
    scan_id: i64,
    profile_id: i64,
    ownership_skips: bool,
    membership_ignores: bool,
) -> Result<()> {
    sqlx::query(include_str!(
        "../sql/compact/discovery/adopt_pending_source_posts.sql"
    ))
    .bind(job_id)
    .bind(scan_id)
    .bind(profile_id)
    .bind(ownership_skips)
    .bind(membership_ignores)
    .execute(connection)
    .await
    .map_err(super::database_error)?;
    Ok(())
}
async fn trusted_head_boundary(
    transaction: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    scan_id: i64,
    pass: i32,
    profile_id: i64,
    config: &ValidatedConfiguration,
) -> Result<bool> {
    let rows = sqlx::query(include_str!("../sql/compact/discovery/discovery_32.sql"))
        .bind(job_id)
        .bind(scan_id)
        .bind(pass)
        .fetch_all(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    let policy = &config.as_value()["incremental_sync"];
    let minimum = policy["minimum_links"]
        .as_u64()
        .ok_or_else(|| Error::conflict("Pinned frontier policy is invalid."))?
        as usize;
    if rows.len() < minimum
        || rows.iter().any(|row| {
            row.get::<String, _>("pin_state") == "unknown"
                || row.get::<String, _>("membership_state") != "verified"
        })
    {
        return Ok(false);
    }
    let baseline: Vec<String> = sqlx::query_scalar(include_str!(
        "../sql/compact/discovery/frontier_anchors.sql"
    ))
    .bind(profile_id)
    .bind(
        policy["anchor_window"]
            .as_i64()
            .ok_or_else(|| Error::conflict("Pinned frontier policy is invalid."))?,
    )
    .fetch_all(&mut **transaction)
    .await
    .map_err(super::database_error)?;
    if baseline.is_empty() {
        return Ok(false);
    }
    let current: Vec<String> = rows
        .iter()
        .filter(|row| row.get::<String, _>("pin_state") == "unpinned")
        .map(|row| row.get("shortcode"))
        .collect();
    let mut anchors = 0usize;
    let mut after = 0usize;
    for anchor in baseline {
        if let Some(position) = current[after..].iter().position(|name| *name == anchor) {
            anchors += 1;
            after += position + 1;
        }
    }
    if anchors
        < policy["anchor_quorum"]
            .as_u64()
            .ok_or_else(|| Error::conflict("Pinned frontier policy is invalid."))?
            as usize
    {
        return Ok(false);
    }
    let start = rows
        .iter()
        .rposition(|row| {
            row.get::<String, _>("pin_state") == "unpinned"
                && !row.get::<bool, _>("frontier_member")
        })
        .map_or(0, |index| index + 1);
    let mut tail = 0usize;
    for row in &rows[start..] {
        let pin: String = row.get("pin_state");
        if pin == "pinned" {
            continue;
        }
        if pin != "unpinned" || row.get::<String, _>("discovery_disposition") != "known_terminal" {
            tail = 0;
            continue;
        }
        tail += 1;
        if tail
            >= policy["known_tail"]
                .as_u64()
                .ok_or_else(|| Error::conflict("Pinned frontier policy is invalid."))?
                as usize
        {
            return Ok(true);
        }
    }
    Ok(false)
}
