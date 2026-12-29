//! Profiles as `/web/v1` shows and changes them. A change, its audit and the stored answer
//! of its request are one transaction.
mod change;
use self::change::{Begun, Shown, Work};
use crate::{
    collection::reopened_posts,
    profiles::directory::{ProfileRepository, archive_in, create_in, update_in},
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, ErrorKind, Result,
    contracts::web::{
        LargerPhotos, Profile, ProfilePage, ProfilePriority, ProfileState, SkippedPage,
    },
    names::profiles::{normalize_folder, normalize_username},
    services::{
        control::{NewProfile, ProfileSettings},
        web_views::{
            Change, ChangeOutcome, JobFacts, ProfileDirectory, ProfileFilter, composed,
            profile_work,
        },
    },
};
use serde_json::json;
use sqlx::{PgConnection, Postgres, Row, Transaction, postgres::PgRow};
use std::collections::BTreeSet;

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
        .fetch_all(&mut *connection)
        .await
        .map_err(crate::database_error)?;
    let now = Utc::now();
    let mut profiles = rows
        .iter()
        .map(|row| profile(row, now))
        .collect::<Result<Vec<_>>>()?;
    let collected: Vec<i64> = profiles
        .iter()
        .filter(|one| one.work.as_ref().is_some_and(|work| work.waiting.is_none()))
        .map(|one| one.id)
        .collect();
    // Most of the time nobody collects, and then nothing more is asked.
    if collected.is_empty() {
        return Ok(profiles);
    }
    for job in crate::screens::progress::running(connection, Some(&collected)).await? {
        let work = profiles
            .iter_mut()
            .find(|one| one.id == job.profile_id)
            .and_then(|one| one.work.as_mut());
        if let Some(work) = work {
            work.post = job.post;
            work.posts = job.posts;
            work.photos_saved = Some(job.photos_saved);
        }
    }
    Ok(profiles)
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
        let mut transaction = self.pool.begin().await.map_err(crate::database_error)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ,READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) {MATCHING}"))
            .bind(&search)
            .bind(state)
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::database_error)?;
        let mut ids: Vec<i64> = sqlx::query_scalar(&format!(
            "SELECT p.id {MATCHING} AND {KEY}>($3::bigint,$4::bigint,$5::bigint)
             ORDER BY {KEY} LIMIT $6"
        ))
        .bind(&search)
        .bind(state)
        .bind(priority)
        .bind(position)
        .bind(id)
        .bind(PAGE as i64 + 1)
        .fetch_all(&mut *transaction)
        .await
        .map_err(crate::database_error)?;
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
                .map_err(crate::database_error)?;
                Some(format!("{priority}.{position}.{last}"))
            }
            None => None,
        };
        transaction.commit().await.map_err(crate::database_error)?;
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
        let mut work = match Work::begin(&self.pool, change, operation, content).await? {
            Begun::Fresh(work) => work,
            Begun::Answered(answer) => return Ok(answer),
        };
        let id = create_in(
            &mut work.transaction,
            NewProfile {
                username: &username,
                folder: &folder,
                enabled: true,
                selection_weight: 1,
            },
            work.actor,
        )
        .await?;
        work.finish(id).await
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
        let mut work = match Work::begin(&self.pool, change, operation, content).await? {
            Begun::Fresh(work) => work,
            Begun::Answered(answer) => return Ok(answer),
        };
        let present = match work.present(id, version).await? {
            Shown::Same(present) => present.in_use()?,
            Shown::Changed(profile) => return Ok(ChangeOutcome::Changed(profile)),
        };
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM library.profiles WHERE lower(username)=$1 AND id<>$2)",
        )
        .bind(&username)
        .bind(id)
        .fetch_one(&mut *work.transaction)
        .await
        .map_err(crate::database_error)?;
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
            &mut work.transaction,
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
            work.actor,
        )
        .await?;
        work.finish(id).await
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
        let mut work = match Work::begin(&self.pool, change, operation, content).await? {
            Begun::Fresh(work) => work,
            Begun::Answered(answer) => return Ok(answer),
        };
        let present = match work.present(id, version).await? {
            Shown::Same(present) => present.in_use()?,
            Shown::Changed(profile) => return Ok(ChangeOutcome::Changed(profile)),
        };
        if present.enabled != on {
            sqlx::query(
                "UPDATE library.profiles SET enabled=$2,row_version=row_version+1,updated_by=$3,
                 settings_updated_at=clock_timestamp() WHERE id=$1",
            )
            .bind(id)
            .bind(on)
            .bind(work.change.actor)
            .execute(&mut *work.transaction)
            .await
            .map_err(crate::database_error)?;
            let action = if on {
                "profile.resume"
            } else {
                "profile.pause"
            };
            work.noted(action, id, json!({})).await?;
        }
        work.finish(id).await
    }

    async fn archive(&self, change: Change<'_>, id: i64, version: i64) -> Result<ChangeOutcome> {
        let operation = "web.profile.archive";
        let content = json!({"id":id,"version":version});
        let mut work = match Work::begin(&self.pool, change, operation, content).await? {
            Begun::Fresh(work) => work,
            Begun::Answered(answer) => return Ok(answer),
        };
        // The claim lock comes before the profile table, as for every other archiving.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(crate::base::expiry::BROWSER_LOCK)
            .execute(&mut *work.transaction)
            .await
            .map_err(crate::database_error)?;
        if let Shown::Changed(profile) = work.present(id, version).await? {
            return Ok(ChangeOutcome::Changed(profile));
        }
        archive_in(&mut work.transaction, id, work.actor).await?;
        work.finish(id).await
    }

    async fn restore(&self, change: Change<'_>, id: i64, version: i64) -> Result<ChangeOutcome> {
        let operation = "web.profile.restore";
        let content = json!({"id":id,"version":version});
        let mut work = match Work::begin(&self.pool, change, operation, content).await? {
            Begun::Fresh(work) => work,
            Begun::Answered(answer) => return Ok(answer),
        };
        let present = match work.present(id, version).await? {
            Shown::Same(present) => present,
            Shown::Changed(profile) => return Ok(ChangeOutcome::Changed(profile)),
        };
        if present.archived {
            // Its own values may have stopped fitting while it was away.
            crate::profiles::configurations::fits_active(&mut work.transaction, &present.overrides)
                .await?;
            sqlx::query(crate::profiles::directory::statements::UNARCHIVE)
                .bind(id)
                .bind(work.change.actor)
                .execute(&mut *work.transaction)
                .await
                .map_err(crate::database_error)?;
            work.noted("profile.restore", id, json!({})).await?;
        }
        work.finish(id).await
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
        let mut work = match Work::begin(&self.pool, change, operation, content).await? {
            Begun::Fresh(work) => work,
            Begun::Answered(answer) => return Ok(answer),
        };
        let present = match work.present(id, version).await? {
            Shown::Same(present) => present.in_use()?,
            Shown::Changed(profile) => return Ok(ChangeOutcome::Changed(profile)),
        };
        if ProfilePriority::from_weight(present.selection_weight) != priority {
            sqlx::query(crate::profiles::directory::statements::PRIORITIZE)
                .bind(id)
                .bind(priority.weight() as i32)
                .bind(work.change.actor)
                .execute(&mut *work.transaction)
                .await
                .map_err(crate::database_error)?;
            let detail = json!({"priority":priority});
            work.noted("profile.priority", id, detail).await?;
        }
        work.finish(id).await
    }

    async fn skipped(&self, id: i64, cursor: Option<&str>) -> Result<SkippedPage> {
        let after = cursor
            .map(|cursor| {
                cursor
                    .parse()
                    .map_err(|_| Error::invalid("The page cursor is invalid."))
            })
            .transpose()?;
        let mut db = self.pool.acquire().await.map_err(crate::database_error)?;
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
        let mut work = match Work::begin(&self.pool, change, operation, content).await? {
            Begun::Fresh(work) => work,
            Begun::Answered(answer) => return Ok(answer),
        };
        work.in_use(id).await?;
        let posts: Vec<&str> = posts.into_iter().collect();
        let asked = reopened_posts::ask(&mut work.transaction, id, &posts, &work.change).await?;
        let known = usize::try_from(asked).is_ok_and(|asked| asked == posts.len());
        if !posts.is_empty() && !known {
            return Err(Error::new(
                ErrorKind::Conflict,
                "post_not_skipped",
                "Not every one of these posts was skipped and may be opened again.",
            ));
        }
        let detail = json!({"posts":asked});
        work.noted("profile.ask_again", id, detail).await?;
        work.finish(id).await
    }

    async fn want_larger(
        &self,
        change: Change<'_>,
        id: i64,
        posts: &[String],
        photos: &LargerPhotos,
    ) -> Result<ChangeOutcome> {
        let operation = "web.profile.want_larger";
        let content = json!({"id":id,"posts":posts,"photos":photos});
        let mut work = match Work::begin(&self.pool, change, operation, content).await? {
            Begun::Fresh(work) => work,
            Begun::Answered(answer) => return Ok(answer),
        };
        work.in_use(id).await?;
        let wanted =
            reopened_posts::enlarge(&mut work.transaction, id, posts, photos, &work.change).await?;
        if wanted == 0 {
            return Err(Error::new(
                ErrorKind::Conflict,
                "no_smaller_photo",
                "No photo that was collected since then is narrower and still to be asked for.",
            ));
        }
        let detail =
            json!({"photos":wanted,"narrower_than":photos.narrower_than,"since":photos.since});
        tracing::info!(
            event = "larger_photos_wanted",
            profile_id = id,
            photos = wanted,
            narrower_than = photos.narrower_than,
            "Larger files of photos are wanted"
        );
        work.noted("profile.want_larger", id, detail).await?;
        work.finish(id).await
    }

    async fn want_photo(
        &self,
        change: Change<'_>,
        id: i64,
        post: &str,
        slide: u32,
    ) -> Result<ChangeOutcome> {
        let operation = "web.profile.want_photo";
        let content = json!({"id":id,"post":post,"slide":slide});
        let mut work = match Work::begin(&self.pool, change, operation, content).await? {
            Begun::Fresh(work) => work,
            Begun::Answered(answer) => return Ok(answer),
        };
        work.in_use(id).await?;
        if !reopened_posts::want(&mut work.transaction, id, post, slide, &work.change).await? {
            return Err(Error::new(
                ErrorKind::Conflict,
                "photo_not_dropped",
                "This photo was not dropped, or its post is outside the dates that are collected.",
            ));
        }
        let detail = json!({"post":post,"slide":slide});
        work.noted("profile.want_photo", id, detail).await?;
        work.finish(id).await
    }
}
