//! Profiles as `/web/v1` shows and changes them. A change, its audit and the stored answer
//! of its request are one transaction.
use super::{
    audit::{Actor, AuditEvent, record},
    idempotency::{self, MutationIdentity, ReplayDecoration},
    profiles::{ProfileRepository, archive_in, create_in, update_in},
    reopened_posts,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, ErrorKind, Result, canonical,
    contracts::web::{Profile, ProfilePage, ProfilePriority, ProfileState, SkippedPage},
    control::{NewProfile, ProfileSettings},
    profiles::{normalize_folder, normalize_username},
    security::hash_token,
    web_views::{
        Caller, Change, ChangeOutcome, JobFacts, ProfileDirectory, ProfileFilter, composed,
        profile_work,
    },
};
use serde_json::{Value, json};
use sqlx::{PgConnection, Postgres, Row, Transaction, postgres::PgRow};
use std::collections::BTreeSet;
use uuid::Uuid;

const PAGE: usize = 100;

/// One row per managed profile with the facts of its unfinished job. `$1` limits it to
/// these profiles.
const SELECT: &str = "SELECT p.id,p.username,p.download_folder_name AS folder,p.enabled,p.archived_at,
 p.row_version,coalesce(p.selection_weight,1)::bigint AS weight,coalesce(p.display_order,2147483647) AS position,
 (SELECT max(finished_at) FROM library.jobs d WHERE d.profile_id=p.id AND d.state='succeeded') AS last_check,
 (SELECT count(DISTINCT pp.file_id) FROM library.posts po JOIN library.post_photos pp ON pp.post_id=po.id
   WHERE po.profile_id=p.id AND pp.status<>'filtered') AS photos,
 j.state AS job_state,j.not_before,
 CASE WHEN run.alive IS NULL THEN j.last_error_type ELSE run.error_type END AS last_error_type,
 coalesce(run.alive,false) AS run_alive,run.computer,
 coalesce(a.enabled AND a.verification_status='healthy',false) AS archive_usable
 FROM library.profiles p
 LEFT JOIN library.jobs j ON j.profile_id=p.id AND j.state IN ('queued','leased','running','processing','paused')
 LEFT JOIN library.storage_roots a ON a.location_key=j.storage_location_key
 LEFT JOIN LATERAL (SELECT r.state IN ('leased','running') AND r.lease_expires_at>clock_timestamp() AS alive,
   r.error_type,c.name AS computer FROM library.job_runs r JOIN library.clients c ON c.id=r.agent_id
   WHERE r.job_id=j.id ORDER BY r.attempt_number DESC LIMIT 1) run ON true
 WHERE p.id=ANY($1) AND p.settings_updated_at IS NOT NULL AND p.deleted_at IS NULL
 ORDER BY least(coalesce(p.selection_weight,1),3) DESC,position,p.id";

/// The higher priority first, as a run of all profiles goes. The three known priorities
/// are the weights 1 to 3, and every weight above them counts as 3.
const KEY: &str =
    "(-least(coalesce(p.selection_weight,1),3),coalesce(p.display_order,2147483647),p.id)";

/// `$1` search, `$2` state or null, `$3` to `$5` the last row of the page before.
const MATCHING: &str = "FROM library.profiles p
 WHERE p.settings_updated_at IS NOT NULL AND p.deleted_at IS NULL
 AND CASE $2::text WHEN 'archived' THEN p.archived_at IS NOT NULL
      WHEN 'on' THEN p.archived_at IS NULL AND p.enabled
      WHEN 'paused' THEN p.archived_at IS NULL AND NOT p.enabled
      ELSE p.archived_at IS NULL END
 AND ($1='' OR strpos(lower(p.username),lower($1))>0
      OR strpos(lower(normalize(coalesce(p.download_folder_name,''),NFC)),lower($1))>0)";

