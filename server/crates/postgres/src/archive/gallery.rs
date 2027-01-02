//! The photos as the owner looks through them: lists that go on by a cursor, one photo with
//! all of its captions, and what the owner does with those.
use crate::archive::part_facts::WITHOUT_CAPTION;
use crate::{
    archive::cleanup::{moves, moving},
    base::reading::{count, midnight},
    captions::owner_captions::OwnerCaptions,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    archive::gallery::{CaptionOutcome, Cursor, Gallery, GalleryQuestion, PhotoFile},
    base::zone::here,
    contracts::gallery::{
        CaptionAuthor, CaptionRequest, CaptionUnwritten, CaptionsMissing, CaptionsMissingReason,
        EditedPhoto, GalleryCounts, GalleryFolder, GalleryFolders, GalleryPage, GalleryPhoto,
        GalleryView, PhotoCaption, PhotoDetail, PhotoPlace, PhotoPost,
    },
    photos::media::ByteIdentity,
};
use sqlx::{PgPool, Postgres, QueryBuilder, Row, postgres::PgRow};

/// Whether the archive holds the photo `m`. `OFFSET 0` looks it up photo by photo, from the
/// first until the page is full.
const HERE: &str = "EXISTS(SELECT FROM library.photo_locations l
  JOIN library.storage_roots r ON r.location_key=l.storage_location_key
  WHERE r.archive_uuid IS NOT NULL AND l.file_id=m.id AND l.state IN ('retained','conflicting') OFFSET 0)";
/// How many files each folder holds, to be grouped by `folder`. Names are told apart by their bytes,
/// which is many times faster than by the rules of a language.
const PLACED: &str = "SELECT coalesce(l.relative_directory,'') COLLATE \"C\" AS folder,count(*) AS places
  FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
  WHERE r.archive_uuid IS NOT NULL AND l.state='retained'";
/// The first post that shows the photo `m`: its own, or that of a photo it was edited from and
/// stands in for now.
const POST: &str = "(SELECT t.id AS post,t.published_at_utc AS at,a.slide_index AS slide,u.username::text AS username,
  coalesce(t.publication_calendar_date,left(t.published_at_utc,10)) AS posted_on
  FROM library.post_photos a JOIN library.posts t ON t.id=a.post_id JOIN library.profiles u ON u.id=t.profile_id
  WHERE a.file_id=CASE WHEN EXISTS(SELECT FROM library.post_photos o WHERE o.file_id=m.id) THEN m.id
   ELSE (WITH RECURSIVE origins(id) AS (SELECT related_file_id FROM library.photo_links WHERE file_id=m.id AND reason='edited'
      UNION SELECT k.related_file_id FROM origins o JOIN library.photo_links k ON k.file_id=o.id AND k.reason='edited')
     SELECT o.id FROM origins o WHERE EXISTS(SELECT FROM library.post_photos i WHERE i.file_id=o.id)
      AND (SELECT s.shown_file_id FROM library.photo_presence s WHERE s.file_id=o.id)=m.id LIMIT 1) END
  ORDER BY t.id,a.slide_index LIMIT 1)";
/// The photos that `$1` was edited from, and those that were edited from it, as far as the
/// archive has them.
const EDITED: &str = "WITH RECURSIVE origins(id) AS (SELECT related_file_id FROM library.photo_links WHERE file_id=$1 AND reason='edited'
    UNION SELECT k.related_file_id FROM origins o JOIN library.photo_links k ON k.file_id=o.id AND k.reason='edited'),
   edits(id) AS (SELECT file_id FROM library.photo_links WHERE related_file_id=$1 AND reason='edited'
    UNION SELECT k.file_id FROM edits e JOIN library.photo_links k ON k.related_file_id=e.id AND k.reason='edited')
  SELECT f.id,f.original FROM (SELECT id,true AS original FROM origins UNION ALL SELECT id,false FROM edits) f
  WHERE (SELECT s.present FROM library.photo_presence s WHERE s.file_id=f.id) ORDER BY f.original DESC,f.id";
