//! A collected slide meets what is already recorded about its photo. The worker looked for a
//! file with these bytes on the NAS: with one the slide is linked, without one the photo is
//! stored. This module keeps the records and the names right, always inside the transaction
//! of the caller.
use crate::{
    archive::{
        moves::{MoveRequest, request_in},
        places::{NewPath, record_paths},
    },
    database_error,
};
use chrono::{DateTime, NaiveDate, Utc};
use muselens_core::{
    Error, Result,
    names::photo_names::{Holder, NameUse, collision_key, is_standard, numbered, standard_name},
    photos::{
        media::{ArchiveView, KnownPlace, MediaWorkScope},
        reuse::place_to_rename,
    },
};
use serde_json::json;
use sqlx::{Connection, PgConnection};
use std::collections::HashSet;

/// Far more photos than one post can have with the same name.
const NAMES: u32 = 10_000;

/// The recorded places in the archive of the job that have not ended. A record without
/// SHA-512 counts, because the file itself is read.
pub(super) async fn known_places(
    db: &mut PgConnection,
    scope: &MediaWorkScope,
) -> Result<Vec<KnownPlace>> {
    let bytes = &scope.byte_identity;
    let rows: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT l.id,coalesce(l.relative_directory,''),l.filename::text FROM library.photos p
         JOIN library.photo_locations l ON l.file_id=p.id
         WHERE p.byte_size=$1 AND p.sha256=$2 AND p.blake3=$3 AND (p.sha512 IS NULL OR p.sha512=$4)
          AND l.storage_location_key=$5 AND l.state IN ('retained','conflicting') ORDER BY l.id",
    )
    .bind(bytes.byte_size as i64)
    .bind(&bytes.sha256)
    .bind(&bytes.blake3)
    .bind(&bytes.sha512)
    .bind(&scope.storage_location_key)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(rows.into_iter().map(known_place).collect())
}
fn known_place((id, folder, name): (i64, String, String)) -> KnownPlace {
    KnownPlace { id, folder, name }
}

/// The photo with exactly the collected bytes, if one is recorded.
async fn same_photo(db: &mut PgConnection, scope: &MediaWorkScope) -> Result<Option<i64>> {
    let bytes = &scope.byte_identity;
    sqlx::query_scalar(
        "SELECT id FROM library.photos WHERE byte_size=$1 AND sha256=$2 AND blake3=$3
          AND (sha512 IS NULL OR sha512=$4)",
    )
    .bind(bytes.byte_size as i64)
    .bind(&bytes.sha256)
    .bind(&bytes.blake3)
    .bind(&bytes.sha512)
    .fetch_optional(db)
    .await
    .map_err(database_error)
}

/// The places of a photo in the archive of the job. One whose name collides with another one
/// is left to the owner.
async fn places(db: &mut PgConnection, photo: i64, root: &str) -> Result<Vec<KnownPlace>> {
    let rows: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT id,coalesce(relative_directory,''),filename::text FROM library.photo_locations
         WHERE file_id=$1 AND storage_location_key=$2 AND state='retained' ORDER BY id",
    )
    .bind(photo)
    .bind(root)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(rows.into_iter().map(known_place).collect())
}

/// Some place of the photo has or had a standard name, or will get one.
async fn had_standard_name(db: &mut PgConnection, photo: i64) -> Result<bool> {
    // Where a move that stopped wanted to go says nothing. An open one will give a name.
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM (
          SELECT filename::text FROM library.photo_locations WHERE file_id=$1 AND filename IS NOT NULL
          UNION SELECT past->>'name' FROM library.events e CROSS JOIN LATERAL (VALUES(e.detail->'from'),
            (CASE e.event_type WHEN 'place_moved' THEN e.detail->'to' ELSE e.detail->'at' END)) was(past)
           WHERE e.file_id=$1 AND e.event_type IN ('archive_move','place_moved')
          UNION SELECT details->'to'->>'name' FROM library.processing_tasks
           WHERE kind='move' AND state IN ('waiting','processing') AND details->>'reason'='standard_name' AND file_id=$1
         ) every(name) WHERE name IS NOT NULL",
    )
    .bind(photo)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(names.iter().any(|name| is_standard(name)))
}