fn profile(row: &PgRow, now: DateTime<Utc>) -> Result<Profile> {
    let state = if row.get::<Option<DateTime<Utc>>, _>("archived_at").is_some() {
        ProfileState::Archived
    } else if row.get("enabled") {
        ProfileState::On
    } else {
        ProfileState::Paused
    };
    let work = row.get::<Option<String>, _>("job_state").map(|job_state| {
        profile_work(
            &JobFacts {
                state: job_state,
                run_alive: row.get("run_alive"),
                not_before: row.get("not_before"),
                last_error_type: row.get("last_error_type"),
                profile_on: state == ProfileState::On,
                archive_usable: row.get("archive_usable"),
            },
            row.get("computer"),
            now,
        )
    });
    Ok(Profile {
        id: row.get("id"),
        username: row.get("username"),
        folder: row.get("folder"),
        state,
        priority: ProfilePriority::from_weight(row.get("weight")),
        version: row.get("row_version"),
        last_check: row
            .get::<Option<DateTime<Utc>>, _>("last_check")
            .map(Into::into),
        photos: u64::try_from(row.get::<i64, _>("photos"))
            .map_err(|_| Error::conflict("Stored photo counts are invalid."))?,
        work,
    })
}

async fn read(connection: &mut PgConnection, ids: &[i64]) -> Result<Vec<Profile>> {
    let rows = sqlx::query(SELECT)
        .bind(ids)
        .fetch_all(connection)
        .await
        .map_err(super::database_error)?;
    let now = Utc::now();
    rows.iter().map(|row| profile(row, now)).collect()
}

async fn one(transaction: &mut Transaction<'_, Postgres>, id: i64) -> Result<Profile> {
    read(&mut *transaction, &[id])
        .await?
        .pop()
        .ok_or_else(|| Error::not_found("The profile does not exist."))
}

fn parse_cursor(cursor: Option<&str>) -> Result<(i64, i64, i64)> {
    let Some(cursor) = cursor else {
        return Ok((i64::MIN, i64::MIN, i64::MIN));
    };
    let parts: Option<Vec<i64>> = cursor.split('.').map(|part| part.parse().ok()).collect();
    match parts.as_deref() {
        Some(&[priority, position, id]) => Ok((priority, position, id)),
        _ => Err(Error::invalid("The page cursor is invalid.")),
    }
}

fn actor<'a>(change: &Change<'a>) -> Actor<'a> {
    Actor {
        kind: match change.caller {
            Caller::Session(_) => "admin",
            Caller::App(_) => "agent",
        },
        id: change.actor,
    }
}

enum Request<'t> {
    Replay(ChangeOutcome),
    New {
        transaction: Transaction<'t, Postgres>,
        caller: Uuid,
        digest: Vec<u8>,
    },
}

impl ProfileRepository {
    /// Start a change: the earlier answer of this request, or a transaction to make it in.
    async fn begin(
        &self,
        change: Change<'_>,
        operation: &str,
        content: Value,
    ) -> Result<Request<'_>> {
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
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
            .map_err(super::database_error)?
            .ok_or_else(|| Error::unauthorized("Sign in required."))?;
        let digest = canonical::request_digest(operation, &content)?;
        let identity = MutationIdentity {
            agent_id: caller,
            request_id: change.request_id,
            operation,
            request_sha256: &digest,
        };
        if let Some(replay) =
            idempotency::load(&mut transaction, &identity, ReplayDecoration::Exact).await?
        {
            transaction.commit().await.map_err(super::database_error)?;
            let profile = serde_json::from_value(replay.body)
                .map_err(|_| Error::conflict("Stored idempotency response is invalid."))?;
            return Ok(Request::Replay(ChangeOutcome::Done(Box::new(profile))));
        }
        Ok(Request::New {
            transaction,
            caller,
            digest,
        })
    }

    async fn finish(
        mut transaction: Transaction<'_, Postgres>,
        change: Change<'_>,
        caller: Uuid,
        operation: &str,
        digest: &[u8],
        id: i64,
    ) -> Result<ChangeOutcome> {
        let answer = one(&mut transaction, id).await?;
        let identity = MutationIdentity {
            agent_id: caller,
            request_id: change.request_id,
            operation,
            request_sha256: digest,
        };
        idempotency::store(&mut transaction, &identity, 200, &answer).await?;
        transaction.commit().await.map_err(super::database_error)?;
        Ok(ChangeOutcome::Done(Box::new(answer)))
    }
}

/// The settings of a profile that is locked for this change, if the page showed its
/// present version.
struct Present {
    folder: String,
    enabled: bool,
    display_order: i64,
    selection_weight: i64,
    overrides: Value,
    archived: bool,
}

