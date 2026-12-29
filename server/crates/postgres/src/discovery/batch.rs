//! One batch of a profile's list: which reading of the list it belongs to, its posts, and
//! whether the reading is complete with it.
use super::{
    frontier::trusted_head_boundary,
    opening::{adopt_pending_source_posts, apply_remembered_acquisition_skips, start_scan},
    reactivate_older_deferrals, restore_retained_scan,
};
use crate::{
    covered_posts::{ProfileCoverage, negotiated},
    database_error,
    jobs::{ownership_skip_enabled, post_skip_contract, record_job},
    leases::{self, LeaseIdentity},
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result, canonical, configuration::ValidatedConfiguration, contracts::discovery::*,
    refusals::Refusal,
};
use serde_json::json;
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

/// What a batch says about itself, and what its job says about it.
pub(super) struct Batch<'a> {
    request: &'a DiscoveryRequest,
    job_id: Uuid,
    agent_id: Uuid,
    profile_id: i64,
    mode: &'a str,
    pass: i32,
    batch: i32,
    restart: bool,
    coverage_incomplete: bool,
    config: ValidatedConfiguration,
    config_digest: String,
    /// The posts of this job were published until then.
    cutoff: DateTime<Utc>,
    /// Known where a reading for new posts begins or ends.
    coverage: Option<ProfileCoverage>,
    ownership_skips: bool,
    post_skip_contract: Option<i64>,
    now: String,
}
/// The place of a batch in its reading. This needs no database.
pub(super) struct Sequence {
    pass: i32,
    batch: i32,
    restart: bool,
}
impl Sequence {
    pub(super) fn of(request: &DiscoveryRequest) -> Result<Self> {
        let batch = i32::try_from(request.scan.batch_sequence)
            .map_err(|_| Error::invalid("Discovery batch sequence exceeds its durable bound."))?;
        let pass = request.scan.pass_number as i32;
        let restart = request.scan.restart_checkpoint == Some(true);
        if restart && (pass != 1 || batch != 1) {
            return Err(Error::invalid(
                "Discovery restart requires pass one batch one.",
            ));
        }
        Ok(Self {
            pass,
            batch,
            restart,
        })
    }
}
impl<'a> Batch<'a> {
    /// Holds the lease of the run and refuses a batch that its job does not ask for.
    pub(super) async fn admit(
        transaction: &mut Transaction<'_, Postgres>,
        job_id: Uuid,
        agent_id: Uuid,
        request: &'a DiscoveryRequest,
        Sequence {
            pass,
            batch,
            restart,
        }: Sequence,
    ) -> Result<Self> {
        let mode = request.scan.mode.as_str();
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
            transaction,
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
        let context = sqlx::query(include_str!("../../sql/compact/discovery/discovery_4.sql"))
            .bind(job_id)
            .bind(request.run_id)
            .fetch_optional(&mut **transaction)
            .await
            .map_err(database_error)?
            .ok_or_else(|| Error::refused(Refusal::LeaseLost, "Job run does not exist."))?;
        let profile_id: i64 = context.get("profile_id");
        let config = ValidatedConfiguration::new(context.get("resolved_config"))?;
        let config_digest: String = context.get("resolved_config_sha256");
        let job_type: String = context.get("job_type");
        let cutoff: DateTime<Utc> = context.get("scope_cutoff");
        if (mode == "full_rescan") != (job_type == "scan") {
            return Err(Error::refused(
                Refusal::ListKindDiffers,
                "Discovery mode must match the pinned scan or sync job.",
            ));
        }
        let bootstrap: Option<String> =
            sqlx::query_scalar(include_str!("../../sql/compact/discovery/discovery_5.sql"))
                .bind(profile_id)
                .fetch_optional(&mut **transaction)
                .await
                .map_err(database_error)?;
        // The covered posts decide whether a scan for new posts may begin and may stop.
        let covered = mode == "head" && negotiated(transaction, job_id, request.run_id).await?;
        let coverage = if covered && (batch == 1 || request.scan.final_batch) {
            let date_from = config.as_value()["selection"]["date_from"].as_str();
            Some(ProfileCoverage::load(transaction, profile_id, date_from).await?)
        } else {
            None
        };
        let ready = match &coverage {
            Some(coverage) => !coverage.full_pass_owed,
            None => covered || bootstrap.as_deref() == Some("ready"),
        };
        if mode == "head" && !ready {
            return Err(Error::refused(
                Refusal::ListKindDiffers,
                "Head discovery requires a ready committed frontier.",
            ));
        }
        let ownership_skips = ownership_skip_enabled(transaction, job_id, request.run_id).await?;
        let post_skip_contract = post_skip_contract(transaction, job_id, request.run_id).await?;
        Ok(Self {
            request,
            job_id,
            agent_id,
            profile_id,
            mode,
            pass,
            batch,
            restart,
            coverage_incomplete,
            config,
            config_digest,
            cutoff,
            coverage,
            ownership_skips,
            post_skip_contract,
            now: Utc::now().to_rfc3339(),
        })
    }

