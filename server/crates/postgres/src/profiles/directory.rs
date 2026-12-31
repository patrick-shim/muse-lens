//! Profile administration and read-only claim-eligible client catalog.
pub(crate) mod statements;
use crate::base::audit::{Actor, AuditEvent, record};
use chrono::{DateTime, Utc};
use muselens_core::services::control::{
    NewProfile, ProfileDeletionCandidate, ProfileDeletionPlan, ProfileRecord, ProfileSelection,
    ProfileSettings, validate_profile_selection,
};
use muselens_core::{
    Error, ErrorKind, Result,
    contracts::{
        Validate,
        agents::{AgentProfileChoice, AgentProfilesQuery, AgentProfilesResponse},
    },
    names::profiles::{
        folder_identity, normalize_folder, normalize_username, validate_folder_component,
        validate_new_profile_folder, validate_profile_folder,
    },
    setup::configuration::validate_profile_overrides,
};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

#[derive(Clone)]
pub struct ProfileRepository {
    pub(crate) pool: PgPool,
}
impl ProfileRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
#[async_trait::async_trait]
impl muselens_core::services::control::Profiles for ProfileRepository {
    async fn list_agent_profiles(
        &self,
        agent_id: Uuid,
        query: &AgentProfilesQuery,
    ) -> Result<AgentProfilesResponse> {
        query.validate()?;
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ,READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let mut after = query.after_profile_id;
        let mut profiles = Vec::new();
        let mut inspected = 0usize;
        loop {
            let batch = 256usize.min(10000 - inspected);
            if batch == 0 {
                return Err(Error::unavailable(
                    "Profile catalog validation exceeded its bounded source scan.",
                ));
            }
            let rows = sqlx::query(statements::ELIGIBLE)
                .bind(after)
                .bind(&query.search)
                .bind(batch as i64)
                .fetch_all(&mut *transaction)
                .await
                .map_err(crate::database_error)?;
            inspected += rows.len();
            for row in &rows {
                let id: i64 = row.get("id");
                if id <= after {
                    return Err(Error::broken("Profile catalog ordering is invalid."));
                }
                after = id;
                let username: String = row.get("username");
                let folder: String = row.get("folder");
                if validate_folder_component(&folder).is_ok()
                    && normalize_username(&username).is_ok_and(|normalized| normalized == username)
                {
                    // An old record can hold the other Unicode form. The label is optional,
                    // and one such label must not make apps refuse the whole page.
                    let folder = validate_profile_folder(&folder).is_ok().then_some(folder);
                    profiles.push(AgentProfileChoice {
                        id,
                        username,
                        folder,
                    });
                    if profiles.len() > query.limit as usize {
                        break;
                    }
                }
            }
            if profiles.len() > query.limit as usize || rows.len() < batch {
                break;
            }
            if inspected >= 10000 {
                return Err(Error::unavailable(
                    "Profile catalog validation exceeded its bounded source scan.",
                ));
            }
        }
        let more = profiles.len() > query.limit as usize;
        profiles.truncate(query.limit as usize);
        let cursor = if more {
            profiles.last().map(|profile| profile.id)
        } else {
            None
        };
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(AgentProfilesResponse {
            agent_id,
            profiles,
            next_after_profile_id: cursor,
        })
    }
    async fn list_profiles(&self) -> Result<Vec<ProfileRecord>> {
        let rows: Vec<Value> = sqlx::query_scalar(statements::LIST)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)?;
        rows.into_iter()
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|_| Error::conflict("Stored profile metadata is invalid."))
            })
            .collect()
    }
    async fn create_profile(&self, input: NewProfile<'_>, actor: &str) -> Result<i64> {
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        let id = create_in(&mut transaction, input, Actor::admin(actor)).await?;
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(id)
    }
    async fn update_profile_settings(
        &self,
        profile_id: i64,
        input: ProfileSettings<'_>,
        actor: &str,
    ) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        update_in(&mut transaction, profile_id, input, Actor::admin(actor)).await?;
        transaction.commit().await.map_err(crate::database_error)
    }
    async fn archive_profile(&self, profile_id: i64, actor: &str) -> Result<()> {
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        archive_in(&mut transaction, profile_id, Actor::admin(actor)).await?;
        transaction.commit().await.map_err(crate::database_error)
    }
    async fn plan_profile_deletion(
        &self,
        selection: &[ProfileSelection],
    ) -> Result<ProfileDeletionPlan> {
        validate_profile_selection(selection)?;
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ,READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let plan = deletion_plan(&mut transaction, selection, false).await?;
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(plan)
    }
    async fn delete_profiles(&self, selection: &[ProfileSelection], actor: &str) -> Result<u64> {
        validate_profile_selection(selection)?;
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        // Match claim scheduling's outer lock before any selected row lock.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(crate::base::expiry::BROWSER_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        // Profile edits/create already take this lock before source/settings rows.
        sqlx::query(crate::profiles::configurations::statements::LOCK_PROFILES)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let plan = deletion_plan(&mut transaction, selection, true).await?;
        if !plan.can_delete() {
            return Err(Error::conflict(
                "Selected profiles have unfinished work; resolve those jobs before deleting their registrations.",
            ));
        }
        let ids: Vec<i64> = plan.profiles.iter().map(|profile| profile.id).collect();
        let changed = sqlx::query(statements::DELETE)
            .bind(actor)
            .bind(&ids)
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?
            .rows_affected();
        if changed != selection.len() as u64 {
            return Err(Error::conflict(
                "The managed profile selection changed; reload it before deleting.",
            ));
        }
        for profile in plan.profiles {
            record(&mut transaction, AuditEvent {
                actor_type: "admin", actor_id: actor, action: "profile.delete", target_type: "profile",
                target_id: Some(&profile.id.to_string()), detail: json!({"username":profile.username,"previous_row_version":profile.row_version,"registration_only":true}),
            }).await?;
        }
        transaction.commit().await.map_err(crate::database_error)?;
        Ok(changed)
    }
}
pub(crate) async fn create_in(
    transaction: &mut Transaction<'_, Postgres>,
    input: NewProfile<'_>,
    actor: Actor<'_>,
) -> Result<i64> {
    let username = normalize_username(input.username)?;
    let folder = normalize_folder(input.folder)?;
    if !(1..=1000).contains(&input.selection_weight) {
        return Err(Error::invalid(
            "Profile selection weight is outside its bound.",
        ));
    }
    sqlx::query(crate::profiles::configurations::statements::LOCK_PROFILES)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let retained = sqlx::query(statements::RETAINED)
        .bind(&username)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    if let Some(retained) = retained {
        if retained
            .get::<Option<DateTime<Utc>>, _>("deleted_at")
            .is_none()
        {
            return Err(Error::new(
                ErrorKind::Conflict,
                "profile_exists",
                "The profile already exists or is externally managed.",
            ));
        }
        let id: i64 = retained.get("id");
        let retained_folder: Option<String> = retained.get("folder");
        let folder = retained_folder
            .as_deref()
            .filter(|old| {
                *old == input.folder || muselens_core::services::web_views::composed(old) == folder
            })
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::Conflict,
                    "folder_retained",
                    "Re-register this profile with its retained archive folder.",
                )
            })?;
        ensure_unique_folder(transaction, folder, Some(id)).await?;
        sqlx::query(statements::RESTORE)
            .bind(input.enabled)
            .bind(input.selection_weight as i32)
            .bind(actor.id)
            .bind(id)
            .execute(&mut **transaction)
            .await
            .map_err(crate::database_error)?;
        record(transaction, AuditEvent {
                actor_type: actor.kind, actor_id: actor.id, action: "profile.reregister", target_type: "profile",
                target_id: Some(&id.to_string()), detail: json!({"username":username,"folder":folder,"previous_row_version":retained.get::<i64,_>("row_version")}),
            }).await?;
        return Ok(id);
    }
    validate_new_profile_folder(input.folder)?;
    let folder = input.folder;
    ensure_unique_folder(transaction, folder, None).await?;
    let now = Utc::now().to_rfc3339();
    let id: i64 = sqlx::query_scalar(statements::CREATE)
        .bind(&username)
        .bind(folder)
        .bind(now)
        .fetch_one(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(statements::INITIALIZE)
        .bind(id)
        .bind(input.enabled)
        .bind(input.selection_weight as i32)
        .bind(actor.id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    record(
        transaction,
        AuditEvent {
            actor_type: actor.kind,
            actor_id: actor.id,
            action: "profile.create",
            target_type: "profile",
            target_id: Some(&id.to_string()),
            detail: json!({"username":username,"folder":folder}),
        },
    )
    .await?;
    Ok(id)
}
pub(crate) async fn update_in(
    transaction: &mut Transaction<'_, Postgres>,
    profile_id: i64,
    input: ProfileSettings<'_>,
    actor: Actor<'_>,
) -> Result<()> {
    let username = normalize_username(input.username)?;
    let folder = input.folder;
    let display_order = i32::try_from(input.display_order)
        .map_err(|_| Error::invalid("Profile display order is invalid."))?;
    if display_order < 1 || !(1..=1000).contains(&input.selection_weight) || input.row_version < 1 {
        return Err(Error::invalid("Profile ordering values are invalid."));
    }
    validate_profile_overrides(input.overrides)?;
    sqlx::query(crate::profiles::configurations::statements::LOCK_PROFILES)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let current = sqlx::query(statements::CURRENT)
        .bind(profile_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| Error::conflict("Profile was changed elsewhere or is archived."))?;
    if current
        .get::<Option<DateTime<Utc>>, _>("archived_at")
        .is_some()
        || current
            .get::<Option<DateTime<Utc>>, _>("deleted_at")
            .is_some()
        || current.get::<i64, _>("row_version") != input.row_version
    {
        return Err(Error::conflict(
            "Profile was changed elsewhere or is archived.",
        ));
    }
    // Other edits stay possible when stored values stopped fitting.
    if current.get::<Option<Value>, _>("overrides").as_ref() != Some(input.overrides) {
        crate::profiles::configurations::fits_active(transaction, input.overrides).await?;
    }
    let old_folder = current.get::<Option<String>, _>("folder");
    if old_folder.as_deref() != Some(folder) {
        validate_new_profile_folder(input.folder)?;
        ensure_unique_folder(transaction, folder, Some(profile_id)).await?;
    }
    sqlx::query(statements::RENAME)
        .bind(&username)
        .bind(folder)
        .bind(Utc::now().to_rfc3339())
        .bind(profile_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let changed = sqlx::query(statements::UPDATE)
        .bind(input.enabled)
        .bind(display_order)
        .bind(input.selection_weight as i32)
        .bind(input.overrides)
        .bind(actor.id)
        .bind(profile_id)
        .bind(input.row_version)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?
        .rows_affected();
    if changed != 1 {
        return Err(Error::conflict(
            "Profile was changed elsewhere or is archived.",
        ));
    }
    record(transaction,AuditEvent{actor_type:actor.kind,actor_id:actor.id,action:"profile.update",target_type:"profile",target_id:Some(&profile_id.to_string()),detail:json!({"old_username":current.get::<String,_>("username"),"new_username":username,"old_folder":old_folder,"new_folder":folder})}).await?;
    Ok(())
}
pub(crate) async fn archive_in(
    transaction: &mut Transaction<'_, Postgres>,
    profile_id: i64,
    actor: Actor<'_>,
) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(crate::base::expiry::BROWSER_LOCK)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    sqlx::query(crate::profiles::configurations::statements::LOCK_PROFILES)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let profile = sqlx::query(statements::CURRENT)
        .bind(profile_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(crate::database_error)?
        .ok_or_else(|| Error::not_found("Managed profile does not exist."))?;
    if profile
        .get::<Option<DateTime<Utc>>, _>("deleted_at")
        .is_some()
    {
        return Err(Error::not_found("Managed profile does not exist."));
    }
    // Work that stands still stays as it is, as for a paused profile, and can go on after
    // the profile returns. Work that moves is stopped by the owner first.
    // A computer that went away does not count.
    crate::base::expiry::expire_leases(transaction).await?;
    let moving: bool = sqlx::query_scalar(statements::MOVING)
        .bind(profile_id)
        .fetch_one(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    if moving {
        return Err(Error::new(
            ErrorKind::Conflict,
            "profile_busy",
            "The profile is being collected; stop that work before archiving.",
        ));
    }
    // Repeated requests retain the original archive timestamp and version.
    if profile
        .get::<Option<DateTime<Utc>>, _>("archived_at")
        .is_some()
    {
        return Ok(());
    }
    let changed = sqlx::query(statements::ARCHIVE)
        .bind(actor.id)
        .bind(profile_id)
        .execute(&mut **transaction)
        .await
        .map_err(crate::database_error)?
        .rows_affected();
    if changed != 1 {
        return Err(Error::conflict("Managed profile changed before archiving."));
    }
    record(
        transaction,
        AuditEvent {
            actor_type: actor.kind,
            actor_id: actor.id,
            action: "profile.archive",
            target_type: "profile",
            target_id: Some(&profile_id.to_string()),
            detail: json!({}),
        },
    )
    .await?;
    Ok(())
}
async fn deletion_plan(
    transaction: &mut Transaction<'_, Postgres>,
    selection: &[ProfileSelection],
    lock: bool,
) -> Result<ProfileDeletionPlan> {
    let versions: std::collections::BTreeMap<i64, i64> = selection
        .iter()
        .map(|selected| (selected.id, selected.row_version))
        .collect();
    let ids: Vec<i64> = versions.keys().copied().collect();
    let query = if lock {
        statements::LOCKED_PLAN
    } else {
        statements::PLAN
    };
    let rows = sqlx::query(query)
        .bind(&ids)
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    if rows.len() != selection.len() {
        return Err(Error::conflict(
            "The selection contains a missing or externally managed profile.",
        ));
    }
    let counts = sqlx::query(statements::UNFINISHED)
        .bind(&ids)
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let counts: std::collections::BTreeMap<i64, i64> = counts
        .into_iter()
        .map(|row| (row.get("profile_id"), row.get("unfinished_jobs")))
        .collect();
    let mut profiles = Vec::with_capacity(rows.len());
    for row in rows {
        let id: i64 = row.get("id");
        let row_version: i64 = row.get("row_version");
        if row.get::<Option<DateTime<Utc>>, _>("deleted_at").is_some()
            || versions.get(&id) != Some(&row_version)
        {
            return Err(Error::conflict(
                "The managed profile selection changed; reload it before deleting.",
            ));
        }
        let unfinished_jobs = counts.get(&id).copied().unwrap_or(0);
        profiles.push(ProfileDeletionCandidate {
            id,
            username: row.get("username"),
            row_version,
            unfinished_jobs: u64::try_from(unfinished_jobs)
                .map_err(|_| Error::conflict("Stored profile work counts are invalid."))?,
        });
    }
    Ok(ProfileDeletionPlan { profiles })
}
async fn ensure_unique_folder(
    transaction: &mut Transaction<'_, Postgres>,
    folder: &str,
    except: Option<i64>,
) -> Result<()> {
    let folders: Vec<String> = sqlx::query_scalar(statements::FOLDERS)
        .bind(except)
        .fetch_all(&mut **transaction)
        .await
        .map_err(crate::database_error)?;
    let identity = folder_identity(folder);
    if folders.iter().any(|old| folder_identity(old) == identity) {
        return Err(Error::new(
            ErrorKind::Conflict,
            "folder_taken",
            "Destination folder is already assigned.",
        ));
    }
    Ok(())
}