/// Lock the profile table and compare the version the page showed.
async fn present(
    transaction: &mut Transaction<'_, Postgres>,
    id: i64,
    version: i64,
) -> Result<std::result::Result<Present, ChangeOutcome>> {
    sqlx::query(super::directory_sql::LOCK)
        .execute(&mut **transaction)
        .await
        .map_err(super::database_error)?;
    let row = sqlx::query(
        "SELECT coalesce(download_folder_name,'') AS folder,enabled,row_version,
         coalesce(display_order,1) AS display_order,coalesce(selection_weight,1) AS selection_weight,
         overrides,archived_at FROM library.profiles
         WHERE id=$1 AND settings_updated_at IS NOT NULL AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(super::database_error)?
    .ok_or_else(|| Error::not_found("The profile does not exist."))?;
    if row.get::<i64, _>("row_version") != version {
        return Ok(Err(ChangeOutcome::Changed(Box::new(
            one(transaction, id).await?,
        ))));
    }
    Ok(Ok(Present {
        folder: row.get("folder"),
        enabled: row.get("enabled"),
        display_order: row.get::<i32, _>("display_order").into(),
        selection_weight: row.get::<i32, _>("selection_weight").into(),
        overrides: row.get("overrides"),
        archived: row.get::<Option<DateTime<Utc>>, _>("archived_at").is_some(),
    }))
}

fn archived() -> Error {
    Error::new(
        ErrorKind::Conflict,
        "profile_archived",
        "An archived profile cannot be changed.",
    )
}

async fn noted(
    transaction: &mut Transaction<'_, Postgres>,
    change: &Change<'_>,
    action: &str,
    id: i64,
    detail: Value,
) -> Result<()> {
    let actor = actor(change);
    record(
        transaction,
        AuditEvent {
            actor_type: actor.kind,
            actor_id: actor.id,
            action,
            target_type: "profile",
            target_id: Some(&id.to_string()),
            detail,
        },
    )
    .await
}

#[async_trait::async_trait]
impl ProfileDirectory for ProfileRepository {
    async fn page(&self, filter: &ProfileFilter) -> Result<ProfilePage> {
        let (priority, position, id) = parse_cursor(filter.cursor.as_deref())?;
        let search = filter.search.trim().trim_start_matches('@');
        // Stored folders are compared in their composed form, so compose what was typed.
        let search = composed(search);
        let state = filter.state.map(|state| match state {
            ProfileState::On => "on",
            ProfileState::Paused => "paused",
            ProfileState::Archived => "archived",
        });
        let mut transaction = self.pool.begin().await.map_err(super::database_error)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ,READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) {MATCHING}"))
            .bind(&search)
            .bind(state)
            .fetch_one(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        let mut ids: Vec<i64> = sqlx::query_scalar(&format!(
            "SELECT p.id {MATCHING} AND {KEY}>($3::bigint,$4::bigint,$5::bigint)
             ORDER BY {KEY} LIMIT {}",
            PAGE + 1
        ))
        .bind(&search)
        .bind(state)
        .bind(priority)
        .bind(position)
        .bind(id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(super::database_error)?;
        let more = ids.len() > PAGE;
        ids.truncate(PAGE);
        let profiles = read(&mut transaction, &ids).await?;
        let next_cursor = match ids.last().filter(|_| more) {
            Some(last) => {
                let (priority, position): (i32, i32) = sqlx::query_as(
                    "SELECT -least(coalesce(selection_weight,1),3),coalesce(display_order,2147483647)
                     FROM library.profiles WHERE id=$1",
                )
                .bind(last)
                .fetch_one(&mut *transaction)
                .await
                .map_err(super::database_error)?;
                Some(format!("{priority}.{position}.{last}"))
            }
            None => None,
        };
        transaction.commit().await.map_err(super::database_error)?;
        Ok(ProfilePage {
            profiles,
            total: u64::try_from(total)
                .map_err(|_| Error::conflict("Stored profile counts are invalid."))?,
            next_cursor,
        })
    }

    async fn create(
        &self,
        change: Change<'_>,
        username: &str,
        folder: &str,
    ) -> Result<ChangeOutcome> {
        let username = normalize_username(username)?;
        let folder = normalize_folder(folder)?;
        let operation = "web.profile.create";
        let content = json!({"username":username,"folder":folder});
        let (mut transaction, caller, digest) = match self.begin(change, operation, content).await?
        {
            Request::Replay(answer) => return Ok(answer),
            Request::New {
                transaction,
                caller,
                digest,
            } => (transaction, caller, digest),
        };
        let id = create_in(
            &mut transaction,
            NewProfile {
                username: &username,
                folder: &folder,
                enabled: true,
                selection_weight: 1,
            },
            actor(&change),
        )
        .await?;
        Self::finish(transaction, change, caller, operation, &digest, id).await
    }

    async fn update(
        &self,
        change: Change<'_>,
        id: i64,
        version: i64,
        username: &str,
        folder: &str,
    ) -> Result<ChangeOutcome> {
        let username = normalize_username(username)?;
        let operation = "web.profile.update";
        let content = json!({"id":id,"version":version,"username":username,"folder":folder});
        let (mut transaction, caller, digest) = match self.begin(change, operation, content).await?
        {
            Request::Replay(answer) => return Ok(answer),
            Request::New {
                transaction,
                caller,
                digest,
            } => (transaction, caller, digest),
        };
        let present = match present(&mut transaction, id, version).await? {
            Ok(present) => present,
            Err(changed) => return Ok(changed),
        };
        if present.archived {
            return Err(archived());
        }
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM library.profiles WHERE lower(username)=$1 AND id<>$2)",
        )
        .bind(&username)
        .bind(id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(super::database_error)?;
        if taken {
            return Err(Error::new(
                ErrorKind::Conflict,
                "profile_exists",
                "Another profile has this name.",
            ));
        }
        // An unchanged folder keeps the spelling it has on the NAS.
        let folder = if folder == present.folder {
            present.folder.clone()
        } else {
            normalize_folder(folder)?
        };
        update_in(
            &mut transaction,
            id,
            ProfileSettings {
                username: &username,
                folder: &folder,
                enabled: present.enabled,
                display_order: present.display_order,
                selection_weight: present.selection_weight,
                overrides: &present.overrides,
                row_version: version,
            },
            actor(&change),
        )
        .await?;
        Self::finish(transaction, change, caller, operation, &digest, id).await
    }

    async fn set_on(
        &self,
        change: Change<'_>,
        id: i64,
        version: i64,
        on: bool,
    ) -> Result<ChangeOutcome> {
        let operation = if on {
            "web.profile.resume"
        } else {
            "web.profile.pause"
        };
        let content = json!({"id":id,"version":version});
        let (mut transaction, caller, digest) = match self.begin(change, operation, content).await?
        {
            Request::Replay(answer) => return Ok(answer),
            Request::New {
                transaction,
                caller,
                digest,
            } => (transaction, caller, digest),
        };
        let present = match present(&mut transaction, id, version).await? {
            Ok(present) => present,
            Err(changed) => return Ok(changed),
        };
        if present.archived {
            return Err(archived());
        }
        if present.enabled != on {
            sqlx::query(
                "UPDATE library.profiles SET enabled=$2,row_version=row_version+1,updated_by=$3,
                 settings_updated_at=clock_timestamp() WHERE id=$1",
            )
            .bind(id)
            .bind(on)
            .bind(change.actor)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
            let action = if on {
                "profile.resume"
            } else {
                "profile.pause"
            };
            noted(&mut transaction, &change, action, id, json!({})).await?;
        }
        Self::finish(transaction, change, caller, operation, &digest, id).await
    }

    async fn archive(&self, change: Change<'_>, id: i64, version: i64) -> Result<ChangeOutcome> {
        let operation = "web.profile.archive";
        let content = json!({"id":id,"version":version});
        let (mut transaction, caller, digest) = match self.begin(change, operation, content).await?
        {
            Request::Replay(answer) => return Ok(answer),
            Request::New {
                transaction,
                caller,
                digest,
            } => (transaction, caller, digest),
        };
        // The claim lock comes before the profile table, as for every other archiving.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(super::jobs::BROWSER_LOCK)
            .execute(&mut *transaction)
            .await
            .map_err(super::database_error)?;
        if let Err(changed) = present(&mut transaction, id, version).await? {
            return Ok(changed);
        }
        archive_in(&mut transaction, id, actor(&change)).await?;
        Self::finish(transaction, change, caller, operation, &digest, id).await
    }

    async fn restore(&self, change: Change<'_>, id: i64, version: i64) -> Result<ChangeOutcome> {
        let operation = "web.profile.restore";
        let content = json!({"id":id,"version":version});
        let (mut transaction, caller, digest) = match self.begin(change, operation, content).await?
        {
            Request::Replay(answer) => return Ok(answer),
            Request::New {
                transaction,
                caller,
                digest,
            } => (transaction, caller, digest),
        };
        let present = match present(&mut transaction, id, version).await? {
            Ok(present) => present,
            Err(changed) => return Ok(changed),
        };
        if present.archived {
            // Its own values may have stopped fitting while it was away.
            super::configurations::fits_active(&mut transaction, &present.overrides).await?;
            sqlx::query(super::directory_sql::UNARCHIVE)
                .bind(id)
                .bind(change.actor)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            noted(&mut transaction, &change, "profile.restore", id, json!({})).await?;
        }
        Self::finish(transaction, change, caller, operation, &digest, id).await
    }

    async fn prioritize(
        &self,
        change: Change<'_>,
        id: i64,
        version: i64,
        priority: ProfilePriority,
    ) -> Result<ChangeOutcome> {
        let operation = "web.profile.priority";
        let content = json!({"id":id,"version":version,"priority":priority});
        let (mut transaction, caller, digest) = match self.begin(change, operation, content).await?
        {
            Request::Replay(answer) => return Ok(answer),
            Request::New {
                transaction,
                caller,
                digest,
            } => (transaction, caller, digest),
        };
        let present = match present(&mut transaction, id, version).await? {
            Ok(present) => present,
            Err(changed) => return Ok(changed),
        };
        if present.archived {
            return Err(archived());
        }
        if ProfilePriority::from_weight(present.selection_weight) != priority {
            sqlx::query(super::directory_sql::PRIORITIZE)
                .bind(id)
                .bind(priority.weight() as i32)
                .bind(change.actor)
                .execute(&mut *transaction)
                .await
                .map_err(super::database_error)?;
            let detail = json!({"priority":priority});
            noted(&mut transaction, &change, "profile.priority", id, detail).await?;
        }
        Self::finish(transaction, change, caller, operation, &digest, id).await
    }

    async fn skipped(&self, id: i64, cursor: Option<&str>) -> Result<SkippedPage> {
        let after = cursor
            .map(|cursor| {
                cursor
                    .parse()
                    .map_err(|_| Error::invalid("The page cursor is invalid."))
            })
            .transpose()?;
        let mut db = self.pool.acquire().await.map_err(super::database_error)?;
        if read(&mut db, &[id]).await?.is_empty() {
            return Err(Error::not_found("The profile does not exist."));
        }
        reopened_posts::list(&mut db, id, after).await
    }

    async fn ask_again(
        &self,
        change: Change<'_>,
        id: i64,
        posts: &[String],
    ) -> Result<ChangeOutcome> {
        let operation = "web.profile.ask_again";
        let posts: BTreeSet<&str> = posts.iter().map(String::as_str).collect();
        let content = json!({"id":id,"posts":posts});
        let (mut transaction, caller, digest) = match self.begin(change, operation, content).await?
        {
            Request::Replay(answer) => return Ok(answer),
            Request::New {
                transaction,
                caller,
                digest,
            } => (transaction, caller, digest),
        };
        let profile = one(&mut transaction, id).await?;
        if profile.state == ProfileState::Archived {
            return Err(archived());
        }
        let posts: Vec<&str> = posts.into_iter().collect();
        let asked = reopened_posts::ask(&mut transaction, id, &posts, &change).await?;
        let known = usize::try_from(asked).is_ok_and(|asked| asked == posts.len());
        if !posts.is_empty() && !known {
            return Err(Error::new(
                ErrorKind::Conflict,
                "post_not_skipped",
                "Not every one of these posts was skipped and may be opened again.",
            ));
        }
        let detail = json!({"posts":asked});
        noted(&mut transaction, &change, "profile.ask_again", id, detail).await?;
        Self::finish(transaction, change, caller, operation, &digest, id).await
    }
}
