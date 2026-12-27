//! Append-only audit events inside the caller's mutation transaction.
use scrapper_core::Result;
use serde_json::Value;
use sqlx::{Postgres, Transaction};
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
    sqlx::query(super::directory_sql::AUDIT)
        .bind(event.actor_type)
        .bind(event.actor_id)
        .bind(event.action)
        .bind(event.target_type)
        .bind(event.target_id)
        .bind(event.detail)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    Ok(())
}
