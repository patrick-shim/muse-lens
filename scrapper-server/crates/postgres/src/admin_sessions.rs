//! Administration sessions without API signing credentials.
use super::audit::{AuditEvent, record};
use chrono::{DateTime, Utc};
use scrapper_core::control::AdminSession;
use scrapper_core::{Result, security::hash_token};
use serde_json::json;
use sqlx::{PgPool, Row};

#[derive(Clone)]
pub struct AdminSessionRepository {
    pool: PgPool,
}
impl AdminSessionRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl scrapper_core::control::AdminSessions for AdminSessionRepository {
    async fn create_admin_session(
        &self,
        username: &str,
        token: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query(super::directory_sql::LOGIN)
            .bind(hash_token(token))
            .bind(username)
            .bind(expires_at)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "admin",
                actor_id: username,
                action: "session.login",
                target_type: "admin_session",
                target_id: None,
                detail: json!({}),
            },
        )
        .await?;
        transaction.commit().await.map_err(super::database_error)
    }
    async fn admin_session(&self, token: &str) -> Result<Option<AdminSession>> {
        let row = sqlx::query(super::directory_sql::SESSION)
            .bind(hash_token(token))
            .fetch_optional(&self.pool)
            .await
            .map_err(super::database_error)?;
        Ok(row.map(|row| AdminSession {
            username: row.get("username"),
            expires_at: row.get("expires_at"),
        }))
    }
    async fn revoke_admin_session(&self, token: &str) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        if let Some(row) = sqlx::query(super::directory_sql::LOGOUT)
            .bind(hash_token(token))
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?
        {
            let username: String = row.get("username");
            record(
                &mut transaction,
                AuditEvent {
                    actor_type: "admin",
                    actor_id: &username,
                    action: "session.logout",
                    target_type: "admin_session",
                    target_id: None,
                    detail: json!({}),
                },
            )
            .await?;
        }
        transaction.commit().await.map_err(super::database_error)
    }
}
