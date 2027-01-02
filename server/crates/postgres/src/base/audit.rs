//! Append-only audit events inside the caller's mutation transaction.
use muselens_core::Result;
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;
const AUDIT: &str = "INSERT INTO library.events(event_type,source_key,actor,occurred_at,detail)
 SELECT 'audit',jsonb_build_array(n)::text,$2,clock_timestamp(),jsonb_build_object('id',n,'actor_type',$1::text,
 'action',$3::text,'target_type',$4::text,'target_id',$5::text,'detail',$6::jsonb)
 FROM library.next_history_id('instagram_control.audit_events_id_seq') n";

/// Everything that is recorded. The screen of the changes has words for each of them, which a test
/// of the screens compares with this list.
const ACTIONS: &[&str] = &[
    "agent.accept",
    "agent.decline",
    "agent.enroll",
    "agent.enrollment_code.create",
    "agent.order",
    "agent.rename",
    "agent.revoke",
    "archive_check.answer",
    "archive_check.run",
    "archive_check.schedule",
    "asset.given_up_photo_taken_again",
    "asset.lost_photo_taken_again",
    "asset.unsent_bytes_replaced",
    "asset.unsubmitted_upload_adopted",
    "asset.unsubmitted_upload_initialized",
    "asset.unsubmitted_upload_recovered",
    "campaign.create",
    "campaign.skip_unfinished_profiles",
    "configuration.activate",
    "configuration.create",
    "configuration.save_sure",
    "configuration.save_uncertain",
    "job.cancel_request",
    "job.claim",
    "job.complete",
    "job.discovery_restart",
    "job.fail",
    "job.leave_chosen_profile",
    "job.processing_upgrade",
    "job.release",
    "job.select_queued_profile",
    "job.skip_unavailable_profile",
    "job.take_late_profile",
    "job.take_over",
    "password.change",
    "post.acquisition_skip",
    "post.ownership_skip",
    "profile.archive",
    "profile.ask_again",
    "profile.create",
    "profile.delete",
    "profile.pause",
    "profile.priority",
    "profile.reregister",
    "profile.respell",
    "profile.restore",
    "profile.resume",
    "profile.update",
    "profile.want_larger",
    "profile.want_photo",
    "server_archive.register",
    "session.login",
    "session.logout",
];

/// Who made a change: an administrator or a connected computer.
#[derive(Clone, Copy)]
pub(crate) struct Actor<'a> {
    pub(crate) kind: &'static str,
    pub(crate) id: &'a str,
}
impl<'a> Actor<'a> {
    pub(crate) fn admin(id: &'a str) -> Self {
        Self { kind: "admin", id }
    }
}
pub(crate) struct AuditEvent<'a> {
    pub(crate) actor_type: &'a str,
    pub(crate) actor_id: &'a str,
    pub(crate) action: &'a str,
    pub(crate) target_type: &'a str,
    pub(crate) target_id: Option<&'a str>,
    pub(crate) detail: Value,
}
pub(crate) async fn record(
    transaction: &mut Transaction<'_, Postgres>,
    event: AuditEvent<'_>,
) -> Result<()> {
    debug_assert!(
        ACTIONS.contains(&event.action) || event.action.starts_with("fixture_"),
        "{} is not in the list of what is recorded",
        event.action
    );
    sqlx::query(AUDIT)
        .bind(event.actor_type)
        .bind(event.actor_id)
        .bind(event.action)
        .bind(event.target_type)
        .bind(event.target_id)
        .bind(event.detail)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    Ok(())
}

/// What an app did with a job.
pub(crate) async fn record_job(
    transaction: &mut Transaction<'_, Postgres>,
    agent_id: Uuid,
    action: &str,
    job_id: Uuid,
    detail: Value,
) -> Result<()> {
    record(
        transaction,
        AuditEvent {
            actor_type: "agent",
            actor_id: &agent_id.to_string(),
            action,
            target_type: "job",
            target_id: Some(&job_id.to_string()),
            detail,
        },
    )
    .await
}
