//! One post of a batch: known, new or left out before.
use super::{super::opening::apply_remembered_acquisition_skips, Batch};
use crate::database_error;
use chrono::{DateTime, Utc};
use muselens_core::{Error, Result, contracts::discovery::*};
use sqlx::{Postgres, Row, Transaction};

impl Batch<'_> {
    /// Keep what the list shows of one post, and tell the app what to do with it.
    pub(in crate::collection::discovery) async fn accept(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        scan_id: i64,
        post: &PostDiscovery,
    ) -> Result<AcceptedPost> {
        let membership = post
            .membership_state
            .ok_or_else(|| Error::invalid("Membership state is required."))?;
        let previous = sqlx::query(include_str!(
            "../../../../sql/compact/discovery/existing_source_post.sql"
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
        let post_id: i64 = sqlx::query_scalar(include_str!(
            "../../../../sql/compact/discovery/discovery_16.sql"
        ))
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
            sqlx::query(include_str!(
                "../../../../sql/compact/discovery/discovery_17.sql"
            ))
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
        sqlx::query(include_str!(
            "../../../../sql/compact/discovery/discovery_18.sql"
        ))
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
            && sqlx::query_scalar(include_str!(
                "../../../../sql/compact/discovery/discovery_19.sql"
            ))
            .bind(self.profile_id)
            .bind(post_id)
            .fetch_one(&mut **transaction)
            .await
            .map_err(database_error)?;
        sqlx::query(include_str!(
            "../../../../sql/compact/discovery/upsert_job_post_state.sql"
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
            sqlx::query(include_str!(
                "../../../../sql/compact/discovery/discovery_20.sql"
            ))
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

    pub(in crate::collection::discovery) async fn remember_skips(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        scan_id: i64,
    ) -> Result<()> {
        if self.post_skip_contract.is_some() {
            apply_remembered_acquisition_skips(transaction, self.job_id, scan_id).await?;
        }
        Ok(())
    }
}
