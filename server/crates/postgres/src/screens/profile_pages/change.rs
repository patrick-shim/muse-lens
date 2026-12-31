//! What every change of a profile on `/web/v1` has in common: who asks, one answer for one
//! request, the version that the page showed, and the audit.
use super::one;
use crate::{
    base::{
        audit::{Actor, AuditEvent, record},
        idempotency::{self, MutationIdentity, ReplayDecoration},
    },
    database_error,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, ErrorKind, Result,
    base::{canonical, security::hash_token},
    contracts::web::{Profile, ProfileState},
    services::web_views::{Caller, Change, ChangeOutcome},
};
use serde_json::Value;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

/// The answer that this request got before, or the change to make now.
pub(super) enum Begun<'a> {
    Answered(ChangeOutcome),
    Fresh(Work<'a>),
}

/// One change: its transaction, and the request that it answers.
pub(super) struct Work<'a> {
    pub(super) transaction: Transaction<'static, Postgres>,
    pub(super) change: Change<'a>,
    pub(super) actor: Actor<'a>,
    caller: Uuid,
    operation: &'static str,
    digest: Vec<u8>,
}

impl<'a> Work<'a> {
    pub(super) async fn begin(
        pool: &PgPool,
        change: Change<'a>,
        operation: &'static str,
        content: Value,
    ) -> Result<Begun<'a>> {
        let mut transaction = pool.begin().await.map_err(database_error)?;
        let caller = match change.caller {
            Caller::Session(token) => sqlx::query_scalar(
                "SELECT id FROM library.clients WHERE kind='admin_session' AND token_sha256=$1
                 AND revoked_at IS NULL AND expires_at>clock_timestamp()",
            )
            .bind(hash_token(token)),
            Caller::App(id) => sqlx::query_scalar(
                "SELECT id FROM library.clients WHERE kind='desktop' AND id=$1
                 AND enabled AND revoked_at IS NULL",
            )
            .bind(id),
        };
        let caller: Uuid = caller
            .fetch_optional(&mut *transaction)
            .await
            .map_err(database_error)?
            .ok_or_else(|| Error::unauthorized("Sign in required."))?;
        let work = Self {
            transaction,
            change,
            actor: Actor {
                kind: match change.caller {
                    Caller::Session(_) => "admin",
                    Caller::App(_) => "agent",
                },
                id: change.actor,
            },
            caller,
            operation,
            digest: canonical::request_digest(operation, &content)?,
        };
        work.answered_before().await
    }

    async fn answered_before(mut self) -> Result<Begun<'a>> {
        let identity = MutationIdentity {
            agent_id: self.caller,
            request_id: self.change.request_id,
            operation: self.operation,
            request_sha256: &self.digest,
        };
        let earlier =
            idempotency::load(&mut self.transaction, &identity, ReplayDecoration::Exact).await?;
        let Some(replay) = earlier else {
            return Ok(Begun::Fresh(self));
        };
        self.transaction.commit().await.map_err(database_error)?;
        let profile = serde_json::from_value(replay.body)
            .map_err(|_| Error::conflict("Stored idempotency response is invalid."))?;
        Ok(Begun::Answered(ChangeOutcome::Done(Box::new(profile))))
    }

    /// Locks the profile table and compares the version that the page showed.
    pub(super) async fn present(&mut self, id: i64, version: i64) -> Result<Shown> {
        sqlx::query(crate::profiles::configurations::statements::LOCK_PROFILES)
            .execute(&mut *self.transaction)
            .await
            .map_err(database_error)?;
        let row = sqlx::query(
            "SELECT coalesce(download_folder_name,'') AS folder,enabled,row_version,
             coalesce(display_order,1) AS display_order,coalesce(selection_weight,1) AS selection_weight,
             overrides,archived_at FROM library.profiles
             WHERE id=$1 AND settings_updated_at IS NOT NULL AND deleted_at IS NULL FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *self.transaction)
        .await
        .map_err(database_error)?
        .ok_or_else(|| Error::not_found("The profile does not exist."))?;
        if row.get::<i64, _>("row_version") != version {
            let profile = one(&mut self.transaction, id).await?;
            return Ok(Shown::Changed(Box::new(profile)));
        }
        Ok(Shown::Same(Present {
            folder: row.get("folder"),
            enabled: row.get("enabled"),
            display_order: row.get::<i32, _>("display_order").into(),
            selection_weight: row.get::<i32, _>("selection_weight").into(),
            overrides: row.get("overrides"),
            archived: row.get::<Option<DateTime<Utc>>, _>("archived_at").is_some(),
        }))
    }

    /// For a change of its photos, which does not depend on the version that the page showed.
    pub(super) async fn in_use(&mut self, id: i64) -> Result<()> {
        match one(&mut self.transaction, id).await?.state {
            ProfileState::Archived => Err(archived()),
            ProfileState::On | ProfileState::Paused => Ok(()),
        }
    }

    pub(super) async fn noted(&mut self, action: &str, id: i64, detail: Value) -> Result<()> {
        record(
            &mut self.transaction,
            AuditEvent {
                actor_type: self.actor.kind,
                actor_id: self.actor.id,
                action,
                target_type: "profile",
                target_id: Some(&id.to_string()),
                detail,
            },
        )
        .await
    }

    /// Keeps the answer in the transaction of the change, never without it.
    pub(super) async fn finish(mut self, id: i64) -> Result<ChangeOutcome> {
        let answer = one(&mut self.transaction, id).await?;
        let identity = MutationIdentity {
            agent_id: self.caller,
            request_id: self.change.request_id,
            operation: self.operation,
            request_sha256: &self.digest,
        };
        idempotency::store(&mut self.transaction, &identity, 200, &answer).await?;
        self.transaction.commit().await.map_err(database_error)?;
        Ok(ChangeOutcome::Done(Box::new(answer)))
    }
}

/// Whether the profile still is what the page showed.
pub(super) enum Shown {
    Same(Present),
    Changed(Box<Profile>),
}

/// The settings of a profile that is locked for this change.
pub(super) struct Present {
    pub(super) folder: String,
    pub(super) enabled: bool,
    pub(super) display_order: i64,
    pub(super) selection_weight: i64,
    pub(super) overrides: Value,
    pub(super) archived: bool,
}
impl Present {
    pub(super) fn in_use(self) -> Result<Self> {
        if self.archived {
            return Err(archived());
        }
        Ok(self)
    }
}

fn archived() -> Error {
    Error::new(
        ErrorKind::Conflict,
        "profile_archived",
        "An archived profile cannot be changed.",
    )
}