/// Photos with a caption of the owner. Those captions are few, so they are found first and
/// their photos after them, each alone.
const CORRECTED: &str =
    "WITH written AS MATERIALIZED (SELECT id,file_id FROM library.captions WHERE origin='human')
  SELECT m.id FROM written w JOIN library.photos m ON m.id=w.file_id AND m.current_caption_id=w.id";
/// Every photo of the archive that has no caption, and why: what came of the last try, or what
/// keeps a computer from trying. Few of a grown library have none, so those come first.
const MISSING: &str = "WITH none AS MATERIALIZED (SELECT id,person_result,hash_completeness
    FROM library.photos WHERE current_caption_id IS NULL)
  SELECT m.id,CASE WHEN t.error_type IS NOT NULL THEN t.error_type WHEN t.requested_by IS NOT NULL THEN 'waiting'
    WHEN m.person_result='no_human' THEN 'no_person' WHEN m.person_result='error' THEN 'analysis_error'
    WHEN m.hash_completeness='complete_triple_hash' AND EXISTS(SELECT FROM library.photo_locations i WHERE i.file_id=m.id
     AND i.state IN ('retained','conflicting') AND i.absent_at IS NULL AND i.deleted_at IS NULL AND i.verified_at IS NOT NULL OFFSET 0)
    THEN 'waiting' ELSE 'not_ready' END AS reason
  FROM none m LEFT JOIN LATERAL (SELECT error_type,requested_by FROM library.processing_tasks
    WHERE file_id=m.id AND kind='caption' AND state IN ('waiting','leased') LIMIT 1) t ON true WHERE {HERE}";
/// `$3` numbers of photos before `$1` with the words `$2`, among the newest ones there. A search
/// looks through those one by one: a usual word fills a page from them in no time. For a rare
/// one, reading every caption once takes far less than looking up the caption of every photo.
const FOUND_NEAR: &str = "SELECT m.id,'' AS at,0::bigint AS post,0::bigint AS slide
  FROM (SELECT id,current_caption_id FROM library.photos WHERE id<$1 ORDER BY id DESC LIMIT 5000) m
  CROSS JOIN LATERAL (SELECT c.caption FROM library.captions c WHERE c.id=m.current_caption_id OFFSET 0) c
  WHERE c.caption COLLATE \"C\" ILIKE ALL($2) AND {HERE} ORDER BY m.id DESC LIMIT $3";
/// The same among all photos: first the captions with these words, then their photos from the
/// newest one until the page is full.
const FOUND_FAR: &str = "WITH found AS MATERIALIZED (SELECT c.id,c.file_id FROM library.captions c
   WHERE c.file_id<$1 AND c.caption COLLATE \"C\" ILIKE ALL($2) ORDER BY c.file_id DESC)
  SELECT f.file_id AS id,'' AS at,0::bigint AS post,0::bigint AS slide
  FROM found f JOIN library.photos m ON m.id=f.file_id AND m.current_caption_id=f.id
  WHERE {HERE} ORDER BY f.file_id DESC LIMIT $3";
/// What a list goes by.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    Arrival,
    Removal,
    Number,
    /// The newest post first, and its photos as they were posted.
    Posted,
}

fn order(question: &GalleryQuestion) -> Order {
    match question.view {
        GalleryView::Today | GalleryView::Week | GalleryView::Month | GalleryView::Added => {
            Order::Arrival
        }
        GalleryView::Removed => Order::Removal,
        _ if question.folder.is_some() => Order::Posted,
        _ => Order::Number,
    }
}

#[derive(Clone)]
pub struct GalleryRepository {
    pool: PgPool,
    captions: OwnerCaptions,
}

fn unreadable(_: sqlx::Error) -> Error {
    Error::internal("The stored photo is unreadable.")
}

fn size(row: &PgRow, name: &str) -> Result<Option<u32>> {
    let value: Option<i32> = row.try_get(name).map_err(unreadable)?;
    Ok(value.and_then(|value| u32::try_from(value).ok()))
}

