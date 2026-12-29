//! Bounded read-only dashboard and audit capabilities for profile management.
mod statements;
use crate::base::heard::{HEARD_AT, OPEN_SINCE};
use muselens_core::services::control::{AuditRecord, Dashboard};
use muselens_core::{Error, Result};
use serde_json::Value;
use sqlx::{PgPool, Row};

#[derive(Clone)]
pub struct AdministrationReadRepository {
    pub(crate) pool: PgPool,
}
impl AdministrationReadRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl muselens_core::services::control::Administration for AdministrationReadRepository {
    async fn dashboard(&self) -> Result<Dashboard> {
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let counts = sqlx::query(statements::DASHBOARD)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let online_agents = sqlx::query_scalar(&format!(
            "SELECT count(*) FROM library.clients computer
             WHERE kind='desktop' AND enabled AND {HEARD_AT}>{OPEN_SINCE}"
        ))
        .fetch_one(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
        let jobs: Vec<Value> = sqlx::query_scalar(statements::RECENT_JOBS)
            .fetch_all(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let recent_jobs = jobs
            .into_iter()
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored dashboard metadata is invalid."))
            })
            .collect::<Result<Vec<_>>>()?;
        let dashboard = Dashboard {
            enabled_profiles: counts.get("enabled_profiles"),
            enabled_agents: counts.get("enabled_agents"),
            online_agents,
            active_jobs: counts.get("active_jobs"),
            expired_leases: counts.get("expired_leases"),
            recent_jobs,
        };
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(dashboard)
    }
    async fn recent_audit(&self, limit: i64) -> Result<Vec<AuditRecord>> {
        if !(1..=500).contains(&limit) {
            return Err(Error::invalid("The audit page bound is invalid."));
        }
        let rows: Vec<Value> = sqlx::query_scalar(statements::AUDITS)
            .bind(limit)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)?;
        rows.into_iter()
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored audit metadata is invalid."))
            })
            .collect()
    }
}