/// Locks in the order of the whole library: folder, then photo. The slide comes first. Its
/// receipt and its task are locked already.
async fn lock(
    db: &mut PgConnection,
    scope: &MediaWorkScope,
    same: Option<i64>,
    slide_photo: Option<i64>,
) -> Result<()> {
    sqlx::query(
        "SELECT library.lock_folder($1,folder) FROM (
          SELECT DISTINCT ON (library.portable_key(folder) COLLATE \"C\") folder FROM (
           SELECT unnest($2::text[]) UNION SELECT coalesce(relative_directory,'') FROM library.photo_locations
            WHERE file_id=$3 AND storage_location_key=$1 AND state IN ('retained','conflicting')) every(folder)
          ORDER BY library.portable_key(folder) COLLATE \"C\") sorted",
    )
    .bind(&scope.storage_location_key)
    .bind(vec![scope.folder.as_str()])
    .bind(same)
    .execute(&mut *db)
    .await
    .map_err(database_error)?;
    sqlx::query("SELECT id FROM library.photos WHERE id=ANY($1) ORDER BY id FOR NO KEY UPDATE")
        .bind(slide_photo.into_iter().chain(same).collect::<Vec<i64>>())
        .execute(db)
        .await
        .map_err(database_error)?;
    Ok(())
}

/// What is known about the collected bytes before anything is recorded.
pub(super) struct Settlement {
    same: Option<i64>,
    /// This slide was already linked to the photo with these bytes.
    linked_before: bool,
    /// The name of the file with the collected bytes in the folder of the scope.
    found: Option<String>,
}

/// The collected bytes were `found` on the NAS under this name in the folder of the scope,
/// or nowhere.
pub(super) async fn assess(
    db: &mut PgConnection,
    scope: &MediaWorkScope,
    found: Option<&str>,
    view: &ArchiveView,
) -> Result<Settlement> {
    let (slide_photo, status): (Option<i64>, String) =
        sqlx::query_as("SELECT file_id,status FROM library.post_photos WHERE id=$1 FOR UPDATE")
            .bind(scope.asset_id)
            .fetch_one(&mut *db)
            .await
            .map_err(database_error)?;
    let same = same_photo(db, scope).await?;
    lock(db, scope, same, slide_photo).await?;
    record_absences(db, view).await?;
    Ok(Settlement {
        same,
        linked_before: same.is_some() && slide_photo == same && status != "filtered",
        found: found.map(str::to_owned),
    })
}

/// The folder that the job was made for. The scope can name the one where the file is.
async fn profile_folder(db: &mut PgConnection, scope: &MediaWorkScope) -> Result<String> {
    sqlx::query_scalar("SELECT profile_snapshot->>'folder' FROM library.jobs WHERE id=$1")
        .bind(scope.job_id)
        .fetch_one(db)
        .await
        .map_err(database_error)
}

/// The first absence of files that the worker looked for by name. A place that got another
/// path since then, or whose file is being moved, was not looked for.
async fn record_absences(db: &mut PgConnection, view: &ArchiveView) -> Result<()> {
    let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    for place in &view.absent {
        let unchanged: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM library.photo_locations WHERE id=$1 AND filename::text=$3
               AND coalesce(relative_directory,'')=$2)
              AND NOT EXISTS(SELECT FROM library.processing_tasks WHERE kind='move' AND state='processing'
               AND (details->>'location_id')::bigint=$1)",
        )
        .bind(place.id)
        .bind(&place.folder)
        .bind(&place.name)
        .fetch_one(&mut *db)
        .await
        .map_err(database_error)?;
        if unchanged {
            super::receipts::catalog_file_failed(
                db,
                super::queries::RECEIPTS_MISSING_CATALOG_FILE,
                &now,
                Some(place.id),
                &json!({"absent":true}),
            )
            .await?;
        }
    }
    Ok(())
}

impl Settlement {
    /// Before the found file is recorded: when the owner changed only the case or the Unicode
    /// form of its name, the same place has the new spelling.
    pub(super) async fn follow_spelling(
        &self,
        db: &mut PgConnection,
        scope: &MediaWorkScope,
        view: &ArchiveView,
    ) -> Result<()> {
        let (Some(name), Some(names)) = (&self.found, view.names.get(&scope.folder)) else {
            return Ok(());
        };
        let old: Option<(i64, String)> = sqlx::query_as(
            "SELECT id,filename::text FROM library.photo_locations WHERE storage_location_key=$1 AND state='retained'
              AND file_id=$2 AND coalesce(relative_directory,'')=$3 AND filename::text<>$4
              AND library.portable_key(relative_path) COLLATE \"C\"=library.portable_path($3,$4) COLLATE \"C\"",
        )
        .bind(&scope.storage_location_key)
        .bind(self.same)
        .bind(&scope.folder)
        .bind(name)
        .fetch_optional(&mut *db)
        .await
        .map_err(database_error)?;
        // Both spellings are there on a disk that keeps them apart.
        let Some((place, _)) = old.filter(|(_, spelling)| !names.contains(spelling)) else {
            return Ok(());
        };
        if moving(db, Some(place)).await? {
            return Err(Error::unavailable("The file is being renamed."));
        }
        let path = NewPath {
            place,
            folder: &scope.folder,
            name,
            conflicting: false,
        };
        record_paths(db, &[path], "worker").await
    }