    /// The reading that this batch goes on with or begins, and whether it is one that an
    /// earlier run read to the end and only has to prove.
    pub(super) async fn scan(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
    ) -> Result<(i64, bool)> {
        let old_session = sqlx::query(include_str!("../../sql/compact/discovery/discovery_6.sql"))
            .bind(self.job_id)
            .fetch_optional(&mut **transaction)
            .await
            .map_err(database_error)?;
        let (session, retained): (PgRow, bool) = if let Some(session) = old_session {
            if session
                .get::<Option<DateTime<Utc>>, _>("browser_sealed_at")
                .is_some()
            {
                return Err(Error::refused(
                    Refusal::ListClosed,
                    "Browser ingestion is already sealed.",
                ));
            }
            let previous_run: Uuid = session.get("run_id");
            let previous_scan: i64 = session.get("scan_id");
            let same_run = previous_run == self.request.run_id;
            let retained = same_run
                && sqlx::query_scalar::<_, bool>(include_str!(
                    "../../sql/compact/discovery/discovery_7.sql"
                ))
                .bind(previous_scan)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?;
            if self.restart && (!retained || session.get::<bool, _>("discovery_closed")) {
                return Err(Error::refused(
                    Refusal::ListCheckpointDiffers,
                    "Discovery restart requires an open retained checkpoint.",
                ));
            }
            if same_run && !self.restart {
                if retained
                    && (session.get::<bool, _>("discovery_closed")
                        || session.get::<bool, _>("coverage_incomplete")
                        || !self.request.scan.final_batch
                        || !self.request.scan.reached_end
                        || self.coverage_incomplete
                        || !self.request.posts.is_empty())
                {
                    return Err(Error::refused(
                        Refusal::ListCheckpointDiffers,
                        "A retained scan only accepts final proof or an explicit discovery restart.",
                    ));
                }
                (session, retained)
            } else {
                sqlx::query(include_str!("../../sql/compact/discovery/discovery_8.sql"))
                    .bind(&self.now)
                    .bind(previous_scan)
                    .execute(&mut **transaction)
                    .await
                    .map_err(database_error)?;
                let scan = start_scan(
                    transaction,
                    self.profile_id,
                    &self.config,
                    &self.config_digest,
                    self.mode,
                    &self.now,
                )
                .await?;
                let session =
                    sqlx::query(include_str!("../../sql/compact/discovery/discovery_9.sql"))
                        .bind(self.request.run_id)
                        .bind(scan)
                        .bind(self.job_id)
                        .fetch_one(&mut **transaction)
                        .await
                        .map_err(database_error)?;
                if self.post_skip_contract.is_some() {
                    crate::reopened_posts::rest(transaction, self.job_id, self.request.run_id)
                        .await?;
                }
                reactivate_older_deferrals(transaction, self.job_id, self.request.run_id).await?;
                sqlx::query(include_str!("../../sql/compact/discovery/discovery_10.sql"))
                    .bind(scan)
                    .bind(self.job_id)
                    .execute(&mut **transaction)
                    .await
                    .map_err(database_error)?;
                if self.restart {
                    record_job(transaction, self.agent_id, "job.discovery_restart", self.job_id, json!({"run_id": self.request.run_id, "fence_generation": self.request.fence_generation, "previous_scan_id":previous_scan,"scan_id":scan}))
                .await?;
                }
                (session, false)
            }
        } else {
            if self.restart {
                return Err(Error::refused(
                    Refusal::ListCheckpointDiffers,
                    "Discovery restart requires an open retained checkpoint.",
                ));
            }
            let scan = start_scan(
                transaction,
                self.profile_id,
                &self.config,
                &self.config_digest,
                self.mode,
                &self.now,
            )
            .await?;
            let session = sqlx::query(include_str!("../../sql/compact/discovery/discovery_11.sql"))
                .bind(self.job_id)
                .bind(self.request.run_id)
                .bind(scan)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?;
            // First, because the next one leaves these posts as they are.
            crate::reopened_posts::adopt(transaction, self.job_id, scan).await?;
            adopt_pending_source_posts(
                transaction,
                self.job_id,
                scan,
                self.profile_id,
                self.ownership_skips,
                self.post_skip_contract == Some(2),
            )
            .await?;
            if self.post_skip_contract.is_some() {
                apply_remembered_acquisition_skips(transaction, self.job_id, scan).await?;
            }
            (session, false)
        };
        let scan_id: i64 = session.get("scan_id");
        let actual_mode: String =
            sqlx::query_scalar(include_str!("../../sql/compact/discovery/discovery_12.sql"))
                .bind(scan_id)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?;
        if actual_mode != self.mode {
            return Err(Error::refused(
                Refusal::ListKindDiffers,
                "Discovery mode conflicts with this scan generation.",
            ));
        }
        if retained {
            let required = if self.mode == "full_rescan" {
                2_i64
            } else {
                1_i64
            };
            let proven: bool = sqlx::query_scalar(include_str!(
                "../../sql/compact/discovery/retained_finalization_ready.sql"
            ))
            .bind(self.job_id)
            .bind(scan_id)
            .bind(required)
            .bind(self.pass)
            .fetch_one(&mut **transaction)
            .await
            .map_err(database_error)?;
            if !proven {
                return Err(Error::refused(
                    Refusal::ListCheckpointDiffers,
                    "The retained scan has no complete proof for this pass.",
                ));
            }
        }
        Ok((scan_id, retained))
    }

