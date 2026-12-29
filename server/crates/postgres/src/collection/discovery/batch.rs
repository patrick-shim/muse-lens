//! One batch of a profile's list: which reading of the list it belongs to, its posts, and
//! whether the reading is complete with it.
mod pass;
mod posts;
use super::{frontier::trusted_head_boundary, restore_retained_scan};
use crate::{
    base::leases::{self, LeaseIdentity},
    collection::{
        covered_posts::{ProfileCoverage, negotiated},
        run_contracts::{ownership_skip_enabled, post_skip_contract},
    },
    database_error,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    base::{canonical, refusals::Refusal},
    contracts::discovery::*,
    setup::configuration::ValidatedConfiguration,
};
use sqlx::{Postgres, Row, Transaction};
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
        let context = sqlx::query(include_str!(
            "../../../sql/compact/discovery/discovery_4.sql"
        ))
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
        let bootstrap: Option<String> = sqlx::query_scalar(include_str!(
            "../../../sql/compact/discovery/discovery_5.sql"
        ))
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

    pub(super) async fn advance(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        scan_id: i64,
    ) -> Result<()> {
        sqlx::query(include_str!(
            "../../../sql/compact/discovery/discovery_21.sql"
        ))
        .bind(self.batch)
        .bind(self.request.scan.reached_end)
        .bind(self.coverage_incomplete)
        .bind(self.job_id)
        .bind(scan_id)
        .bind(self.pass)
        .execute(&mut **transaction)
        .await
        .map_err(database_error)?;
        sqlx::query(include_str!(
            "../../../sql/compact/discovery/discovery_22.sql"
        ))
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
            "../../../sql/compact/discovery/finalization_blocked.sql"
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
        let total: i64 = sqlx::query_scalar(include_str!(
            "../../../sql/compact/discovery/discovery_23.sql"
        ))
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
            let unclassified: bool = sqlx::query_scalar(include_str!(
                "../../../sql/compact/discovery/discovery_24.sql"
            ))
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
                "../../../sql/compact/discovery/discovery_25.sql"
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
                "../../../sql/compact/discovery/discovery_26.sql"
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
        sqlx::query(include_str!(
            "../../../sql/compact/discovery/discovery_27.sql"
        ))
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
            let first = sqlx::query(include_str!(
                "../../../sql/compact/discovery/discovery_28.sql"
            ))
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
        sqlx::query(include_str!(
            "../../../sql/compact/discovery/discovery_29.sql"
        ))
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
