//! What the library knows about the files on the NAS: the facts that
//! `muselens_core::archive::archive_plan` compares with a listing, and the statements that register
//! what was found. [`apply`] carries out a group of a plan.
//!
//! The check before a collection and `muselens-sync-library` register through the same
//! statements. The caller locks the photos first.
use crate::{database_error, rule_error};
use chrono::{DateTime, Utc};
use muselens_core::{
    Result,
    archive::archive_plan::{KnownPlace, PhotoFacts, PlaceState, Stamp, is_skipped},
    photos::media::ByteIdentity,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Row, pool::PoolConnection, postgres::PgRow};
use std::collections::{HashMap, HashSet};

mod apply;
pub use apply::{Applied, Eyes, Read, apply};

const BATCH: usize = 2000;
const PHOTO: &str = "byte_size bigint,sha256 text,sha512 text,blake3 text,detected_mime_type text,image_format text,
 pixel_width integer,pixel_height integer,display_width integer,display_height integer,color_mode text,
 bits_per_channel integer,has_alpha boolean,frame_count integer,is_animated boolean,exif_orientation integer,
 exif_present boolean,exif_sha256 text,icc_profile_sha256 text,metadata_extractor text,
 metadata_extractor_version text,metadata_error text,phash text,dhash text,ahash text";
const FIELDS: &str = "detected_mime_type,image_format,pixel_width,pixel_height,display_width,display_height,color_mode,
 bits_per_channel,has_alpha,frame_count,is_animated,exif_orientation,exif_present,exif_sha256,icc_profile_sha256,
 metadata_extractor,metadata_extractor_version,metadata_error";

/// Who changes the library, and in which run.
#[derive(Clone, Debug)]
pub struct Run {
    pub actor: &'static str,
    pub id: String,
    /// The time of every change, as the text columns have it.
    pub now: String,
}
impl Run {
    pub fn new(actor: &'static str, id: String) -> Self {
        let now = Utc::now().to_rfc3339();
        Self { actor, id, now }
    }
}
/// A file with proven bytes.
#[derive(Clone, Debug)]
pub struct FileRow<'a> {
    pub path: &'a str,
    pub identity: &'a ByteIdentity,
    pub modified_ns: i64,
}

pub async fn connect(pool: &PgPool) -> Result<PoolConnection<Postgres>> {
    pool.acquire().await.map_err(database_error)
}
pub fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}
/// Whether the library can hold this path. The columns refuse the same characters.
pub fn can_hold(path: &str) -> bool {
    !path.contains(|letter: char| letter.is_control() || letter == '\\')
}