    /// A pass takes its batches in order. A second one begins only after the first is done.
    pub(super) async fn enter_pass(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        scan_id: i64,
    ) -> Result<()> {
        let old_pass = sqlx::query(include_str!("../../sql/compact/discovery/discovery_13.sql"))
            .bind(self.job_id)
            .bind(scan_id)
            .bind(self.pass)
            .fetch_optional(&mut **transaction)
            .await
            .map_err(database_error)?;
        let scan_pass = if let Some(previous) = old_pass {
            if previous.get::<Option<Uuid>, _>("reload_id") != self.request.scan.reload_id {
                return Err(Error::refused(
                    Refusal::ListOutOfOrder,
                    "Discovery reload identity conflicts with this pass.",
                ));
            }
            if previous.get::<bool, _>("discovery_closed") {
                return Err(Error::refused(
                    Refusal::ListOutOfOrder,
                    "Discovery pass is already closed.",
                ));
            }
            previous
        } else {
            if self.pass == 2 {
                let first =
                    sqlx::query(include_str!("../../sql/compact/discovery/discovery_14.sql"))
                        .bind(self.job_id)
                        .bind(scan_id)
                        .fetch_optional(&mut **transaction)
                        .await
                        .map_err(database_error)?
                        .ok_or_else(|| {
                            Error::refused(
                                Refusal::ListOutOfOrder,
                                "Full-scan pass one is not durably complete.",
                            )
                        })?;
                if self.mode != "full_rescan"
                    || !first.get::<bool, _>("reached_end")
                    || first.get::<Option<Uuid>, _>("reload_id") == self.request.scan.reload_id
                {
                    return Err(Error::refused(
                        Refusal::ListOutOfOrder,
                        "Full-scan passes require a stable first bottom and independent reload identities.",
                    ));
                }
            }
            sqlx::query(include_str!("../../sql/compact/discovery/discovery_15.sql"))
                .bind(self.job_id)
                .bind(scan_id)
                .bind(self.pass)
                .bind(self.request.scan.reload_id)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?
        };
        if scan_pass
            .get::<i32, _>("last_batch_sequence")
            .checked_add(1)
            != Some(self.batch)
        {
            return Err(Error::refused(
                Refusal::ListOutOfOrder,
                "Discovery batches must be contiguous.",
            ));
        }
        Ok(())
    }