fn caption(row: &PgRow) -> Result<PhotoCaption> {
    let origin: &str = row.try_get("origin").map_err(unreadable)?;
    Ok(PhotoCaption {
        id: row.try_get("id").map_err(unreadable)?,
        text: row.try_get("caption").map_err(unreadable)?,
        by: match origin {
            "human" => CaptionAuthor::Owner,
            "model" => CaptionAuthor::Model,
            _ => CaptionAuthor::Import,
        },
        model: row.try_get("model").map_err(unreadable)?,
        at: row
            .try_get::<DateTime<Utc>, _>("created_at")
            .map_err(unreadable)?
            .into(),
    })
}

/// For `ILIKE`: a caption with this word in it.
fn holding(word: &str) -> String {
    let mut pattern = String::from("%");
    for letter in word.chars() {
        if matches!(letter, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(letter);
    }
    pattern.push('%');
    pattern
}

/// The words of the question, for `ILIKE ALL`.
fn patterns(question: &GalleryQuestion) -> Vec<String> {
    question.words.iter().map(|word| holding(word)).collect()
}

/// The statement for the numbers of a page. Only what the question needs is in it, as one
/// statement for all of them would read far more.
fn numbers(question: &GalleryQuestion) -> QueryBuilder<'_, Postgres> {
    let order = order(question);
    let (at, post, slide) = match order {
        Order::Arrival => ("m.added_at::text", "0::bigint", "0::bigint"),
        Order::Removal => ("m.removed_at::text", "0::bigint", "0::bigint"),
        Order::Number => ("''", "0::bigint", "0::bigint"),
        Order::Posted => (
            "coalesce(post.at,'')",
            "coalesce(post.post,0)",
            "coalesce(-post.slide,0)::bigint",
        ),
    };
    let mut sql = QueryBuilder::new("SELECT m.id,");
    sql.push(format!(
        "{at} AS at,{post} AS post,{slide} AS slide FROM library.photos m"
    ));
    if !question.words.is_empty() {
        sql.push(" JOIN library.captions c ON c.id=m.current_caption_id");
    }
    if order == Order::Posted {
        sql.push(format!(" LEFT JOIN LATERAL {POST} post ON true"));
    }
    sql.push(" WHERE true");
    let today = midnight();
    let since = |days: u8| format!(" AND m.added_at>={today}-interval '{days} days'");
    sql.push(match question.view {
        GalleryView::Today => since(0),
        GalleryView::Week => since(6),
        GalleryView::Month => since(29),
        GalleryView::All => String::new(),
        GalleryView::WithoutCaption if question.reason.is_some() => String::new(),
        GalleryView::WithoutCaption => {
            format!(" AND m.id=ANY(ARRAY(SELECT m.id FROM {WITHOUT_CAPTION}))")
        }
        GalleryView::Corrected => format!(" AND m.id=ANY(ARRAY({CORRECTED}))"),
        GalleryView::Added => " AND m.added_at IS NOT NULL AND m.added_via='owner'".into(),
        GalleryView::Removed => " AND m.removed_at IS NOT NULL
             AND (SELECT s.removed FROM library.photo_presence s WHERE s.file_id=m.id)"
            .into(),
    });
    if let Some(reason) = &question.reason {
        let missing = MISSING.replace("{HERE}", HERE);
        sql.push(format!(
            " AND m.id=ANY(ARRAY(SELECT w.id FROM ({missing}) w WHERE w.reason="
        ));
        sql.push_bind(reason).push("))");
    }
    if question.view != GalleryView::Removed {
        sql.push(" AND ").push(HERE);
    }
    if !question.words.is_empty() {
        // Large and small letters of English only. With those of every language it takes three
        // times as long.
        sql.push(" AND c.caption COLLATE \"C\" ILIKE ALL(")
            .push_bind(patterns(question))
            .push(")");
    }
    if let Some(folder) = &question.folder {
        if question.view == GalleryView::Removed {
            sql.push(
                " AND EXISTS(SELECT FROM library.photo_locations l WHERE l.file_id=m.id
                 AND library.portable_key(coalesce(l.relative_directory,''))=library.portable_key(",
            );
            sql.push_bind(folder).push("))");
        } else {
            // By the index `retained_folder`.
            sql.push(
                " AND m.id IN (SELECT l.file_id FROM library.photo_locations l WHERE l.state='retained'
                 AND l.storage_location_key=ANY(ARRAY(SELECT location_key FROM library.storage_roots WHERE archive_uuid IS NOT NULL))
                 AND library.portable_key(coalesce(l.relative_directory,'')) COLLATE \"C\"=library.portable_key(",
            );
            sql.push_bind(folder).push(") COLLATE \"C\")");
        }
    }
    let by: &[&str] = match order {
        Order::Arrival => &["m.added_at", "m.id"],
        Order::Removal => &["m.removed_at", "m.id"],
        Order::Number => &["m.id"],
        Order::Posted => &[
            "coalesce(post.at,'') COLLATE \"C\"",
            "coalesce(post.post,0)",
            "coalesce(-post.slide,0)",
            "m.id",
        ],
    };
    if let Some(cursor) = &question.cursor {
        sql.push(format!(" AND ({})<(", by.join(",")));
        match order {
            Order::Number => {}
            Order::Posted => {
                sql.push_bind(&cursor.at).push(",");
                sql.push_bind(cursor.post).push(",");
                sql.push_bind(cursor.slide).push(",");
            }
            Order::Arrival | Order::Removal => {
                sql.push_bind(&cursor.at).push("::timestamptz,");
            }
        }
        sql.push_bind(cursor.id).push(")");
    }
    sql.push(format!(" ORDER BY {} DESC LIMIT ", by.join(" DESC,")));
    sql.push_bind(i64::from(question.limit) + 1);
    sql
}

impl GalleryRepository {
    pub fn new(pool: PgPool) -> Self {
        Self {
            captions: OwnerCaptions::new(pool.clone()),
            pool,
        }
    }
    /// The numbers of a page, and one more if there is a next one.
    async fn numbers(&self, question: &GalleryQuestion) -> Result<Vec<PgRow>> {
        let limit = i64::from(question.limit) + 1;
        let everywhere = question.view == GalleryView::All && question.folder.is_none();
        let rows = if question.words.is_empty() || !everywhere {
            numbers(question).build().fetch_all(&self.pool).await
        } else {
            let before = question.cursor.as_ref().map_or(i64::MAX, |last| last.id);
            let words = patterns(question);
            let near = sqlx::query(&FOUND_NEAR.replace("{HERE}", HERE))
                .bind(before)
                .bind(&words)
                .bind(limit)
                .fetch_all(&self.pool)
                .await;
            match near {
                Ok(rows) if (rows.len() as i64) < limit => {
                    sqlx::query(&FOUND_FAR.replace("{HERE}", HERE))
                        .bind(before)
                        .bind(&words)
                        .bind(limit)
                        .fetch_all(&self.pool)
                        .await
                }
                near => near,
            }
        };
        rows.map_err(crate::database_error)
    }
    async fn read(&self, id: i64) -> Result<Option<PhotoDetail>> {
        let wrong = crate::database_error;
        let Some(photo) = sqlx::query(
            "SELECT m.byte_size,coalesce(m.display_width,m.pixel_width) AS width,
             coalesce(m.display_height,m.pixel_height) AS height,m.added_at,m.removed_at,m.current_caption_id,
             -- A computer that went away in the middle writes no more, and the next one takes it.
             (SELECT CASE WHEN state='leased' AND lease_expires_at>clock_timestamp() THEN 'writing' ELSE 'waiting' END FROM library.processing_tasks
              WHERE file_id=m.id AND kind='caption' AND state IN ('waiting','leased') AND requested_by IS NOT NULL) AS request,
             -- An open try that came to nothing, and a photo that gets no caption by itself.
             coalesce((SELECT error_type FROM library.processing_tasks WHERE file_id=m.id AND kind='caption' AND state IN ('waiting','leased')),
              CASE WHEN m.current_caption_id IS NULL AND m.person_result='no_human' THEN 'no_person' END) AS unwritten,
             (SELECT attempt_number FROM library.processing_tasks WHERE file_id=m.id AND kind='caption' AND state IN ('waiting','leased')) AS tries,
             (SELECT max(occurred_at) FROM library.events WHERE file_id=m.id AND event_type='caption_chosen') AS chosen_at
             FROM library.photos m WHERE m.id=$1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(wrong)?
        else {
            return Ok(None);
        };
        let captions = sqlx::query(
            "SELECT id,caption,origin,model,created_at FROM library.captions WHERE file_id=$1 ORDER BY created_at DESC,id DESC",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(wrong)?;
        // The owner wrote it for the photo that this one was edited from.
        let carried = sqlx::query(
            "SELECT caption_id AS id,caption,'human' AS origin,NULL::text AS model,created_at FROM library.offered_captions WHERE file_id=$1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(wrong)?;
        let places = sqlx::query(
            "SELECT l.id AS place,l.state,coalesce(l.relative_directory,'') AS folder,l.filename::text AS name
             FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key=l.storage_location_key
             WHERE r.archive_uuid IS NOT NULL AND l.file_id=$1 AND l.state IN ('retained','conflicting','trashed') ORDER BY l.id",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(wrong)?;
        // Also those of the photos that it was edited from.
        let posts = sqlx::query(
            "WITH RECURSIVE shown(id) AS (SELECT $1::bigint UNION
              SELECT k.related_file_id FROM shown s JOIN library.photo_links k ON k.file_id=s.id AND k.reason='edited')
             SELECT u.username::text AS username,coalesce(t.publication_calendar_date,left(t.published_at_utc,10)) AS posted_on,
              a.slide_index AS slide,t.canonical_url AS url
             FROM shown s JOIN library.post_photos a ON a.file_id=s.id JOIN library.posts t ON t.id=a.post_id
             JOIN library.profiles u ON u.id=t.profile_id ORDER BY t.id,a.slide_index",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(wrong)?;

        let edited = sqlx::query_as::<_, (i64, bool)>(EDITED)
            .bind(id)
            .fetch_all(&self.pool)
            .await
            .map_err(wrong)?;
        let moves = moves(&self.pool, &[id]).await?;
        let mut files = Vec::new();
        let mut in_trash = false;
        for row in &places {
            let state: String = row.try_get("state").map_err(unreadable)?;
            if state == "trashed" {
                in_trash = true;
                continue;
            }
            let place = row.try_get("place").map_err(unreadable)?;
            let (moving, problem) = moving(&moves, place, "trash");
            files.push(PhotoPlace {
                place,
                folder: row.try_get("folder").map_err(unreadable)?,
                name: row.try_get("name").map_err(unreadable)?,
                moving,
                problem,
            });
        }
        let current: Option<i64> = photo.try_get("current_caption_id").map_err(unreadable)?;
        let chosen_at: Option<DateTime<Utc>> = photo.try_get("chosen_at").map_err(unreadable)?;
        let time =
            |name| -> Result<Option<DateTime<Utc>>> { photo.try_get(name).map_err(unreadable) };
        let mut earlier = captions.iter().map(caption).collect::<Result<Vec<_>>>()?;
        let shown = earlier
            .iter()
            .position(|caption| Some(caption.id) == current)
            .map(|place| earlier.remove(place));
        // Answered is what was there when the owner last chose, also to keep the present one.
        let open = |caption: &PhotoCaption| {
            chosen_at.is_none_or(|at| caption.at.utc() > at)
                && shown
                    .as_ref()
                    .is_some_and(|shown| caption.text != shown.text)
        };
        let newer = earlier.iter().position(|caption| {
            caption.by == CaptionAuthor::Model && Some(caption.id) > current && open(caption)
        });
        let offered = match newer {
            Some(place) => Some(earlier.remove(place)),
            None => carried.as_ref().map(caption).transpose()?.filter(open),
        };
        let tries: Option<i32> = photo.try_get("tries").map_err(unreadable)?;
        let request: Option<&str> = photo.try_get("request").map_err(unreadable)?;
        let reason: Option<String> = photo.try_get("unwritten").map_err(unreadable)?;
        // It matters no more once there is a caption, or the owner asked although nobody is on it.
        let reason = reason.filter(|reason| match request {
            Some(_) => reason != "no_person",
            None => shown.is_none(),
        });
        Ok(Some(PhotoDetail {
            id,
            width: size(&photo, "width")?,
            height: size(&photo, "height")?,
            bytes: count(&photo, "byte_size")?,
            places: files,
            in_trash,
            posts: posts
                .iter()
                .map(|row| {
                    Ok(PhotoPost {
                        username: row.try_get("username")?,
                        posted_on: row.try_get("posted_on")?,
                        slide: row.try_get::<i32, _>("slide")?.unsigned_abs(),
                        url: row.try_get("url")?,
                    })
                })
                .collect::<std::result::Result<_, sqlx::Error>>()
                .map_err(unreadable)?,
            caption: shown,
            offered,
            earlier,
            request: request.map(|request| match request {
                "waiting" => CaptionRequest::Waiting,
                _ => CaptionRequest::Writing,
            }),
            unwritten: reason.map(|reason| CaptionUnwritten {
                reason,
                tries: tries.map_or(0, i32::unsigned_abs),
            }),
            edited: edited
                .into_iter()
                .map(|(id, original)| EditedPhoto { id, original })
                .collect(),
            added_at: time("added_at")?.map(Into::into),
            removed_at: time("removed_at")?.map(Into::into),
        }))
    }
    /// The photo after a change. A change that did nothing because its answer was lost before,
    /// and that `is` there already, is done.
    async fn after(
        &self,
        id: i64,
        done: bool,
        is: impl Fn(&PhotoDetail) -> bool,
    ) -> Result<Option<CaptionOutcome>> {
        Ok(self.read(id).await?.map(|photo| {
            if done || is(&photo) {
                CaptionOutcome::Done(Box::new(photo))
            } else {
                CaptionOutcome::Changed(Box::new(photo))
            }
        }))
    }
}

#[async_trait::async_trait]
impl Gallery for GalleryRepository {
    async fn page(&self, question: &GalleryQuestion) -> Result<GalleryPage> {
        let mut found = self.numbers(question).await?;
        let more = found.len() > usize::from(question.limit);
        found.truncate(question.limit.into());
        let next_cursor = found
            .last()
            .filter(|_| more)
            .map(|last| -> std::result::Result<_, sqlx::Error> {
                Ok(Cursor {
                    id: last.try_get("id")?,
                    post: last.try_get("post")?,
                    slide: last.try_get("slide")?,
                    at: last.try_get("at")?,
                }
                .to_string())
            })
            .transpose()
            .map_err(unreadable)?;
        let numbers: Vec<i64> = found
            .iter()
            .map(|row| row.try_get("id"))
            .collect::<std::result::Result<_, _>>()
            .map_err(unreadable)?;
        let photos = sqlx::query(&format!(
            "SELECT m.id,coalesce(m.display_width,m.pixel_width) AS width,
             coalesce(m.display_height,m.pixel_height) AS height,c.caption,
             coalesce(place.folder,'') AS folder,post.username,post.posted_on
             FROM unnest($1::bigint[]) WITH ORDINALITY wanted(id,place) JOIN library.photos m ON m.id=wanted.id
             LEFT JOIN library.captions c ON c.id=m.current_caption_id
             LEFT JOIN LATERAL (SELECT l.relative_directory AS folder FROM library.photo_locations l WHERE l.file_id=m.id
              ORDER BY (l.state IN ('retained','conflicting')) DESC,l.id LIMIT 1) place ON true
             LEFT JOIN LATERAL {POST} post ON true
             ORDER BY wanted.place"
        ))
            .bind(&numbers)
            .fetch_all(&self.pool)
            .await
            .map_err(crate::database_error)?
            .iter()
            .map(|row| {
                let text = |name| row.try_get(name).map_err(unreadable);
                Ok(GalleryPhoto {
                    id: row.try_get("id").map_err(unreadable)?,
                    width: size(row, "width")?,
                    height: size(row, "height")?,
                    caption: text("caption")?,
                    folder: row.try_get("folder").map_err(unreadable)?,
                    username: text("username")?,
                    posted_on: text("posted_on")?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(GalleryPage {
            photos,
            next_cursor,
        })
    }

    async fn counts(&self) -> Result<GalleryCounts> {
        // All photos of the archive are gone through once for all that is counted of them. The
        // start of today is worked out once too, as for every photo it takes longer than the rest.
        let today = midnight();
        let row = sqlx::query(&format!(
            "SELECT here.*,to_char(statement_timestamp() AT TIME ZONE $1,'YYYY-MM-DD') AS day,
             (SELECT count(*) FROM {WITHOUT_CAPTION}) AS without_caption,
             (SELECT count(*) FROM ({CORRECTED}) m WHERE {HERE}) AS corrected,
             (SELECT count(*) FROM library.photos m WHERE m.removed_at IS NOT NULL
               AND (SELECT s.removed FROM library.photo_presence s WHERE s.file_id=m.id)) AS removed
             FROM (SELECT count(*) AS every,count(*) FILTER (WHERE m.added_at>=(SELECT {today})) AS today,
               count(*) FILTER (WHERE m.added_at>=(SELECT {today}-interval '6 days')) AS week,
               count(*) FILTER (WHERE m.added_at>=(SELECT {today}-interval '29 days')) AS month,
               count(*) FILTER (WHERE m.added_at IS NOT NULL AND m.added_via='owner') AS added
              FROM library.photos m WHERE EXISTS(SELECT FROM library.photo_locations l
               JOIN library.storage_roots r ON r.location_key=l.storage_location_key
               WHERE r.archive_uuid IS NOT NULL AND l.file_id=m.id AND l.state IN ('retained','conflicting'))) here"
        ))
        .bind(here().name())
        .fetch_one(&self.pool)
        .await
        .map_err(crate::database_error)?;
        Ok(GalleryCounts {
            day: row.try_get("day").map_err(crate::database_error)?,
            today: count(&row, "today")?,
            week: count(&row, "week")?,
            month: count(&row, "month")?,
            all: count(&row, "every")?,
            without_caption: count(&row, "without_caption")?,
            corrected: count(&row, "corrected")?,
            added: count(&row, "added")?,
            removed: count(&row, "removed")?,
        })
    }

    async fn missing(&self) -> Result<CaptionsMissing> {
        let missing = MISSING.replace("{HERE}", HERE);
        let reasons = sqlx::query(&format!(
            "SELECT reason,count(*) AS photos FROM ({missing}) w GROUP BY reason ORDER BY photos DESC,reason"
        ))
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?
        .iter()
        .map(|row| {
            Ok(CaptionsMissingReason {
                reason: row.try_get("reason").map_err(unreadable)?,
                photos: count(row, "photos")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
        Ok(CaptionsMissing {
            photos: reasons.iter().map(|one| one.photos).sum(),
            reasons,
        })
    }

    async fn folders(&self) -> Result<GalleryFolders> {
        // A photo twice in one folder is one photo. Few are, so only those are looked at one by
        // one: sorting every photo by the name of its folder took over a second.
        let folders = sqlx::query(&format!(
            "SELECT f.folder,f.photos,ARRAY(SELECT u.username::text FROM library.profiles u
              WHERE u.deleted_at IS NULL AND library.portable_key(u.download_folder_name::text)=library.portable_key(f.folder)
              ORDER BY u.username) AS usernames
             FROM (SELECT n.folder,n.places-coalesce(d.again,0) AS photos FROM ({PLACED} GROUP BY 1) n
              LEFT JOIN (SELECT m.folder,sum(m.places-1)::bigint AS again FROM ({PLACED}
                AND l.file_id IN (SELECT file_id FROM library.photo_locations GROUP BY file_id HAVING count(*)>1)
                GROUP BY 1,l.file_id) m GROUP BY 1) d USING(folder)) f
             ORDER BY f.folder COLLATE \"und-x-icu\""
        ))
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?
        .iter()
        .map(|row| {
            Ok(GalleryFolder {
                folder: row.try_get("folder").map_err(unreadable)?,
                photos: count(row, "photos")?,
                usernames: row.try_get("usernames").map_err(unreadable)?,
            })
        })
        .collect::<Result<_>>()?;
        Ok(GalleryFolders { folders })
    }

    async fn photo(&self, id: i64) -> Result<Option<PhotoDetail>> {
        self.read(id).await
    }

    async fn file(&self, id: i64) -> Result<Option<PhotoFile>> {
        let rows = sqlx::query(
            "SELECT m.byte_size,m.sha256,m.sha512,m.blake3,l.relative_directory AS folder,l.filename::text AS name
             FROM library.photos m LEFT JOIN (library.photo_locations l
              JOIN library.storage_roots r ON r.location_key=l.storage_location_key AND r.archive_uuid IS NOT NULL)
              ON l.file_id=m.id AND l.state IN ('retained','conflicting','trashed')
             WHERE m.id=$1 ORDER BY l.state='trashed',l.id",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(crate::database_error)?;
        let Some(photo) = rows.first() else {
            return Ok(None);
        };
        let sha256: String = photo.try_get("sha256").map_err(unreadable)?;
        let sha512: Option<String> = photo.try_get("sha512").map_err(unreadable)?;
        Ok(Some(PhotoFile {
            identity: match sha512 {
                Some(sha512) => Some(ByteIdentity {
                    byte_size: count(photo, "byte_size")?,
                    sha256: sha256.clone(),
                    sha512,
                    blake3: photo.try_get("blake3").map_err(unreadable)?,
                }),
                None => None,
            },
            sha256,
            places: rows
                .iter()
                .filter_map(|row| {
                    let name: Option<String> = row.try_get("name").ok()?;
                    let folder: Option<String> = row.try_get("folder").ok()?;
                    Some((folder.unwrap_or_default(), name?))
                })
                .collect(),
        }))
    }

    async fn save_caption(
        &self,
        id: i64,
        shown: Option<i64>,
        text: &str,
    ) -> Result<Option<CaptionOutcome>> {
        let saved = self.captions.save(id, shown, text).await?;
        self.after(id, saved.is_some(), |photo| {
            let now = photo.caption.as_ref();
            now.is_some_and(|now| now.by == CaptionAuthor::Owner && now.text == text)
        })
        .await
    }

    async fn choose_caption(
        &self,
        id: i64,
        shown: Option<i64>,
        wanted: i64,
    ) -> Result<Option<CaptionOutcome>> {
        let chosen = self.captions.choose(id, shown, wanted).await?;
        self.after(id, chosen.is_some(), |photo| {
            photo.caption.as_ref().is_some_and(|now| now.id == wanted)
        })
        .await
    }

    async fn ask_caption(&self, id: i64, actor: &str) -> Result<Option<CaptionOutcome>> {
        let asked = self.captions.regenerate(id, actor).await?;
        self.after(id, asked.is_some(), |_| false).await
    }

    async fn call_off_caption(&self, id: i64) -> Result<Option<CaptionOutcome>> {
        let request = sqlx::query_scalar(
            "SELECT id FROM library.processing_tasks WHERE file_id=$1 AND kind='caption' AND requested_by IS NOT NULL
             AND (state='waiting' OR (state='leased' AND lease_expires_at<=clock_timestamp()))",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(crate::database_error)?;
        let ended = match request {
            Some(request) => self.captions.cancel(id, request).await?,
            None => false,
        };
        self.after(id, ended, |photo| photo.request.is_none()).await
    }
}
