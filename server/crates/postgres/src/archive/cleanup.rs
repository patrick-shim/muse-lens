//! Photos that the archive holds more than once, photos that look alike, and the trash. The
//! files themselves are moved by the archive writer, see `moves`.
use crate::{
    archive::moves::{MoveRequest, request_in},
    base::reading::count,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, ErrorKind, Result,
    archive::cleanup::{Cleanup, SIDE_BY_SIDE, best_first, copies_changed, last_place, plan},
    contracts::cleanup::{
        DeleteForGood, PhotoCopy, SamePage, SamePhoto, SamePlan, SimilarGroup, SimilarPage,
        SimilarPhoto, TrashPage, TrashedPhoto,
    },
    names::photo_names::{is_standard, numbered},
    photos::lookalikes::{Look, groups},
};
use sqlx::{PgPool, Row, postgres::PgRow};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

/// Comparing every photo takes a few seconds, so the answer is kept this long.
const COMPARED_AGAIN: Duration = Duration::from_secs(10 * 60);
/// Names that are tried for a photo whose own one is taken.
const NAMES: u32 = 100;

/// Photos with several files, newest first, but not those whose files all are to stay. Two
/// records of one path are one file.
const SEVERAL: &str = "SELECT s.file_id FROM (SELECT l.file_id,array_agg(l.id) AS places FROM library.photo_locations l
   JOIN library.storage_roots r ON r.location_key=l.storage_location_key
   WHERE r.archive_uuid IS NOT NULL AND l.state IN ('retained','conflicting')
   GROUP BY l.file_id HAVING count(*)>1) s
  WHERE (SELECT count(DISTINCT library.portable_key(l.relative_path)) FROM library.photo_locations l WHERE l.id=ANY(s.places))>1
   AND NOT EXISTS(SELECT FROM library.events e WHERE e.file_id=s.file_id AND e.event_type='copies_kept'
    AND e.detail->'places'@>to_jsonb(s.places))
  ORDER BY s.file_id DESC";
const MOVES: &str =
    "SELECT DISTINCT ON (details->>'location_id') (details->>'location_id')::bigint AS place,
   state,error_type,details->>'reason' AS reason
  FROM library.processing_tasks WHERE kind='move' AND file_id=ANY($1)
  ORDER BY details->>'location_id',created_at DESC,id DESC";

/// The groups of photos that look alike, and when they were compared.
type Compared = Option<(Instant, Arc<Vec<Vec<i64>>>)>;

#[derive(Clone)]
pub struct CleanupRepository {
    pool: PgPool,
    compared: Arc<Mutex<Compared>>,
}

pub(crate) struct Move {
    open: bool,
    reason: String,
    problem: Option<String>,
}
/// Whether a file moves for this reason, and why it could not the last time.
pub(crate) fn moving(
    moves: &HashMap<i64, Move>,
    place: i64,
    reason: &str,
) -> (bool, Option<String>) {
    match moves.get(&place) {
        Some(last) if last.reason == reason => (last.open, last.problem.clone()),
        Some(last) => (last.open, None),
        None => (false, None),
    }
}
fn unreadable(_: sqlx::Error) -> Error {
    Error::internal("The stored photo is unreadable.")
}
fn size(row: &PgRow, name: &str) -> Result<Option<u32>> {
    let value: Option<i32> = row.try_get(name).map_err(unreadable)?;
    Ok(value.and_then(|value| u32::try_from(value).ok()))
}
/// What refuses a move because of the files, and not because the database is away.
fn changed(error: Error) -> Error {
    if error.kind == ErrorKind::Conflict {
        copies_changed()
    } else {
        error
    }
}