    /// Keep what the list shows of one post, and tell the app what to do with it.
    pub(super) async fn accept(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        scan_id: i64,
        post: &PostDiscovery,
    ) -> Result<AcceptedPost> {
        let membership = post
            .membership_state
            .ok_or_else(|| Error::invalid("Membership state is required."))?;
        let previous = sqlx::query(include_str!(
            "../../sql/compact/discovery/existing_source_post.sql"
        ))
        .bind(self.profile_id)
        .bind(self.job_id)
        .bind(&post.shortcode)
        .bind(self.ownership_skips)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(database_error)?;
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
            && publication.is_some_and(|instant| instant <= self.cutoff)
        {
            AcceptedPostDisposition::KnownTerminal
        } else if previous.is_none() {
            AcceptedPostDisposition::New
        } else {
            AcceptedPostDisposition::KnownPending
        };
        let post_id: i64 =
            sqlx::query_scalar(include_str!("../../sql/compact/discovery/discovery_16.sql"))
                .bind(self.profile_id)
                .bind(&post.shortcode)
                .bind(&post.canonical_url)
                .bind(post.position as i32)
                .bind(scan_id)
                .bind(&self.now)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?;
        if self.pass == 1 {
            sqlx::query(include_str!("../../sql/compact/discovery/discovery_17.sql"))
                .bind(scan_id)
                .bind(post_id)
                .bind(post.position as i32)
                .bind(post.pin_state.as_str())
                .bind(i32::from(previous.is_none()))
                .bind(&self.now)
                .execute(&mut **transaction)
                .await
                .map_err(database_error)?;
        }
        sqlx::query(include_str!("../../sql/compact/discovery/discovery_18.sql"))
            .bind(self.job_id)
            .bind(scan_id)
            .bind(self.pass)
            .bind(post_id)
            .bind(&post.shortcode)
            .bind(post.position as i32)
            .bind(post.pin_state.as_str())
            .bind(membership.as_str())
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?;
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
            && sqlx::query_scalar(include_str!("../../sql/compact/discovery/discovery_19.sql"))
                .bind(self.profile_id)
                .bind(post_id)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?;
        sqlx::query(include_str!(
            "../../sql/compact/discovery/upsert_job_post_state.sql"
        ))
        .bind(self.job_id)
        .bind(scan_id)
        .bind(post_id)
        .bind(post.position as i32)
        .bind(disposition.as_str())
        .bind(frontier)
        .bind(state)
        .bind(if verified { "verified" } else { "unresolved" })
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
        if disposition == AcceptedPostDisposition::KnownTerminal {
            let instant = publication
                .ok_or_else(|| Error::broken("Historical publication is unavailable."))?;
            sqlx::query(include_str!("../../sql/compact/discovery/discovery_20.sql"))
                .bind(instant)
                .bind(self.config.publication_date(&instant)?)
                .bind(self.job_id)
                .bind(post_id)
                .execute(&mut **transaction)
                .await
                .map_err(database_error)?;
        }
        Ok(AcceptedPost {
            post_id,
            shortcode: post.shortcode.clone(),
            disposition,
            frontier_member: frontier,
        })
    }

    pub(super) async fn remember_skips(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        scan_id: i64,
    ) -> Result<()> {
        if self.post_skip_contract.is_some() {
            apply_remembered_acquisition_skips(transaction, self.job_id, scan_id).await?;
        }
        Ok(())
    }

    pub(super) async fn advance(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        scan_id: i64,
    ) -> Result<()> {
        sqlx::query(include_str!("../../sql/compact/discovery/discovery_21.sql"))
            .bind(self.batch)
            .bind(self.request.scan.reached_end)
            .bind(self.coverage_incomplete)
            .bind(self.job_id)
            .bind(scan_id)
            .bind(self.pass)
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?;
        sqlx::query(include_str!("../../sql/compact/discovery/discovery_22.sql"))
            .bind(self.batch)
            .bind(self.request.scan.reached_end)
            .bind(self.coverage_incomplete)
            .bind(self.job_id)
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?;
        Ok(())
    }

