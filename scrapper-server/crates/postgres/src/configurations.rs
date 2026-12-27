//! Immutable validated configuration revisions and explicit audited activation.
#[path = "compact/configurations.rs"]
mod compact;
use super::audit::{AuditEvent, record};
use scrapper_core::control::ConfigurationRevision;
use scrapper_core::{
    Error, Result, canonical,
    configuration::{ValidatedConfiguration, upgrade_profile_overrides},
};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};

/// Return the immutable revision and whether this transaction created it.
/// The caller uses READ COMMITTED so a losing insert can see the winner.
pub(crate) async fn intern_configuration_revision(
    tx: &mut Transaction<'_, Postgres>,
    document: &ValidatedConfiguration,
    actor: &str,
    note: Option<&str>,
) -> Result<(ConfigurationRevision, bool)> {
    let digest = canonical::sha256(document.as_value())?;
    let inserted: Option<Value> = sqlx::query_scalar(compact::INTERN)
        .bind(document.as_value())
        .bind(&digest)
        .bind(actor)
        .bind(note)
        .fetch_optional(&mut **tx)
        .await
        .map_err(super::database_error)?;
    if let Some(value) = inserted {
        let revision = serde_json::from_value(value)
            .map_err(|_| Error::internal("Configuration metadata could not be returned."))?;
        return Ok((revision, true));
    }
    // This statement takes a new snapshot after a competing insert commits.
    let value: Value = sqlx::query_scalar(compact::FIND)
        .bind(&digest)
        .fetch_one(&mut **tx)
        .await
        .map_err(super::database_error)?;
    let revision = serde_json::from_value(value)
        .map_err(|_| Error::conflict("Stored configuration metadata is invalid."))?;
    Ok((revision, false))
}

#[derive(serde::Serialize)]
pub struct ProcessingConfigurationUpgrade {
    pub previous_revision_id: i64,
    pub revision_id: i64,
    pub upgraded_profile_count: i64,
}

/// What an operator may change about the active configuration in one audited step.
#[derive(Clone, Copy)]
enum Change {
    PersonProcessing,
    SaveUncertain(f64),
    SaveSure,
}
impl Change {
    fn configuration(self, active: &ValidatedConfiguration) -> Result<ValidatedConfiguration> {
        match self {
            Self::PersonProcessing => active.upgrade_person_processing(),
            Self::SaveUncertain(lower) => active.saving_uncertain_photos(lower),
            Self::SaveSure => active.saving_sure_photos(),
        }
    }
    fn overrides(self, prior: &Value) -> Result<Value> {
        match self {
            Self::PersonProcessing => upgrade_profile_overrides(prior),
            Self::SaveUncertain(_) | Self::SaveSure => Ok(prior.clone()),
        }
    }
    fn note(self) -> &'static str {
        match self {
            Self::PersonProcessing => "Current person-only processing configuration",
            Self::SaveUncertain(_) => "Also save uncertain photos",
            Self::SaveSure => "Save only photos with a person for sure",
        }
    }
    /// Work keeps the revision it began with, so another choice of photos disturbs none.
    fn waits_for_work(self) -> bool {
        matches!(self, Self::PersonProcessing)
    }
    fn action(self) -> &'static str {
        match self {
            Self::PersonProcessing => "configuration.processing_upgrade",
            Self::SaveUncertain(_) => "configuration.save_uncertain",
            Self::SaveSure => "configuration.save_sure",
        }
    }
}