/// Adds the photos of `muselens_media::library::inventory::record` rows. For a known photo it adds
/// the facts that it still lacks. `profile` names how the similarity hashes were made.
pub async fn write_photos(
    db: &mut PgConnection,
    rows: &[Value],
    profile: &str,
    now: &str,
) -> Result<()> {
    let values = FIELDS
        .split(',')
        .map(|field| format!("r.{}", field.trim()))
        .collect::<Vec<_>>()
        .join(",");
    let statements = [
        // Add the missing third hash and inspection facts. Image facts are replaced as
        // one set, only where the current extractor has not recorded them yet.
        format!(
            "UPDATE library.photos p SET sha512=r.sha512,hash_completeness='complete_triple_hash'
             FROM jsonb_to_recordset($1) AS r({PHOTO})
             WHERE (p.byte_size,p.sha256::text,p.blake3::text)=(r.byte_size,r.sha256,r.blake3) AND p.sha512 IS NULL"
        ),
        format!(
            "UPDATE library.photos p SET ({FIELDS})=ROW({values}) FROM jsonb_to_recordset($1) AS r({PHOTO})
             WHERE (p.byte_size,p.sha256::text,p.blake3::text)=(r.byte_size,r.sha256,r.blake3)
              AND p.bits_per_channel IS NULL AND r.metadata_error IS NULL"
        ),
    ];
    let insert = format!(
        "INSERT INTO library.photos(byte_size,sha256,sha512,blake3,hash_completeness,{FIELDS},created_at,first_observed_at)
         SELECT r.byte_size,r.sha256,r.sha512,r.blake3,'complete_triple_hash',{values},$2,$2
         FROM jsonb_to_recordset($1) AS r({PHOTO}) ON CONFLICT(byte_size,sha256,blake3) DO NOTHING"
    );
    let hashes = format!(
        "INSERT INTO library.photo_hashes(file_id,phash,dhash,ahash,hash_profile)
         SELECT p.id,r.phash::bit(64),r.dhash::bit(64),r.ahash::bit(64),$2
         FROM jsonb_to_recordset($1) AS r({PHOTO})
         JOIN library.photos p ON (p.byte_size,p.sha256::text,p.blake3::text)=(r.byte_size,r.sha256,r.blake3)
         WHERE r.phash IS NOT NULL
         ON CONFLICT(file_id) DO UPDATE SET phash=excluded.phash,dhash=excluded.dhash,ahash=excluded.ahash,
          hash_profile=excluded.hash_profile,computed_at=clock_timestamp()"
    );
    let mut unique = HashSet::new();
    let rows: Vec<&Value> = rows
        .iter()
        .filter(|row| unique.insert((&row["byte_size"], &row["sha256"], &row["blake3"])))
        .collect();
    for batch in rows.chunks(BATCH) {
        let batch = json!(batch);
        for statement in &statements {
            let query = sqlx::query(statement).bind(&batch);
            query.execute(&mut *db).await.map_err(database_error)?;
        }
        for (statement, second) in [(&insert, now), (&hashes, profile)] {
            let query = sqlx::query(statement).bind(&batch).bind(second);
            query.execute(&mut *db).await.map_err(database_error)?;
        }
    }
    Ok(())
}
/// Registers files of known photos. The first file has the name. Another one that differs
/// only in case or Unicode form is recorded as conflicting. Returns how many were added.
pub async fn add_places(
    db: &mut PgConnection,
    root: &str,
    files: &[FileRow<'_>],
    now: &str,
) -> Result<u64> {
    let mut added = 0;
    for batch in files.chunks(BATCH) {
        let rows: Vec<_> = batch
            .iter()
            .map(|file| {
                let ((folder, name), id) = (split(file.path), file.identity);
                json!({"folder":folder,"name":name,"byte_size":id.byte_size,"sha256":id.sha256,
                    "sha512":id.sha512,"blake3":id.blake3,"mtime":file.modified_ns})
            })
            .collect();
        let done = sqlx::query(
            "WITH r AS MATERIALIZED (SELECT * FROM jsonb_to_recordset($1) AS r(folder text,name text,byte_size bigint,sha256 text,sha512 text,blake3 text,mtime bigint)),
             arrived AS (UPDATE library.photos p SET added_at=clock_timestamp(),added_via='owner' FROM r
              WHERE (p.byte_size,p.sha256::text,p.blake3::text)=(r.byte_size,r.sha256,r.blake3)
               AND NOT EXISTS(SELECT FROM library.photo_locations l WHERE l.file_id=p.id AND l.state<>'filtered'))
             INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,
              observed_byte_size,observed_mtime_ns,created_at,verified_at,last_seen_at)
             SELECT p.id,$2,r.folder,r.name,
              CASE WHEN row_number() OVER(PARTITION BY library.portable_path(r.folder,r.name) COLLATE \"C\" ORDER BY r.folder COLLATE \"C\",r.name COLLATE \"C\")>1
               OR EXISTS(SELECT FROM library.photo_locations o WHERE o.storage_location_key=$2 AND o.state='retained'
                AND library.portable_key(o.relative_path) COLLATE \"C\"=library.portable_path(r.folder,r.name) COLLATE \"C\")
               THEN 'conflicting' ELSE 'retained' END,r.byte_size,r.mtime,$3,$3,$3
             FROM r JOIN library.photos p ON (p.byte_size,p.sha256::text,p.sha512::text,p.blake3::text)=(r.byte_size,r.sha256,r.sha512,r.blake3)",
        )
        .bind(json!(rows))
        .bind(root)
        .bind(now)
        .execute(&mut *db)
        .await
        .map_err(rule_error)?;
        added += done.rows_affected();
    }
    Ok(added)
}
/// Ends places whose file is not there any more, also in the trash. Returns how many had not
/// ended before.
pub async fn mark_missing(
    db: &mut PgConnection,
    places: &[i64],
    reason: &str,
    run: &Run,
) -> Result<u64> {
    let done = sqlx::query(
        "WITH gone AS (
           UPDATE library.photo_locations SET state='missing',verified_at=$2,absent_at=NULL,asked_at=NULL
           WHERE id=ANY($1) AND state IN ('retained','conflicting','trashed') RETURNING id,file_id,storage_location_key,relative_path)
         INSERT INTO library.events(event_type,occurred_at,actor,file_id,location_id,source_key,detail)
         SELECT 'library_sync',clock_timestamp(),$5,file_id,id,
           jsonb_build_array($3::text,id)::text,
           jsonb_build_object('action','missing','reason',$4::text,'storage_location_key',storage_location_key,'relative_path',relative_path)
         FROM gone",
    )
    .bind(places)
    .bind(&run.now)
    .bind(&run.id)
    .bind(reason)
    .bind(run.actor)
    .execute(db)
    .await
    .map_err(rule_error)?;
    Ok(done.rows_affected())
}
/// The file of each place was seen with this size and time, which also ends an absence.
/// Returns how many places are still on the NAS.
pub async fn refresh(db: &mut PgConnection, seen: &[(i64, Stamp)], now: &str) -> Result<u64> {
    let mut done = 0;
    for batch in seen.chunks(BATCH) {
        let rows: Vec<_> = batch
            .iter()
            .map(|(id, stamp)| json!({"id":id,"size":stamp.size,"mtime":stamp.modified_ns}))
            .collect();
        done += sqlx::query(
            "UPDATE library.photo_locations l SET observed_byte_size=r.size,observed_mtime_ns=r.mtime,verified_at=$2,last_seen_at=$2,absent_at=NULL,asked_at=NULL
             FROM jsonb_to_recordset($1) AS r(id bigint,size bigint,mtime bigint) WHERE l.id=r.id AND l.state IN ('retained','conflicting')",
        )
        .bind(json!(rows))
        .bind(now)
        .execute(&mut *db)
        .await
        .map_err(rule_error)?
        .rows_affected();
    }
    Ok(done)
}

/// The part of the library that is compared.
#[derive(Clone, Copy, Debug)]
pub struct Area<'a> {
    pub root: &'a str,
    pub folder: &'a str,
    /// The photos of this profile's posts belong to it, wherever they are.
    pub profile: i64,
    /// Also every place of these photos.
    pub photos: &'a [i64],
    /// Also what is registered at these paths.
    pub paths: &'a [String],
}
/// The places in an area, and whatever else is registered at one of their paths. Every
/// change of a place changes its row version. `LIMIT 1` (one place at most is retained at a path)
/// and `OFFSET 0` keep the database looking each name up: it expects far more of them than there
/// are, and would work out the key of every place of the library instead.
pub async fn places(db: &mut PgConnection, area: Area<'_>) -> Result<Vec<KnownPlace>> {
    let rows = sqlx::query(
        "WITH here AS MATERIALIZED (SELECT library.portable_key($2) AS folder),
         inside AS MATERIALIZED (
          SELECT l.id FROM library.photo_locations l,here WHERE l.storage_location_key=$1 AND l.state='retained'
           AND library.portable_key(l.relative_path) COLLATE \"C\">=here.folder||'/' AND library.portable_key(l.relative_path) COLLATE \"C\"<here.folder||'0'
          UNION ALL SELECT l.id FROM library.photo_locations l,here WHERE l.storage_location_key=$1 AND l.state='conflicting'
           AND library.portable_key(l.relative_path) COLLATE \"C\">=here.folder||'/' AND library.portable_key(l.relative_path) COLLATE \"C\"<here.folder||'0'),
         related AS MATERIALIZED (
          SELECT l.id,l.state,l.relative_path FROM library.photo_locations l WHERE l.storage_location_key=$1
           AND l.state IN ('retained','conflicting','trashed','missing','deleted') AND l.file_id IN (
            SELECT a.file_id FROM library.post_photos a JOIN library.posts p ON p.id=a.post_id WHERE p.profile_id=$3 AND a.file_id IS NOT NULL
            UNION SELECT unnest($4::bigint[]))),
         names AS MATERIALIZED (
          SELECT library.portable_key(path) AS name FROM unnest($5::text[]) path
          UNION SELECT library.portable_key(relative_path) FROM related WHERE state IN ('retained','conflicting') AND id NOT IN (SELECT id FROM inside)),
         every AS (
          SELECT id FROM inside UNION SELECT id FROM related
          UNION SELECT l.id FROM names CROSS JOIN LATERAL (SELECT l.id FROM library.photo_locations l
           WHERE l.storage_location_key=$1 AND l.state='retained'
            AND library.portable_key(l.relative_path) COLLATE \"C\"=names.name COLLATE \"C\" LIMIT 1) l
          UNION SELECT l.id FROM names CROSS JOIN LATERAL (SELECT l.id FROM library.photo_locations l
           WHERE l.storage_location_key=$1 AND l.state='conflicting'
            AND library.portable_key(l.relative_path) COLLATE \"C\"=names.name COLLATE \"C\" OFFSET 0) l)
         SELECT l.* FROM every CROSS JOIN LATERAL (
          SELECT l.id,l.file_id,l.relative_path,l.state,l.observed_byte_size,l.observed_mtime_ns,l.absent_at,l.asked_at,l.created_at,
           l.xmin::text::bigint AS row_version,p.byte_size
          FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id WHERE l.id=every.id OFFSET 0) l ORDER BY l.id",
    )
    .bind(area.root)
    .bind(area.folder)
    .bind(area.profile)
    .bind(area.photos)
    .bind(area.paths)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(known_places(rows))
}
/// Every place of the whole archive, also those that ended.
pub async fn all_places(db: &mut PgConnection, root: &str) -> Result<Vec<KnownPlace>> {
    let rows = sqlx::query(
        "SELECT l.id,l.file_id,l.relative_path,l.state,l.observed_byte_size,l.observed_mtime_ns,l.absent_at,l.asked_at,l.created_at,
          l.xmin::text::bigint AS row_version,p.byte_size
         FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id WHERE l.storage_location_key=$1
          AND l.state IN ('retained','conflicting','trashed','missing','deleted') ORDER BY l.id",
    )
    .bind(root)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(known_places(rows))
}
fn known_places(rows: Vec<PgRow>) -> Vec<KnownPlace> {
    let mut places = Vec::with_capacity(rows.len());
    for row in rows {
        let state = match row.get::<&str, _>("state") {
            "retained" => PlaceState::Present,
            "conflicting" => PlaceState::Conflicting,
            "trashed" => PlaceState::Trashed,
            _ => PlaceState::Gone,
        };
        let path: String = row.get("relative_path");
        // A listing leaves these out too, so nothing can be said about them.
        if is_skipped(&path) && matches!(state, PlaceState::Present | PlaceState::Conflicting) {
            continue;
        }
        let size: Option<i64> = row.get("observed_byte_size");
        let modified: Option<i64> = row.get("observed_mtime_ns");
        places.push(KnownPlace {
            id: row.get("id"),
            photo: row.get("file_id"),
            photo_size: row.get::<i64, _>("byte_size").cast_unsigned(),
            path,
            state,
            stamp: size.zip(modified).map(|(size, modified_ns)| Stamp {
                size: size.cast_unsigned(),
                modified_ns,
            }),
            absent_since: row.get("absent_at"),
            asked_since: row.get("asked_at"),
            registered_at: DateTime::parse_from_rfc3339(row.get("created_at"))
                .map_or(DateTime::UNIX_EPOCH, |time| time.to_utc()),
            row_version: row.get("row_version"),
        });
    }
    places
}
/// The known photo with each identity. An old record without SHA-512 counts.
pub async fn known_photos(
    db: &mut PgConnection,
    identities: &[&ByteIdentity],
) -> Result<Vec<Option<i64>>> {
    let sizes: Vec<i64> = identities.iter().map(|id| id.byte_size as i64).collect();
    let column = |hash: fn(&ByteIdentity) -> &str| -> Vec<&str> {
        identities.iter().map(|id| hash(id)).collect()
    };
    sqlx::query_scalar(
        "SELECT p.id FROM unnest($1::bigint[],$2::text[],$3::text[],$4::text[]) WITH ORDINALITY f(size,sha256,sha512,blake3,at)
         LEFT JOIN library.photos p ON (p.byte_size,p.sha256::text,p.blake3::text)=(f.size,f.sha256,f.blake3)
          AND (p.sha512 IS NULL OR p.sha512::text=f.sha512) ORDER BY f.at",
    )
    .bind(sizes)
    .bind(column(|id| &id.sha256))
    .bind(column(|id| &id.sha512))
    .bind(column(|id| &id.blake3))
    .fetch_all(db)
    .await
    .map_err(database_error)
}
pub async fn photo_facts(
    db: &mut PgConnection,
    photos: &[i64],
) -> Result<HashMap<i64, PhotoFacts>> {
    let rows = sqlx::query(
        "SELECT id,coalesce(added_via='owner',false) AS by_owner,EXISTS(SELECT FROM library.post_photos WHERE file_id=p.id) AS has_post,
          EXISTS(SELECT FROM library.photo_links WHERE file_id=p.id AND reason='edited') AS is_edit,added_at
         FROM library.photos p WHERE id=ANY($1)",
    )
    .bind(photos)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    let facts = rows.into_iter().map(|row| {
        let facts = PhotoFacts {
            by_owner: row.get("by_owner"),
            has_post: row.get("has_post"),
            is_edit: row.get("is_edit"),
            added_at: row.get("added_at"),
        };
        (row.get("id"), facts)
    });
    Ok(facts.collect())
}
/// Paths that the archive writer or a publication may be changing now.
pub async fn open_paths(db: &mut PgConnection, root: &str) -> Result<Vec<String>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT end_of->>'folder',end_of->>'name' FROM library.processing_tasks t
          CROSS JOIN LATERAL (VALUES(t.details->'from'),(t.details->'to')) ends(end_of)
         WHERE t.kind='move' AND t.state IN ('waiting','processing') AND t.details->>'storage_location_key'=$1
         UNION ALL SELECT coalesce(fact->>'relative_directory',''),fact->>'filename' FROM library.processing_tasks t
          JOIN library.events e ON e.event_type='archive_publication' AND e.task_id=t.id
          CROSS JOIN LATERAL library.fact_detail('archive_publication',e.source_key) fact
         WHERE t.kind='publish' AND t.state IN ('leased','processing','publishing') AND e.detail->>'storage_location_key'=$1",
    )
    .bind(root)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    let join = |(folder, name): (String, String)| match folder.as_str() {
        "" => name,
        _ => format!("{folder}/{name}"),
    };
    Ok(rows.into_iter().map(join).collect())
}
/// The folders into which profiles are saved.
pub async fn profile_folders(db: &mut PgConnection) -> Result<Vec<String>> {
    sqlx::query_scalar(
        "SELECT DISTINCT download_folder_name FROM library.profiles
         WHERE deleted_at IS NULL AND download_folder_name IS NOT NULL",
    )
    .fetch_all(db)
    .await
    .map_err(database_error)
}
/// These missing places wait for the owner from now on. Returns until when a place of them was
/// first asked about, which names the question.
pub async fn ask_about(
    db: &mut PgConnection,
    places: &[i64],
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>> {
    sqlx::query(
        "UPDATE library.photo_locations SET asked_at=$2 WHERE id=ANY($1) AND asked_at IS NULL
         AND absent_at IS NOT NULL AND state IN ('retained','conflicting')",
    )
    .bind(places)
    .bind(now)
    .execute(&mut *db)
    .await
    .map_err(rule_error)?;
    sqlx::query_scalar("SELECT max(asked_at) FROM library.photo_locations WHERE id=ANY($1)")
        .bind(places)
        .fetch_one(db)
        .await
        .map_err(database_error)
}
/// What a file should contain.
#[derive(Clone, Debug)]
pub struct Recorded {
    pub path: String,
    pub byte_size: i64,
    pub sha256: String,
    pub blake3: String,
}
pub async fn recorded(db: &mut PgConnection, places: &[i64]) -> Result<Vec<Recorded>> {
    let rows = sqlx::query(
        "SELECT l.relative_path,p.byte_size,p.sha256::text AS sha256,p.blake3::text AS blake3
         FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id
         WHERE l.id=ANY($1) AND l.state IN ('retained','conflicting')",
    )
    .bind(places)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    let recorded = rows.into_iter().map(|row| Recorded {
        path: row.get("relative_path"),
        byte_size: row.get("byte_size"),
        sha256: row.get("sha256"),
        blake3: row.get("blake3"),
    });
    Ok(recorded.collect())
}
pub async fn registered_paths(db: &mut PgConnection, root: &str) -> Result<HashSet<String>> {
    let paths: Vec<String> = sqlx::query_scalar(
        "SELECT relative_path FROM library.photo_locations WHERE storage_location_key=$1 AND state IN ('retained','conflicting')",
    )
    .bind(root)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(paths.into_iter().collect())
}