    /// After the history was written. A photo that is linked for the first time gets the
    /// standard name of the post, unless it had one before.
    pub(super) async fn give_standard_name(
        &self,
        db: &mut PgConnection,
        scope: &MediaWorkScope,
        photo: i64,
        suffix: &str,
        view: &ArchiveView,
    ) -> Result<()> {
        if self.linked_before || had_standard_name(db, photo).await? {
            return Ok(());
        }
        // Only a file that was seen now and is in this archive can be renamed.
        let mut here = places(db, photo, &scope.storage_location_key).await?;
        here.retain(|place| {
            view.present.iter().any(|seen| {
                (seen.id, &seen.name, &seen.folder) == (place.id, &place.name, &place.folder)
            }) || place.folder == scope.folder && Some(&place.name) == self.found.as_ref()
        });
        let profile_folder = profile_folder(db, scope).await?;
        let Some(place) = place_to_rename(&here, &profile_folder) else {
            return Ok(());
        };
        let wanted = wanted_name(db, scope, suffix).await?;
        let listed: HashSet<String> = view
            .names
            .get(&place.folder)
            .into_iter()
            .flatten()
            .filter(|name| **name != place.name)
            .map(|name| collision_key(name))
            .collect();
        let mut free = None;
        for number in 1..=NAMES {
            let name = numbered(&wanted, number);
            let holder = NameUse {
                other_file: listed.contains(&collision_key(&name)),
                other_place: taken(db, scope, &place.folder, &name, Some(place.id)).await?,
                ..NameUse::default()
            }
            .holder();
            if holder == Holder::Nobody {
                free = Some(name);
                break;
            }
        }
        let Some(name) = free else { return Ok(()) };
        // The photo is linked in any case. Something else may be happening to its file.
        let mut attempt = db.begin().await.map_err(database_error)?;
        let request = MoveRequest::Rename {
            folder: &place.folder,
            name: &name,
        };
        match request_in(&mut attempt, place.id, &request, "worker").await {
            Ok(_) => attempt.commit().await.map_err(database_error),
            Err(error) if error.kind == muselens_core::ErrorKind::Conflict => {
                attempt.rollback().await.map_err(database_error)?;
                tracing::warn!(event="photo_keeps_its_name",place_id=place.id,error_type=%error.code,stage="standard_name","The photo keeps its name");
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
}

/// Later checks compare photos that look alike.
pub(super) async fn record_similarity(
    db: &mut PgConnection,
    photo: i64,
    view: &ArchiveView,
) -> Result<()> {
    let Some(hashes) = &view.similarity else {
        return Ok(());
    };
    let bits = |hash: u64| format!("{hash:064b}");
    sqlx::query(
        "INSERT INTO library.photo_hashes(file_id,phash,dhash,ahash,hash_profile)
         VALUES($1,$2::text::bit(64),$3::text::bit(64),$4::text::bit(64),$5) ON CONFLICT(file_id) DO NOTHING",
    )
    .bind(photo)
    .bind(bits(hashes.phash))
    .bind(bits(hashes.dhash))
    .bind(bits(hashes.ahash))
    .bind(&hashes.profile)
    .execute(db)
    .await
    .map_err(database_error)?;
    Ok(())
}

async fn taken(
    db: &mut PgConnection,
    scope: &MediaWorkScope,
    folder: &str,
    name: &str,
    except: Option<i64>,
) -> Result<bool> {
    sqlx::query_scalar("SELECT library.name_taken($1,$2,$3,$4)")
        .bind(&scope.storage_location_key)
        .bind(folder)
        .bind(name)
        .bind(except)
        .fetch_one(db)
        .await
        .map_err(database_error)
}

/// The standard name of this slide. Without a publication date, the day when the post was
/// first seen.
async fn wanted_name(
    db: &mut PgConnection,
    scope: &MediaWorkScope,
    suffix: &str,
) -> Result<String> {
    let day = match &scope.publication_calendar_date {
        Some(day) => NaiveDate::parse_from_str(day, "%Y-%m-%d")
            .map_err(|_| Error::conflict("Stored publication date is invalid."))?,
        None => {
            let seen: String = sqlx::query_scalar(
                "SELECT p.discovered_at FROM library.posts p JOIN library.post_photos s ON s.post_id=p.id WHERE s.id=$1",
            )
            .bind(scope.asset_id)
            .fetch_one(db)
            .await
            .map_err(database_error)?;
            DateTime::parse_from_rfc3339(&seen)
                .or_else(|_| DateTime::parse_from_rfc3339(&scope.observed_at))
                .map_err(|_| Error::conflict("Stored observation time is invalid."))?
                .with_timezone(&Utc)
                .date_naive()
        }
    };
    let slide = u32::try_from(scope.slide_index)
        .map_err(|_| Error::conflict("Stored slide number is invalid."))?;
    standard_name(day, &scope.username, &scope.shortcode, slide, suffix)
}

/// The place of the same photo that has this name in the folder. Only one whose record is
/// complete can get its file back.
async fn own_place(
    db: &mut PgConnection,
    scope: &MediaWorkScope,
    name: &str,
) -> Result<Option<(i64, String)>> {
    let bytes = &scope.byte_identity;
    sqlx::query_as(
        "SELECT l.id,l.filename::text FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id
         WHERE l.storage_location_key=$1 AND l.state='retained' AND l.relative_directory=$2
          AND library.portable_key(l.relative_path) COLLATE \"C\"=library.portable_path($2,$3) COLLATE \"C\"
          AND (p.byte_size,p.sha256::text,p.sha512::text,p.blake3::text)=($4,$5,$6,$7)",
    )
    .bind(&scope.storage_location_key)
    .bind(&scope.folder)
    .bind(name)
    .bind(bytes.byte_size as i64)
    .bind(&bytes.sha256)
    .bind(&bytes.sha512)
    .bind(&bytes.blake3)
    .fetch_optional(db)
    .await
    .map_err(database_error)
}

/// The name for a photo that is stored now. `names` are in the folder of the profile, and
/// none of them has these bytes.
pub(super) async fn destination(
    db: &mut PgConnection,
    scope: &MediaWorkScope,
    suffix: &str,
    names: &[String],
) -> Result<String> {
    let listed: HashSet<String> = names.iter().map(|name| collision_key(name)).collect();
    let wanted = wanted_name(db, scope, suffix).await?;
    for number in 1..=NAMES {
        let name = numbered(&wanted, number);
        let own = own_place(db, scope, &name).await?;
        let except = own.as_ref().map(|(id, _)| *id);
        let holder = NameUse {
            other_file: listed.contains(&collision_key(&name)),
            own_missing_place: own.is_some(),
            other_place: taken(db, scope, &scope.folder, &name, except).await?
                || moving(db, except).await?,
            ..NameUse::default()
        }
        .holder();
        match (holder, own) {
            (Holder::Nobody, _) => return Ok(name),
            // Its old spelling, so that the place gets its file back.
            (Holder::SamePhotoMissing, Some((_, spelling))) => return Ok(spelling),
            _ => {}
        }
    }
    Err(Error::conflict("Every name for this photo is taken."))
}
async fn moving(db: &mut PgConnection, place: Option<i64>) -> Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM library.processing_tasks
          WHERE library.moving_place(kind,state,details)=$1)",
    )
    .bind(place)
    .fetch_one(db)
    .await
    .map_err(database_error)
}

/// Keeps the chosen name until the publication is reserved. If something took it since it
/// was chosen, the next attempt chooses again.
pub(super) async fn hold_destination(
    db: &mut PgConnection,
    scope: &MediaWorkScope,
    name: &str,
) -> Result<()> {
    sqlx::query("SELECT library.lock_folder($1,$2)")
        .bind(&scope.storage_location_key)
        .bind(&scope.folder)
        .execute(&mut *db)
        .await
        .map_err(database_error)?;
    let own = own_place(db, scope, name).await?.map(|(id, _)| id);
    if taken(db, scope, &scope.folder, name, own).await? || moving(db, own).await? {
        return Err(Error::unavailable(
            "The name for the photo was taken. Another one is chosen.",
        ));
    }
    Ok(())
}