/// Work for a profile could not start if its own values did not fit the configuration.
fn fits(configuration: &ValidatedConfiguration, overrides: &Value, profile: &str) -> Result<()> {
    configuration.merge(overrides).map(drop).map_err(|_| {
        Error::conflict(&format!(
            "The settings of {profile} do not fit the configuration for new work."
        ))
    })
}
/// The same for all profiles that can get work. The caller holds the lock of the settings.
async fn fits_profiles(
    tx: &mut Transaction<'_, Postgres>,
    configuration: &ValidatedConfiguration,
) -> Result<()> {
    let profiles: Vec<(String, Value)> = sqlx::query_as(compact::OWN_VALUES)
        .fetch_all(&mut **tx)
        .await
        .map_err(super::database_error)?;
    for (name, overrides) in profiles {
        fits(configuration, &overrides, &format!("@{name}"))?;
    }
    Ok(())
}
/// The caller holds the lock of the profile settings.
pub(crate) async fn fits_active(
    tx: &mut Transaction<'_, Postgres>,
    overrides: &Value,
) -> Result<()> {
    let active: Option<Value> = sqlx::query_scalar(compact::ACTIVE_DOCUMENT)
        .fetch_optional(&mut **tx)
        .await
        .map_err(super::database_error)?;
    let Some(active) = active else { return Ok(()) };
    let active = ValidatedConfiguration::new(active)?;
    // New work refuses an older one anyway.
    if active.is_current() {
        fits(&active, overrides, "this profile")?;
    }
    Ok(())
}
/// Profile administration takes this lock before locking any settings row.
async fn lock_table(tx: &mut Transaction<'_, Postgres>) -> Result<()> {
    sqlx::query(compact::LOCK)
        .execute(&mut **tx)
        .await
        .map_err(super::database_error)?;
    Ok(())
}
async fn lock_profile_settings(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<Vec<sqlx::postgres::PgRow>> {
    lock_table(tx).await?;
    sqlx::query(compact::PROFILES)
        .fetch_all(&mut **tx)
        .await
        .map_err(super::database_error)
}
async fn lock_active(tx: &mut Transaction<'_, Postgres>) -> Result<Option<sqlx::postgres::PgRow>> {
    sqlx::query(compact::CURRENT)
        .fetch_optional(&mut **tx)
        .await
        .map_err(super::database_error)
}

#[derive(Clone)]
pub struct ConfigurationRepository {
    pool: PgPool,
}
impl ConfigurationRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    pub async fn upgrade_person_configuration(
        &self,
        expected_revision_id: i64,
        actor: &str,
    ) -> Result<ProcessingConfigurationUpgrade> {
        self.change_active(expected_revision_id, actor, Change::PersonProcessing)
            .await
    }
    /// From now on also save photos whose score is at least `lower`, as uncertain. Earlier
    /// revisions stay. Activating the previous one goes back.
    pub async fn save_uncertain_photos(
        &self,
        expected_revision_id: i64,
        actor: &str,
        lower: f64,
    ) -> Result<ProcessingConfigurationUpgrade> {
        self.change_active(expected_revision_id, actor, Change::SaveUncertain(lower))
            .await
    }
    /// The way back from `save_uncertain_photos`.
    pub async fn save_sure_photos(
        &self,
        expected_revision_id: i64,
        actor: &str,
    ) -> Result<ProcessingConfigurationUpgrade> {
        self.change_active(expected_revision_id, actor, Change::SaveSure)
            .await
    }
    async fn change_active(
        &self,
        expected_revision_id: i64,
        actor: &str,
        change: Change,
    ) -> Result<ProcessingConfigurationUpgrade> {
        let mut tx = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL READ COMMITTED")
            .execute(&mut *tx)
            .await
            .map_err(super::database_error)?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(super::jobs::BROWSER_LOCK)
            .execute(&mut *tx)
            .await
            .map_err(super::database_error)?;
        if change.waits_for_work() {
            let busy: bool = sqlx::query_scalar(compact::BUSY)
                .fetch_one(&mut *tx)
                .await
                .map_err(super::database_error)?;
            if busy {
                return Err(Error::conflict(
                    "Active work blocks processing configuration activation.",
                ));
            }
        }
        let active = lock_active(&mut tx)
            .await?
            .ok_or_else(|| Error::conflict("An active configuration is required."))?;
        let old_id: i64 = active.get("revision_id");
        if old_id != expected_revision_id {
            return Err(Error::conflict(
                "Active configuration changed before processing upgrade.",
            ));
        }
        let old = ValidatedConfiguration::new(active.get("document"))?;
        let current = change.configuration(&old)?;
        let (revision, _) =
            intern_configuration_revision(&mut tx, &current, actor, Some(change.note())).await?;
        let id = revision.id;
        let mut changed = 0;
        for profile in lock_profile_settings(&mut tx).await? {
            let prior: Value = profile.get("overrides");
            let next = change.overrides(&prior)?;
            if prior == next {
                continue;
            }
            let profile_id: i64 = profile.get("profile_id");
            sqlx::query(compact::UPGRADE)
                .bind(&next)
                .bind(actor)
                .bind(profile_id)
                .execute(&mut *tx)
                .await
                .map_err(super::database_error)?;
            record(
                &mut tx,
                AuditEvent {
                    actor_type: "admin",
                    actor_id: actor,
                    action: "profile.processing_upgrade",
                    target_type: "profile",
                    target_id: Some(&profile_id.to_string()),
                    detail: json!({"previous_overrides":prior,"overrides":next}),
                },
            )
            .await?;
            changed += 1;
        }
        fits_profiles(&mut tx, &current).await?;
        sqlx::query(compact::ACTIVATE)
            .bind(id)
            .bind(actor)
            .execute(&mut *tx)
            .await
            .map_err(super::database_error)?;
        record(&mut tx,AuditEvent{actor_type:"admin",actor_id:actor,action:change.action(),target_type:"config_revision",target_id:Some(&id.to_string()),detail:json!({"previous_revision_id":old_id,"revision_id":id,"upgraded_profile_count":changed})}).await?;
        tx.commit().await.map_err(super::database_error)?;
        Ok(ProcessingConfigurationUpgrade {
            previous_revision_id: old_id,
            revision_id: id,
            upgraded_profile_count: changed,
        })
    }
}
#[async_trait::async_trait]
impl scrapper_core::control::Configurations for ConfigurationRepository {
    async fn list_config_revisions(&self) -> Result<Vec<ConfigurationRevision>> {
        let rows: Vec<Value> = sqlx::query_scalar(compact::LIST)
            .fetch_all(&self.pool)
            .await
            .map_err(super::database_error)?;
        rows.into_iter()
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored configuration metadata is invalid."))
            })
            .collect()
    }
    async fn create_config_revision(
        &self,
        document: &ValidatedConfiguration,
        actor: &str,
        note: Option<&str>,
    ) -> Result<ConfigurationRevision> {
        if !document.is_current() {
            return Err(Error::invalid(
                "New configuration revisions require current person-only settings.",
            ));
        }
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL READ COMMITTED")
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let (revision, created) =
            intern_configuration_revision(&mut transaction, document, actor, note).await?;
        if created {
            record(
                &mut transaction,
                AuditEvent {
                    actor_type: "admin",
                    actor_id: actor,
                    action: "configuration.create",
                    target_type: "config_revision",
                    target_id: Some(&revision.id.to_string()),
                    detail: json!({"sha256":revision.document_sha256,"revision_no":revision.revision_no}),
                },
            )
            .await?;
        }
        transaction.commit().await.map_err(super::database_error)?;
        Ok(revision)
    }
    async fn activate_config(&self, revision_id: i64, actor: &str) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        // First, as in every claim, change and deletion.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(super::jobs::BROWSER_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        lock_active(&mut transaction).await?;
        let document: Option<Value> = sqlx::query_scalar(compact::DOCUMENT)
            .bind(revision_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let document = ValidatedConfiguration::new(
            document.ok_or_else(|| Error::not_found("Configuration revision does not exist."))?,
        )?;
        lock_table(&mut transaction).await?;
        fits_profiles(&mut transaction, &document).await?;
        sqlx::query(compact::ACTIVATE)
            .bind(revision_id)
            .bind(actor)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        record(
            &mut transaction,
            AuditEvent {
                actor_type: "admin",
                actor_id: actor,
                action: "configuration.activate",
                target_type: "config_revision",
                target_id: Some(&revision_id.to_string()),
                detail: json!({}),
            },
        )
        .await?;
        transaction.commit().await.map_err(super::database_error)
    }
}