/// The last move of every file of these photos.
pub(crate) async fn moves(pool: &PgPool, photos: &[i64]) -> Result<HashMap<i64, Move>> {
    sqlx::query(MOVES)
        .bind(photos)
        .fetch_all(pool)
        .await
        .map_err(crate::database_error)?
        .iter()
        .map(|row| {
            let state: String = row.try_get("state")?;
            Ok((
                row.try_get("place")?,
                Move {
                    open: matches!(state.as_str(), "waiting" | "processing"),
                    reason: row.try_get("reason")?,
                    problem: row.try_get("error_type")?,
                },
            ))
        })
        .collect::<std::result::Result<_, sqlx::Error>>()
        .map_err(unreadable)
}

impl CleanupRepository {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            compared: Arc::default(),
        }
    }

    async fn several(&self) -> Result<Vec<i64>> {
        sqlx::query_scalar(SEVERAL)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)
    }
    /// These photos with all of their files, newest first.
    async fn same_photos(&self, wanted: &[i64]) -> Result<Vec<SamePhoto>> {
        let mut copies: HashMap<i64, Vec<PhotoCopy>> = HashMap::new();
        let moves = moves(&self.pool, wanted).await?;
        for row in sqlx::query(
            "WITH place AS MATERIALIZED (SELECT l.id,l.file_id,coalesce(l.relative_directory,'') COLLATE \"C\" AS folder,l.filename::text AS name
              FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
              WHERE r.archive_uuid IS NOT NULL AND l.file_id=ANY($1) AND l.state IN ('retained','conflicting')),
             -- Once for each folder, as it takes long for thousands of files.
             owned AS MATERIALIZED (SELECT f.folder,ARRAY(SELECT u.username::text FROM library.profiles u WHERE u.deleted_at IS NULL
               AND library.portable_key(u.download_folder_name::text)=library.portable_key(f.folder)
               ORDER BY u.username) AS usernames FROM (SELECT DISTINCT folder FROM place) f)
             SELECT p.id,p.file_id,p.folder,p.name,o.usernames FROM place p JOIN owned o ON o.folder=p.folder",
        )
        .bind(wanted)
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?
        {
            let place = row.try_get("id").map_err(unreadable)?;
            let name: String = row.try_get("name").map_err(unreadable)?;
            let (moving, problem) = moving(&moves, place, "trash");
            copies
                .entry(row.try_get("file_id").map_err(unreadable)?)
                .or_default()
                .push(PhotoCopy {
                    place,
                    folder: row.try_get("folder").map_err(unreadable)?,
                    standard_name: is_standard(&name),
                    name,
                    usernames: row.try_get("usernames").map_err(unreadable)?,
                    moving,
                    problem,
                });
        }
        sqlx::query(
            "SELECT m.id,m.byte_size,coalesce(m.display_width,m.pixel_width) AS width,
              coalesce(m.display_height,m.pixel_height) AS height,c.caption
             FROM library.photos m LEFT JOIN library.captions c ON c.id=m.current_caption_id
             WHERE m.id=ANY($1) ORDER BY m.id DESC",
        )
        .bind(wanted)
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?
        .iter()
        .map(|row| {
            let id = row.try_get("id").map_err(unreadable)?;
            let mut copies = copies.remove(&id).unwrap_or_default();
            best_first(&mut copies);
            Ok(SamePhoto {
                id,
                width: size(row, "width")?,
                height: size(row, "height")?,
                bytes: count(row, "byte_size")?,
                caption: row.try_get("caption").map_err(unreadable)?,
                copies,
            })
        })
        .collect::<Result<_>>()
    }

    async fn compare(&self) -> Result<Vec<Vec<i64>>> {
        let looks = sqlx::query(
            "SELECT h.file_id,h.phash::bigint AS phash,h.dhash::bigint AS dhash,hashtext(h.hash_profile) AS made
             FROM library.photo_hashes h WHERE EXISTS(SELECT FROM library.photo_locations l
              JOIN library.storage_roots r ON r.location_key=l.storage_location_key
              WHERE r.archive_uuid IS NOT NULL AND l.file_id=h.file_id AND l.state IN ('retained','conflicting'))",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?
        .iter()
        .map(|row| {
            Ok(Look {
                photo: row.try_get("file_id")?,
                phash: row.try_get::<i64, _>("phash")?.cast_unsigned(),
                dhash: row.try_get::<i64, _>("dhash")?.cast_unsigned(),
                made: row.try_get("made")?,
            })
        })
        .collect::<std::result::Result<Vec<_>, sqlx::Error>>()
        .map_err(unreadable)?;
        let apart: Vec<(i64, i64)> =
            sqlx::query_as("SELECT file_id,related_file_id FROM library.photo_links")
                .fetch_all(&self.pool)
                .await
                .map_err(crate::database_error)?;
        let apart: HashSet<_> = apart.into_iter().collect();
        // Away from the requests that wait.
        tokio::task::spawn_blocking(move || groups(looks, &apart))
            .await
            .map_err(|_| Error::internal("The photos could not be compared."))
    }
    async fn compared(&self) -> Result<Arc<Vec<Vec<i64>>>> {
        // Whoever comes meanwhile waits for the same answer.
        let mut kept = self.compared.lock().await;
        if let Some((at, found)) = kept.as_ref()
            && at.elapsed() < COMPARED_AGAIN
        {
            return Ok(Arc::clone(found));
        }
        let found = Arc::new(self.compare().await?);
        *kept = Some((Instant::now(), Arc::clone(&found)));
        Ok(found)
    }

    async fn back_to(&self, place: i64, folder: &str, name: &str, who: &str) -> Result<()> {
        // Another spelling of the same folder cannot be beside it.
        let there: Option<String> = sqlx::query_scalar(
            "SELECT l.relative_directory FROM library.photo_locations l WHERE l.state='retained'
              AND l.storage_location_key=(SELECT storage_location_key FROM library.photo_locations WHERE id=$1)
              AND library.portable_key(coalesce(l.relative_directory,'')) COLLATE \"C\"=library.portable_key($2) COLLATE \"C\" LIMIT 1",
        )
        .bind(place)
        .bind(folder)
        .fetch_optional(&self.pool)
        .await
        .map_err(crate::database_error)?
        .flatten();
        let folder = there.as_deref().unwrap_or(folder);
        for number in 1..=NAMES {
            let name = numbered(name, number);
            let free: bool = sqlx::query_scalar(
                "SELECT NOT library.name_taken(storage_location_key,$2,$3,id) FROM library.photo_locations WHERE id=$1",
            )
            .bind(place)
            .bind(folder)
            .bind(&name)
            .fetch_one(&self.pool)
            .await
            .map_err(crate::database_error)?;
            if !free {
                continue;
            }
            let wanted = MoveRequest::Restore {
                folder,
                name: &name,
            };
            let mut db = self.pool.acquire().await.map_err(crate::database_error)?;
            return request_in(&mut db, place, &wanted, who)
                .await
                .map(|_| ())
                .map_err(changed);
        }
        Err(copies_changed())
    }
}