    /// The last batch of a pass. The reading closes only when it proves that nothing is missing.
    pub(super) async fn close(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        scan_id: i64,
        retained: bool,
    ) -> Result<DiscoveryResponseScanState> {
        let blocked: bool = sqlx::query_scalar(include_str!(
            "../../sql/compact/discovery/finalization_blocked.sql"
        ))
        .bind(self.job_id)
        .bind(self.pass)
        .fetch_one(&mut **transaction)
        .await
        .map_err(database_error)?;
        if blocked {
            return Err(Error::refused(
                Refusal::ListUnfinished,
                "Discovery still has unresolved primary membership or coverage.",
            ));
        }
        let total: i64 =
            sqlx::query_scalar(include_str!("../../sql/compact/discovery/discovery_23.sql"))
                .bind(self.job_id)
                .bind(scan_id)
                .bind(self.pass)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?;
        let ceiling = self.config.as_value()["run"]["scan_post_limit"]
            .as_i64()
            .ok_or_else(|| Error::broken("Pinned scan policy is invalid."))?;
        if ceiling > 0 && total >= ceiling {
            return Err(Error::refused(
                Refusal::ListLimited,
                "Discovery at the hard scan ceiling cannot close or commit a frontier.",
            ));
        }
        if matches!(self.mode, "bootstrap" | "full_rescan") && !self.request.scan.reached_end {
            return Err(Error::refused(
                Refusal::ListUnfinished,
                "Complete discovery requires a trustworthy grid bottom.",
            ));
        }
        let may_stop = if self.mode != "head" || self.request.scan.reached_end {
            true
        } else if let Some(coverage) = &self.coverage {
            coverage
                .may_stop(transaction, self.job_id, scan_id, self.pass)
                .await?
        } else {
            trusted_head_boundary(
                transaction,
                self.job_id,
                scan_id,
                self.pass,
                self.profile_id,
                &self.config,
            )
            .await?
        };
        if !may_stop {
            return Err(Error::refused(
                Refusal::ListUnfinished,
                "Head discovery did not prove its committed frontier.",
            ));
        }
        let shortcodes = if self.mode == "full_rescan" {
            let unclassified: bool =
                sqlx::query_scalar(include_str!("../../sql/compact/discovery/discovery_24.sql"))
                    .bind(self.job_id)
                    .bind(scan_id)
                    .bind(self.pass)
                    .fetch_one(&mut **transaction)
                    .await
                    .map_err(database_error)?;
            if unclassified {
                return Err(Error::refused(
                    Refusal::ListUnfinished,
                    "Full-scan publication boundaries are not fully inspected.",
                ));
            }
            sqlx::query_scalar::<_, String>(include_str!(
                "../../sql/compact/discovery/discovery_25.sql"
            ))
            .bind(self.job_id)
            .bind(scan_id)
            .bind(self.pass)
            .bind(self.cutoff)
            .fetch_all(&mut **transaction)
            .await
            .map_err(database_error)?
        } else {
            sqlx::query_scalar::<_, String>(include_str!(
                "../../sql/compact/discovery/discovery_26.sql"
            ))
            .bind(self.job_id)
            .bind(scan_id)
            .bind(self.pass)
            .fetch_all(&mut **transaction)
            .await
            .map_err(database_error)?
        };
        let count = i32::try_from(shortcodes.len())
            .map_err(|_| Error::broken("Discovery evidence exceeds its durable bound."))?;
        let hash = canonical::sha256(&shortcodes)?;
        sqlx::query(include_str!("../../sql/compact/discovery/discovery_27.sql"))
            .bind(count)
            .bind(&hash)
            .bind(self.job_id)
            .bind(scan_id)
            .bind(self.pass)
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?;
        if self.mode == "full_rescan" && self.pass == 1 {
            return Ok(DiscoveryResponseScanState::ReloadRequired);
        }
        if self.mode == "full_rescan" {
            let first = sqlx::query(include_str!("../../sql/compact/discovery/discovery_28.sql"))
                .bind(self.job_id)
                .bind(scan_id)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?;
            if !first.get::<bool, _>("discovery_closed")
                || !first.get::<bool, _>("reached_end")
                || first.get::<Option<i32>, _>("canonical_shortcode_count") != Some(count)
                || first
                    .get::<Option<String>, _>("canonical_shortcode_sha256")
                    .as_deref()
                    != Some(hash.as_str())
            {
                return Err(Error::refused(
                    Refusal::ListChanged,
                    "Full-scan passes did not produce the same eligible post set.",
                ));
            }
        }
        sqlx::query(include_str!("../../sql/compact/discovery/discovery_29.sql"))
            .bind(self.job_id)
            .execute(&mut **transaction)
            .await
            .map_err(database_error)?;
        if retained {
            restore_retained_scan(transaction, scan_id).await?;
        }
        Ok(DiscoveryResponseScanState::Closed)
    }
}
