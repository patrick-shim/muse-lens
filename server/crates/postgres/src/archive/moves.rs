//! Intents of the archive writer: rename, trash, restore and delete for good. The rules are in
//! `sql/compact/moves.sql`. The caller of a claim does the file operations.
use muselens_core::{Error, ErrorKind, Result};
use serde::Deserialize;
use sqlx::{FromRow, PgConnection, PgPool, Row};
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveRequest<'a> {
    Rename {
        folder: &'a str,
        name: &'a str,
    },
    Trash {
        also_the_last_copy: bool,
    },
    Restore {
        folder: &'a str,
        name: &'a str,
    },
    /// Out of the trash, for good.
    Delete,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveReason {
    StandardName,
    Trash,
    Restore,
    Delete,
}
/// A path below the root of the archive.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ArchivePath {
    pub folder: String,
    pub name: String,
}
/// Identity of a photo. Old records can lack SHA-512.
#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct PhotoBytes {
    pub byte_size: i64,
    pub sha256: String,
    pub sha512: Option<String>,
    pub blake3: String,
}
/// The one intent this program may carry out until the lease ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimedMove {
    pub id: Uuid,
    pub fence: i64,
    pub photo: i64,
    pub place: i64,
    pub root: String,
    pub reason: MoveReason,
    pub from: ArchivePath,
    pub to: ArchivePath,
    /// The owner was told that no other copy stays.
    pub also_the_last_copy: bool,
    /// The archive of the root, and the bytes that the file must have.
    pub archive: Uuid,
    pub bytes: PhotoBytes,
    /// The last recorded step. `intent` when no file was touched.
    pub step: String,
}
/// The intent of a file that was left in the working folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveSource {
    /// It is open, or a publication or another move writes in the archive.
    Busy,
    Unknown,
    Closed(Box<ClosedMove>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedMove {
    pub root: String,
    pub place: i64,
    pub from: ArchivePath,
    /// Where the place is now. `None` when its file is not kept any more.
    pub now: Option<ArchivePath>,
    pub bytes: PhotoBytes,
}
#[derive(Deserialize)]
struct Details {
    location_id: i64,
    storage_location_key: String,
    reason: MoveReason,
    from: ArchivePath,
    to: ArchivePath,
    last: bool,
    step: String,
}

/// Places whose last wish for a standard name could not be carried out and that still have
/// the name they had, or one beside it.
const KEPT: &str = "SELECT l.id AS place,coalesce(l.relative_directory,'') AS folder,
  last.details->'to'->>'name' AS name,last.finished_at,last.tries
 FROM (SELECT DISTINCT ON (details->>'location_id') details,state,finished_at,
   count(*) FILTER(WHERE state='stopped' AND details->>'reason'='standard_name') OVER (PARTITION BY details->>'location_id') AS tries
   FROM library.processing_tasks WHERE kind='move'
   ORDER BY details->>'location_id',created_at DESC,id) last
  JOIN library.photo_locations l ON l.id=(last.details->>'location_id')::bigint AND l.state='retained'
 WHERE last.state='stopped' AND last.details->>'reason'='standard_name'
  AND l.filename::text<>last.details->'to'->>'name'
  AND l.absent_at IS NULL AND NOT EXISTS(SELECT FROM library.events e WHERE e.file_id=l.file_id
   AND e.event_type='place_moved' AND e.location_id=l.id AND e.occurred_at>last.finished_at)";
const KEPT_TRIES: u32 = 12;

/// [`ArchiveMoves::request`] inside a transaction of the caller.
pub(crate) async fn request_in(
    db: &mut PgConnection,
    place: i64,
    wanted: &MoveRequest<'_>,
    requested_by: &str,
) -> Result<Option<Uuid>> {
    let (why, folder, name, last) = match *wanted {
        MoveRequest::Rename { folder, name } => ("standard_name", Some(folder), Some(name), false),
        MoveRequest::Trash { also_the_last_copy } => ("trash", None, None, also_the_last_copy),
        MoveRequest::Restore { folder, name } => ("restore", Some(folder), Some(name), false),
        MoveRequest::Delete => ("delete", None, None, true),
    };
    sqlx::query_scalar("SELECT library.request_move($1,$2,$3,$4,$5,$6)")
        .bind(place)
        .bind(why)
        .bind(folder)
        .bind(name)
        .bind(requested_by)
        .bind(last)
        .fetch_one(db)
        .await
        .map_err(crate::rule_error)
}

#[derive(Clone)]
pub struct ArchiveMoves {
    pool: PgPool,
}
impl ArchiveMoves {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    /// The intent, the same one for a repeated request. `None`: this is the last copy and
    /// the owner was not told so.
    pub async fn request(
        &self,
        place: i64,
        wanted: &MoveRequest<'_>,
        requested_by: &str,
    ) -> Result<Option<Uuid>> {
        let mut db = self.pool.acquire().await.map_err(crate::rule_error)?;
        request_in(&mut db, place, wanted, requested_by).await
    }
    /// Names that could not be given are asked for again: ten minutes after the first time,
    /// each time twice as long, at most a day, and [`KEPT_TRIES`] times in all. What the
    /// owner did meanwhile stays. Returns how many were asked for.
    pub async fn ask_again(&self) -> Result<usize> {
        let due: Vec<(i64, String, String)> = sqlx::query_as(&format!(
            "SELECT place,folder,name FROM ({KEPT}) kept WHERE tries<{KEPT_TRIES}
              AND finished_at<clock_timestamp()-least(interval '1 day',interval '10 minutes'*2^(tries-1))
             ORDER BY finished_at"
        ))
        .fetch_all(&self.pool)
        .await
        .map_err(crate::rule_error)?;
        let mut asked = 0;
        for (place, folder, name) in due {
            let wanted = MoveRequest::Rename {
                folder: &folder,
                name: &name,
            };
            match self.request(place, &wanted, "worker").await {
                Ok(_) => asked += 1,
                // Something else has the name or the place now. That costs no try, and the
                // others are asked for all the same.
                Err(error) if error.kind == ErrorKind::Conflict => (),
                Err(error) => return Err(error),
            }
        }
        Ok(asked)
    }
    /// How many photos wait for the name that they should have.
    pub async fn kept_names(&self) -> Result<u64> {
        let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM ({KEPT}) kept"))
            .fetch_one(&self.pool)
            .await
            .map_err(crate::rule_error)?;
        Ok(u64::try_from(count).unwrap_or(0))
    }
    /// The next intent, also one that another program left unfinished. `None` while
    /// something else writes in the archive.
    pub async fn claim(&self, worker: Uuid, lease: Duration) -> Result<Option<ClaimedMove>> {
        // One transaction, so that a failure of a later read does not keep the lease.
        let mut transaction = self.pool.begin().await.map_err(crate::rule_error)?;
        // The owner may switch the archive off soon. Only what was started is finished.
        if crate::base::maintenance::standstill(&mut *transaction)
            .await?
            .is_some()
            && !sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT FROM library.processing_tasks WHERE kind='move' AND state='processing')",
            )
            .fetch_one(&mut *transaction)
            .await
            .map_err(crate::rule_error)?
        {
            return Ok(None);
        }
        let row = sqlx::query(
            "SELECT id,fence_generation,file_id,details FROM library.claim_move($1,$2)",
        )
        .bind(worker)
        .bind(seconds(lease)?)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(crate::rule_error)?;
        let Some(row) = row else {
            // It can have stopped intents whose place changed.
            transaction.commit().await.map_err(crate::rule_error)?;
            return Ok(None);
        };
        let details: Details = serde_json::from_value(row.get("details"))
            .map_err(|_| Error::conflict("Stored move data is invalid."))?;
        let photo: i64 = row.get("file_id");
        let bytes: PhotoBytes = sqlx::query_as(
            "SELECT byte_size,sha256::text AS sha256,sha512::text AS sha512,blake3::text AS blake3
             FROM library.photos WHERE id=$1",
        )
        .bind(photo)
        .fetch_one(&mut *transaction)
        .await
        .map_err(crate::rule_error)?;
        let archive: Option<Uuid> = sqlx::query_scalar(
            "SELECT archive_uuid FROM library.storage_roots WHERE location_key=$1",
        )
        .bind(&details.storage_location_key)
        .fetch_one(&mut *transaction)
        .await
        .map_err(crate::rule_error)?;
        transaction.commit().await.map_err(crate::rule_error)?;
        Ok(Some(ClaimedMove {
            id: row.get("id"),
            fence: row.get("fence_generation"),
            photo,
            place: details.location_id,
            root: details.storage_location_key,
            reason: details.reason,
            from: details.from,
            to: details.to,
            also_the_last_copy: details.last,
            archive: archive.ok_or_else(|| Error::conflict("The archive has no identity."))?,
            bytes,
            step: details.step,
        }))
    }
    /// Record the step before its file operation and extend the lease. False: stop, the
    /// intent belongs to another program now.
    pub async fn step(&self, claim: &ClaimedMove, step: &str, lease: Duration) -> Result<bool> {
        sqlx::query_scalar("SELECT library.move_step($1,$2,$3,$4)")
            .bind(claim.id)
            .bind(claim.fence)
            .bind(step)
            .bind(seconds(lease)?)
            .fetch_one(&self.pool)
            .await
            .map_err(crate::rule_error)
    }
    /// The file is at `at` now. False as in [`Self::step`].
    pub async fn finish(&self, claim: &ClaimedMove, at: &ArchivePath) -> Result<bool> {
        self.close(claim, None, Some(at)).await
    }
    /// Give up. `at`: where this program left the file, or `None` when it did not move it.
    pub async fn stop(
        &self,
        claim: &ClaimedMove,
        problem: &str,
        at: Option<&ArchivePath>,
    ) -> Result<bool> {
        self.close(claim, Some(problem), at).await
    }
    /// Whether an open intent, a publication or a place other than `place` holds a name.
    pub async fn name_taken(
        &self,
        root: &str,
        at: &ArchivePath,
        place: Option<i64>,
    ) -> Result<bool> {
        sqlx::query_scalar("SELECT library.name_taken($1,$2,$3,$4)")
            .bind(root)
            .bind(&at.folder)
            .bind(&at.name)
            .bind(place)
            .fetch_one(&self.pool)
            .await
            .map_err(crate::rule_error)
    }
    /// Where the other copies of the photo should be, without those on their way to the
    /// trash. The same conditions as `library.other_copy`, in the same root.
    pub async fn other_copies(&self, claim: &ClaimedMove) -> Result<Vec<ArchivePath>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT coalesce(o.relative_directory,''),o.filename::text
             FROM library.photo_locations l JOIN library.photo_locations o ON o.file_id=l.file_id
              AND o.id<>l.id AND o.storage_location_key=l.storage_location_key
             WHERE l.id=$1 AND o.state IN ('retained','conflicting') AND o.absent_at IS NULL
              AND o.verified_at IS NOT NULL
              AND library.portable_key(o.relative_path)<>library.portable_key(l.relative_path)
              AND NOT EXISTS(SELECT FROM library.processing_tasks t
               WHERE library.moving_place(t.kind,t.state,t.details)=o.id AND t.details->>'reason'='trash')
             ORDER BY o.id",
        )
        .bind(claim.place)
        .fetch_all(&self.pool)
        .await
        .map_err(crate::rule_error)?;
        Ok(rows
            .into_iter()
            .map(|(folder, name)| ArchivePath { folder, name })
            .collect())
    }
    /// What is known about an intent whose file was left behind.
    pub async fn source(&self, id: Uuid) -> Result<MoveSource> {
        let row = sqlx::query(
            "SELECT t.state IN ('waiting','processing') OR EXISTS(SELECT FROM library.processing_tasks o
               WHERE (o.kind='publish' AND o.state IN ('leased','processing','publishing'))
                OR (o.kind='move' AND o.state='processing')) AS busy,
              t.details->>'storage_location_key' AS root,l.id AS place,
              t.details->'from'->>'folder' AS from_folder,t.details->'from'->>'name' AS from_name,
              l.state IN ('retained','conflicting','trashed') AS kept,
              coalesce(l.relative_directory,'') AS folder,l.filename::text AS name,
              p.byte_size,p.sha256::text AS sha256,p.sha512::text AS sha512,p.blake3::text AS blake3
             FROM library.processing_tasks t
              JOIN library.photo_locations l ON l.id=(t.details->>'location_id')::bigint
              JOIN library.photos p ON p.id=l.file_id
             WHERE t.id=$1 AND t.kind='move'",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(crate::rule_error)?;
        let Some(row) = row else {
            return Ok(MoveSource::Unknown);
        };
        if row.get("busy") {
            return Ok(MoveSource::Busy);
        }
        let path = |folder, name| ArchivePath {
            folder: row.get(folder),
            name: row.get(name),
        };
        Ok(MoveSource::Closed(Box::new(ClosedMove {
            root: row.get("root"),
            place: row.get("place"),
            from: path("from_folder", "from_name"),
            now: row.get::<bool, _>("kept").then(|| path("folder", "name")),
            bytes: PhotoBytes::from_row(&row).map_err(crate::rule_error)?,
        })))
    }
    async fn close(
        &self,
        claim: &ClaimedMove,
        problem: Option<&str>,
        at: Option<&ArchivePath>,
    ) -> Result<bool> {
        sqlx::query_scalar("SELECT library.close_move($1,$2,$3,$4,$5)")
            .bind(claim.id)
            .bind(claim.fence)
            .bind(problem)
            .bind(at.map(|path| path.folder.as_str()))
            .bind(at.map(|path| path.name.as_str()))
            .fetch_one(&self.pool)
            .await
            .map_err(crate::rule_error)
    }
}
fn seconds(lease: Duration) -> Result<i32> {
    i32::try_from(lease.as_secs()).map_err(|_| Error::invalid("The lease is too long."))
}