#[async_trait::async_trait]
impl Cleanup for CleanupRepository {
    async fn same(&self, before: Option<i64>, limit: u16) -> Result<SamePage> {
        let every = self.several().await?;
        let mut left = every
            .iter()
            .copied()
            .filter(|photo| before.is_none_or(|before| *photo < before));
        let wanted: Vec<i64> = left.by_ref().take(limit.into()).collect();
        let next_cursor = left
            .next()
            .and(wanted.last())
            .map(std::string::ToString::to_string);
        let photos = self.same_photos(&wanted).await?;
        Ok(SamePage {
            photos,
            total: every.len() as u64,
            next_cursor,
        })
    }

    async fn same_plan(&self, before: Option<i64>, limit: u16) -> Result<SamePlan> {
        let every = self.several().await?;
        Ok(plan(self.same_photos(&every).await?, before, limit))
    }

    async fn similar(&self, before: Option<i64>, limit: u16) -> Result<SimilarPage> {
        let every = self.compared().await?;
        let mut left = every
            .iter()
            .filter(|group| before.is_none_or(|before| group[0] < before));
        let wanted: Vec<&Vec<i64>> = left.by_ref().take(limit.into()).collect();
        let next_cursor = left
            .next()
            .and(wanted.last())
            .map(|group| group[0].to_string());
        let shown: Vec<i64> = wanted
            .iter()
            .flat_map(|group| group.iter().take(SIDE_BY_SIDE).copied())
            .collect();
        // Without those that left the archive since they were compared.
        let mut photos: HashMap<i64, SimilarPhoto> = sqlx::query(
            "SELECT m.id,m.byte_size,coalesce(m.display_width,m.pixel_width) AS width,
              coalesce(m.display_height,m.pixel_height) AS height,c.caption,place.folder,place.name
             FROM library.photos m LEFT JOIN library.captions c ON c.id=m.current_caption_id
             CROSS JOIN LATERAL (SELECT coalesce(l.relative_directory,'') AS folder,l.filename::text AS name
              FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
              WHERE r.archive_uuid IS NOT NULL AND l.file_id=m.id AND l.state IN ('retained','conflicting')
              ORDER BY l.id LIMIT 1) place WHERE m.id=ANY($1)",
        )
        .bind(&shown)
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?
        .iter()
        .map(|row| {
            let id = row.try_get("id").map_err(unreadable)?;
            Ok((
                id,
                SimilarPhoto {
                    id,
                    width: size(row, "width")?,
                    height: size(row, "height")?,
                    bytes: count(row, "byte_size")?,
                    folder: row.try_get("folder").map_err(unreadable)?,
                    name: row.try_get("name").map_err(unreadable)?,
                    caption: row.try_get("caption").map_err(unreadable)?,
                },
            ))
        })
        .collect::<Result<_>>()?;
        let groups = wanted
            .iter()
            .filter_map(|group| {
                let (shown, more) = group.split_at(group.len().min(SIDE_BY_SIDE));
                let mut found: Vec<_> = shown.iter().filter_map(|id| photos.remove(id)).collect();
                let pixels = |one: &SimilarPhoto| {
                    u64::from(one.width.unwrap_or(0)) * u64::from(one.height.unwrap_or(0))
                };
                found.sort_by_key(|one| std::cmp::Reverse((pixels(one), one.bytes)));
                (found.len() > 1).then_some(SimilarGroup {
                    photos: found,
                    more: more.len() as u64,
                })
            })
            .collect();
        Ok(SimilarPage {
            groups,
            total: every.len() as u64,
            next_cursor,
        })
    }

