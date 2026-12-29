//! Which reading of the list a batch goes on with: one that is open, or a new one.
use super::{
    super::opening::{adopt_pending_source_posts, apply_remembered_acquisition_skips, start_scan},
    super::reactivate_older_deferrals,
    Batch,
};
use crate::{base::audit::record_job, database_error};
use chrono::{DateTime, Utc};
use muselens_core::{Error, Result, base::refusals::Refusal};
use serde_json::json;
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

impl Batch<'_> {
    /// The reading that this batch goes on with or begins, and whether it is one that an
    /// earlier run read to the end and only has to prove.
    pub(in crate::collection::discovery) async fn scan(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
    ) -> Result<(i64, bool)> {
        let old_session = sqlx::query(include_str!(
            "../../../../sql/compact/discovery/discovery_6.sql"
        ))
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
                    "../../../../sql/compact/discovery/discovery_7.sql"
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
                sqlx::query(include_str!(
                    "../../../../sql/compact/discovery/discovery_8.sql"
                ))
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
                let session = sqlx::query(include_str!(
                    "../../../../sql/compact/discovery/discovery_9.sql"
                ))
                .bind(self.request.run_id)
                .bind(scan)
                .bind(self.job_id)
                .fetch_one(&mut **transaction)
                .await
                .map_err(database_error)?;
                if self.post_skip_contract.is_some() {
                    crate::collection::reopened_posts::rest(
                        transaction,
                        self.job_id,
                        self.request.run_id,
                    )
                    .await?;
                }
                reactivate_older_deferrals(transaction, self.job_id, self.request.run_id).await?;
                sqlx::query(include_str!(
                    "../../../../sql/compact/discovery/discovery_10.sql"
                ))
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
            let session = sqlx::query(include_str!(
                "../../../../sql/compact/discovery/discovery_11.sql"
            ))
            .bind(self.job_id)
            .bind(self.request.run_id)
            .bind(scan)
            .fetch_one(&mut **transaction)
            .await
            .map_err(database_error)?;
            // First, because the next one leaves these posts as they are.
            crate::collection::reopened_posts::adopt(transaction, self.job_id, scan).await?;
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
        let actual_mode: String = sqlx::query_scalar(include_str!(
            "../../../../sql/compact/discovery/discovery_12.sql"
        ))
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
                "../../../../sql/compact/discovery/retained_finalization_ready.sql"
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
    pub(in crate::collection::discovery) async fn enter_pass(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        scan_id: i64,
    ) -> Result<()> {
        let old_pass = sqlx::query(include_str!(
            "../../../../sql/compact/discovery/discovery_13.sql"
        ))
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
                let first = sqlx::query(include_str!(
                    "../../../../sql/compact/discovery/discovery_14.sql"
                ))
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
            sqlx::query(include_str!(
                "../../../../sql/compact/discovery/discovery_15.sql"
            ))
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
}