    async fn keep_one(&self, photo: i64, keep: i64, trash: &[i64], who: &str) -> Result<u64> {
        if trash.is_empty() || trash.contains(&keep) {
            return Err(Error::invalid(
                "Choose one file to keep and others to move.",
            ));
        }
        let mut db = self.pool.begin().await.map_err(crate::database_error)?;
        // Two pages cannot each send the file away that the other one keeps.
        sqlx::query("SELECT FROM library.photos WHERE id=$1 FOR NO KEY UPDATE")
            .bind(photo)
            .execute(&mut *db)
            .await
            .map_err(crate::database_error)?;
        let places: Vec<(i64, String, bool)> = sqlx::query_as(
            "SELECT l.id,l.state,EXISTS(SELECT FROM library.processing_tasks t
               WHERE library.moving_place(t.kind,t.state,t.details)=l.id AND t.details->>'reason'='trash')
             FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
             WHERE r.archive_uuid IS NOT NULL AND l.file_id=$1",
        )
        .bind(photo)
        .fetch_all(&mut *db)
        .await
        .map_err(crate::database_error)?;
        let here = |state: &str| matches!(state, "retained" | "conflicting");
        let stays = places
            .iter()
            .any(|(place, state, leaves)| *place == keep && here(state) && !leaves);
        let mut asked = 0;
        for wanted in trash {
            match places.iter().find(|(place, ..)| place == wanted) {
                Some((_, state, _)) if stays && here(state) => {}
                // A repeated request, and it is done.
                Some((_, state, _)) if stays && state == "trashed" => continue,
                _ => return Err(copies_changed()),
            }
            let trash = MoveRequest::Trash {
                also_the_last_copy: false,
            };
            request_in(&mut db, *wanted, &trash, who)
                .await
                .map_err(changed)?
                .ok_or_else(last_place)?;
            asked += 1;
        }
        db.commit().await.map_err(crate::database_error)?;
        Ok(asked)
    }

    async fn keep_all(&self, photo: i64, places: &[i64], who: &str) -> Result<()> {
        // The same answer twice is one.
        let kept = sqlx::query(
            "INSERT INTO library.events(event_type,source_key,occurred_at,actor,file_id,detail)
             SELECT 'copies_kept',$1::bigint::text||'/'||array_to_string(p.places,','),clock_timestamp(),$3,$1,
              jsonb_build_object('places',p.places)
             FROM (SELECT ARRAY(SELECT DISTINCT unnest($2::bigint[]) ORDER BY 1) AS places) p
             WHERE cardinality(p.places)=(SELECT count(*) FROM library.photo_locations WHERE file_id=$1 AND id=ANY($2)
               AND state IN ('retained','conflicting'))
             ON CONFLICT(event_type,source_key) DO NOTHING",
        )
        .bind(photo)
        .bind(places)
        .bind(who)
        .execute(&self.pool)
        .await
        .map_err(crate::database_error)?
        .rows_affected();
        if kept == 0 && !self.kept(photo, places).await? {
            return Err(copies_changed());
        }
        Ok(())
    }

    async fn not_similar(&self, photos: &[i64]) -> Result<()> {
        let mut db = self.pool.begin().await.map_err(crate::database_error)?;
        let known: i64 = sqlx::query_scalar("SELECT count(*) FROM library.photos WHERE id=ANY($1)")
            .bind(photos)
            .fetch_one(&mut *db)
            .await
            .map_err(crate::database_error)?;
        let different: HashSet<_> = photos.iter().copied().collect();
        if different.len() < 2 || different.len() != photos.len() || known != photos.len() as i64 {
            return Err(Error::invalid("Choose two known photos or more."));
        }
        sqlx::query(
            "INSERT INTO library.photo_links(file_id,related_file_id,reason)
             SELECT a.id,b.id,'not_duplicate' FROM unnest($1::bigint[]) a(id) JOIN unnest($1::bigint[]) b(id) ON a.id>b.id
             ORDER BY 1,2 ON CONFLICT DO NOTHING",
        )
        .bind(photos)
        .execute(&mut *db)
        .await
        .map_err(crate::database_error)?;
        db.commit().await.map_err(crate::database_error)?;
        // A whole group goes without comparing every photo again.
        let mut kept = self.compared.lock().await;
        if let Some((_, found)) = kept.as_mut() {
            let apart = |group: &Vec<i64>| group.iter().all(|photo| different.contains(photo));
            let touched = |group: &Vec<i64>| group.iter().any(|photo| different.contains(photo));
            if found.iter().any(|group| touched(group) && !apart(group)) {
                *kept = None;
            } else {
                Arc::make_mut(found).retain(|group| !apart(group));
            }
        }
        Ok(())
    }

    async fn trash(&self, after: u32, limit: u16) -> Result<TrashPage> {
        let every = sqlx::query(
            "SELECT count(*) AS files,coalesce(sum(m.byte_size),0)::bigint AS bytes FROM library.photo_locations l
              JOIN library.storage_roots r ON r.location_key=l.storage_location_key JOIN library.photos m ON m.id=l.file_id
             WHERE r.archive_uuid IS NOT NULL AND l.state='trashed'",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(crate::database_error)?;
        let rows = sqlx::query(
            "SELECT l.id,l.file_id,m.byte_size,coalesce(m.display_width,m.pixel_width) AS width,
              coalesce(m.display_height,m.pixel_height) AS height,gone.at,
              coalesce(gone.path->>'folder','') AS folder,coalesce(gone.path->>'name',l.filename::text) AS name,
              NOT EXISTS(SELECT FROM library.photo_locations o JOIN library.storage_roots s ON s.location_key=o.storage_location_key
               WHERE s.archive_uuid IS NOT NULL AND o.file_id=l.file_id AND o.state IN ('retained','conflicting')) AS only_here,
              -- The photo that `reopened/candidates.sql` calls missing, in short.
              EXISTS(SELECT FROM library.post_photos a JOIN library.posts o ON o.id=a.post_id JOIN library.photo_presence here ON here.file_id=a.file_id
               WHERE a.file_id=l.file_id AND a.kind='photo' AND a.status<>'filtered' AND o.skip_reason IS NULL AND here.shown_file_id IS NULL
                AND (a.status='saved' OR NOT EXISTS(SELECT FROM library.processing_tasks u WHERE u.kind='upload' AND u.asset_id=a.id
                 AND u.state IN ('staged','processing','publishing')))
                AND NOT EXISTS(SELECT FROM library.events e WHERE e.event_type='corrected_slide' AND e.asset_id=a.id)) AS comes_back
             FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
             JOIN library.photos m ON m.id=l.file_id
             LEFT JOIN LATERAL (SELECT e.id,e.occurred_at AS at,e.detail->'from' AS path FROM library.events e
              WHERE e.file_id=l.file_id AND e.event_type='archive_move' AND e.location_id=l.id
               AND e.detail->>'reason'='trash' AND e.detail->>'problem' IS NULL ORDER BY e.id DESC LIMIT 1) gone ON true
             WHERE r.archive_uuid IS NOT NULL AND l.state='trashed'
             ORDER BY coalesce(gone.id,0) DESC,l.id DESC OFFSET $1 LIMIT $2",
        )
        .bind(i64::from(after))
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?;
        let numbers = rows
            .iter()
            .map(|row| row.try_get("file_id"))
            .collect::<std::result::Result<Vec<i64>, _>>()
            .map_err(unreadable)?;
        let moves = moves(&self.pool, &numbers).await?;
        let photos = rows
            .iter()
            .map(|row| {
                let place = row.try_get("id").map_err(unreadable)?;
                let (open, kept_away) = moving(&moves, place, "restore");
                let (_, kept_here) = moving(&moves, place, "delete");
                let deleting = open
                    && moves
                        .get(&place)
                        .is_some_and(|last| last.reason == "delete");
                let at: Option<DateTime<Utc>> = row.try_get("at").map_err(unreadable)?;
                Ok(TrashedPhoto {
                    place,
                    photo: row.try_get("file_id").map_err(unreadable)?,
                    folder: row.try_get("folder").map_err(unreadable)?,
                    name: row.try_get("name").map_err(unreadable)?,
                    width: size(row, "width")?,
                    height: size(row, "height")?,
                    bytes: count(row, "byte_size")?,
                    trashed_at: at.map(Into::into),
                    only_here: row.try_get("only_here").map_err(unreadable)?,
                    comes_back: row.try_get("comes_back").map_err(unreadable)?,
                    moving: open && !deleting,
                    deleting,
                    problem: kept_away.or(kept_here),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let total = count(&every, "files")?;
        let read = after + u32::from(limit);
        Ok(TrashPage {
            photos,
            total,
            bytes: count(&every, "bytes")?,
            next_cursor: (u64::from(read) < total).then(|| read.to_string()),
        })
    }

    async fn to_trash(&self, photo: i64, place: i64, last: bool, who: &str) -> Result<()> {
        let mut db = self.pool.acquire().await.map_err(crate::database_error)?;
        let state: Option<String> = sqlx::query_scalar(
            "SELECT l.state FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
             WHERE r.archive_uuid IS NOT NULL AND l.id=$1 AND l.file_id=$2",
        )
        .bind(place)
        .bind(photo)
        .fetch_optional(&mut *db)
        .await
        .map_err(crate::database_error)?;
        match state.as_deref() {
            Some("retained" | "conflicting") => {}
            Some("trashed") => return Ok(()),
            _ => return Err(copies_changed()),
        }
        let wanted = MoveRequest::Trash {
            also_the_last_copy: last,
        };
        request_in(&mut db, place, &wanted, who)
            .await
            .map_err(changed)?
            .map(|_| ())
            .ok_or_else(last_place)
    }

    async fn restore(&self, place: i64, who: &str) -> Result<()> {
        let found: Option<(String, String, String, bool)> = sqlx::query_as(
            "SELECT l.state,coalesce(gone.path->>'folder',''),coalesce(gone.path->>'name',l.filename::text),
              EXISTS(SELECT FROM library.processing_tasks t
               WHERE library.moving_place(t.kind,t.state,t.details)=l.id AND t.details->>'reason'='restore')
             FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
             LEFT JOIN LATERAL (SELECT e.detail->'from' AS path FROM library.events e
              WHERE e.file_id=l.file_id AND e.event_type='archive_move' AND e.location_id=l.id
               AND e.detail->>'reason'='trash' AND e.detail->>'problem' IS NULL ORDER BY e.id DESC LIMIT 1) gone ON true
             WHERE r.archive_uuid IS NOT NULL AND l.id=$1 AND l.filename IS NOT NULL",
        )
        .bind(place)
        .fetch_optional(&self.pool)
        .await
        .map_err(crate::database_error)?;
        match found {
            // A repeated request, and it is done or on its way.
            Some((state, _, _, open)) if state == "retained" || (state == "trashed" && open) => {
                Ok(())
            }
            Some((state, folder, name, _)) if state == "trashed" => {
                self.back_to(place, &folder, &name, who).await
            }
            _ => Err(copies_changed()),
        }
    }

    async fn delete_for_good(&self, wanted: &DeleteForGood, who: &str) -> Result<u64> {
        let mut db = self.pool.begin().await.map_err(crate::database_error)?;
        // In the order of their photos, so that two requests cannot wait for each other.
        let found: Vec<(i64, String, i64)> = sqlx::query_as(
            "SELECT l.id,l.state,m.byte_size FROM library.photo_locations l JOIN library.photos m ON m.id=l.file_id
              JOIN library.storage_roots r ON r.location_key=l.storage_location_key
             WHERE r.archive_uuid IS NOT NULL AND l.id=ANY($1) AND l.state IN ('trashed','deleted') ORDER BY l.file_id,l.id",
        )
        .bind(&wanted.places)
        .fetch_all(&mut *db)
        .await
        .map_err(crate::database_error)?;
        let bytes: i64 = found.iter().map(|(.., bytes)| bytes).sum();
        // Any other file, also one that is named twice, is not what the owner agreed to.
        if found.len() != wanted.places.len()
            || wanted.files != found.len() as u64
            || u64::try_from(bytes).ok() != Some(wanted.bytes)
        {
            return Err(copies_changed());
        }
        let mut asked = 0;
        // A repeated request finds some that are gone.
        for (place, ..) in found.iter().filter(|(_, state, _)| state == "trashed") {
            request_in(&mut db, *place, &MoveRequest::Delete, who)
                .await
                .map_err(changed)?;
            asked += 1;
        }
        db.commit().await.map_err(crate::database_error)?;
        Ok(asked)
    }
}
impl CleanupRepository {
    /// Whether the owner said before that these files stay.
    async fn kept(&self, photo: i64, places: &[i64]) -> Result<bool> {
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM library.events WHERE file_id=$1 AND event_type='copies_kept'
              AND detail->'places'@>to_jsonb($2::bigint[]))",
        )
        .bind(photo)
        .bind(places)
        .fetch_one(&self.pool)
        .await
        .map_err(crate::database_error)
    }
}
