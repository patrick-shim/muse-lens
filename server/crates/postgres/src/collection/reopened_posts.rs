//! The posts of a profile without all of their photos on the NAS: skipped ones and finished
//! ones that lost a photo or have one that the owner chose or wants larger. `candidates.sql` decides when each is opened again. The check
//! before a collection asks for them, and the first batch of the discovery adds them to the
//! job. A post that fails every time is not opened by every run, and thousands of missing
//! photos do not hold back new posts.
use crate::database_error;
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    base::limits::{
        LIST_ROWS, REOPENED_IN_ONE_DAY, REOPENED_IN_ONE_RUN, REOPENED_IN_VAIN,
        REOPENED_IN_VAIN_AT_ALL, REOPENED_IN_VAIN_DAYS, REOPENED_UNLISTED_IN_ONE_RUN,
    },
    collection::reopened::{Outlook, reasons},
    contracts::web::{LargerPhotos, NextTry, SkippedPage, SkippedPost},
    services::web_views::Change,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Row, postgres::PgArguments, query::Query};
use uuid::Uuid;

macro_rules! candidates {
    ($file:literal) => {
        concat!(
            include_str!("../../sql/compact/reopened/candidates.sql"),
            include_str!($file)
        )
    };
}
/// `candidates.sql` with its parameters, `$1` to `$6`.
fn decide(sql: &'static str, profile: i64) -> Query<'static, sqlx::Postgres, PgArguments> {
    sqlx::query(sql)
        .bind(profile)
        .bind(reasons(Outlook::Passing))
        .bind(reasons(Outlook::Foreign))
        .bind(REOPENED_IN_VAIN)
        .bind(REOPENED_IN_VAIN_DAYS)
        .bind(REOPENED_IN_VAIN_AT_ALL)
}

#[derive(Clone, Copy, Debug)]
pub struct Reopened {
    pub profile: i64,
    /// A full pass that the owner started tries again what was given up.
    pub full_pass: bool,
}
/// A post to open again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReopenedPost {
    pub post: i64,
    /// The missing photos of a finished post. None are known of a skipped one.
    pub photos: Vec<i64>,
    /// The sizes of these photos in bytes.
    pub sizes: Vec<i64>,
}
impl Reopened {
    /// Finishes the posts that a job took completely before it ended without success, so
    /// that their pages are not opened again. Returns how many.
    pub async fn settle(self, db: &mut PgConnection) -> Result<usize> {
        let posts: i64 = sqlx::query_scalar(include_str!("../../sql/compact/reopened/settle.sql"))
            .bind(self.profile)
            .bind(Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false))
            .fetch_one(db)
            .await
            .map_err(database_error)?;
        usize::try_from(posts).map_err(|_| Error::conflict("Stored post counts are invalid."))
    }
    /// The posts for one run: what the owner asked for, the ones tried least, then the newest.
    pub async fn choose(self, db: &mut PgConnection) -> Result<Vec<ReopenedPost>> {
        // Otherwise the missing photos of the first profiles take the day of the others' new posts.
        let of_its_own = crate::collection::pace::lowered(db, REOPENED_IN_ONE_DAY).await?;
        let rows = decide(
            candidates!("../../sql/compact/reopened/choose.sql"),
            self.profile,
        )
        .bind(self.full_pass)
        .bind(REOPENED_IN_ONE_RUN)
        .bind(REOPENED_IN_ONE_DAY)
        .bind(of_its_own)
        .bind(REOPENED_UNLISTED_IN_ONE_RUN)
        .fetch_all(db)
        .await
        .map_err(database_error)?;
        Ok(rows
            .iter()
            .map(|row| ReopenedPost {
                post: row.get("post"),
                photos: row.get("photos"),
                sizes: row.get("sizes"),
            })
            .collect())
    }
}

/// How wide a photo of a post from the last years nearly always is: 95 of 100 were in 2026.
const USUAL_WIDTH: i64 = 1440;

/// How the posts of the last day ended, for the watch over the server.
#[derive(Clone)]
pub struct RecentPosts {
    pool: PgPool,
}
impl RecentPosts {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
    /// The skipped ones, and all that were opened. A post that somebody else published is
    /// left out on purpose, so it is none of them.
    pub async fn skipped(&self) -> Result<(u64, u64)> {
        let row = sqlx::query(
            "SELECT count(DISTINCT post_id) FILTER (WHERE job_state='acquisition_skipped') AS skipped,
              count(DISTINCT post_id) AS opened FROM library.job_posts
             WHERE coalesce(deferred_at,updated_at)>clock_timestamp()-interval '1 day'
              AND (job_state='accepted' OR (job_state='acquisition_skipped' AND defer_reason<>ALL($1::text[])))",
        )
        .bind(reasons(Outlook::Foreign))
        .fetch_one(&self.pool)
        .await
        .map_err(database_error)?;
        Ok((number(&row, "skipped")?, number(&row, "opened")?))
    }
    /// The photos that are new since a day and narrower than Instagram usually gives them, and
    /// all of them. Posts from before 2021 are often smaller, so they tell nothing.
    pub async fn small(&self) -> Result<(u64, u64)> {
        let row = sqlx::query(
            "SELECT count(*) FILTER (WHERE p.pixel_width<$1) AS small, count(*) AS new
             FROM library.photos p
             WHERE p.added_at>clock_timestamp()-interval '1 day' AND p.added_via='collected'
              AND p.pixel_width IS NOT NULL AND EXISTS(SELECT FROM library.post_photos s
                JOIN library.posts o ON o.id=s.post_id
                WHERE s.file_id=p.id AND o.published_at_utc>='2021-01-01')",
        )
        .bind(USUAL_WIDTH)
        .fetch_one(&self.pool)
        .await
        .map_err(database_error)?;
        Ok((number(&row, "small")?, number(&row, "new")?))
    }
}

/// The posts that the last check of this job wants to open again.
async fn reopened(db: &mut PgConnection, job: Uuid) -> Result<Vec<i64>> {
    let posts: Option<Value> = sqlx::query_scalar(
        "SELECT coalesce(result->'reopened','[]') FROM library.processing_tasks
         WHERE kind='archive_scan' AND job_id=$1 AND state='done' AND details=(SELECT jsonb_build_object('folder',
          profile_snapshot->'folder','job_type',job_type) FROM library.jobs WHERE id=$1)
         ORDER BY created_at DESC,id LIMIT 1",
    )
    .bind(job)
    .fetch_optional(db)
    .await
    .map_err(database_error)?;
    serde_json::from_value(posts.unwrap_or_else(|| json!([])))
        .map_err(|_| Error::conflict("The stored check is invalid."))
}

/// Adds the posts that the check of this job chose. Only a new scan calls this.
pub(crate) async fn adopt(db: &mut PgConnection, job: Uuid, scan: i64) -> Result<()> {
    let posts = reopened(db, job).await?;
    if posts.is_empty() {
        return Ok(());
    }
    let added = sqlx::query(include_str!("../../sql/compact/reopened/adopt.sql"))
        .bind(job)
        .bind(scan)
        .bind(posts)
        .execute(db)
        .await
        .map_err(database_error)?;
    tracing::info!(event="posts_reopened",trace_id=%job,posts=added.rows_affected(),stage="reopened_posts","Skipped posts and posts with missing photos are opened again");
    Ok(())
}

/// Before a job goes on in a new run: a post that it opened again in vain is skipped again, and
/// a finished one stays finished after three runs. Only a later job tries it once more.
pub(crate) async fn rest(db: &mut PgConnection, job: Uuid, run: Uuid) -> Result<()> {
    sqlx::query(include_str!("../../sql/compact/reopened/rest.sql"))
        .bind(job)
        .bind(run)
        .bind(muselens_core::base::limits::LEFT_IN_VAIN)
        .execute(db)
        .await
        .map_err(database_error)?;
    Ok(())
}

fn number(row: &sqlx::postgres::PgRow, name: &str) -> Result<u64> {
    u64::try_from(row.get::<i64, _>(name))
        .map_err(|_| Error::conflict("Stored post counts are invalid."))
}

pub(crate) async fn list(
    db: &mut PgConnection,
    profile: i64,
    after: Option<i64>,
) -> Result<SkippedPage> {
    let rows = decide(candidates!("../../sql/compact/reopened/list.sql"), profile)
        .bind(after)
        .bind(LIST_ROWS as i64 + 1)
        .fetch_all(db)
        .await
        .map_err(database_error)?;
    let time = |row: &sqlx::postgres::PgRow, name: &str| {
        row.get::<Option<DateTime<Utc>>, _>(name).map(Into::into)
    };
    let shown = &rows[..rows.len().min(LIST_ROWS)];
    let posts = shown.iter().map(|row| {
        Ok(SkippedPost {
            post: row.get("post"),
            url: row.get("url"),
            published_at: time(row, "published_at"),
            reason: row.get("reason"),
            missing_photos: number(row, "missing_photos")?,
            tries: number(row, "tries")?,
            last_try: time(row, "last_try"),
            next: match row.get("next") {
                "next_run" => NextTry::NextRun,
                "later" => NextTry::Later,
                "on_request" => NextTry::OnRequest,
                "outside_dates" => NextTry::OutsideDates,
                _ => NextTry::Never,
            },
        })
    });
    Ok(SkippedPage {
        posts: posts.collect::<Result<_>>()?,
        total: rows.first().map_or(Ok(0), |row| number(row, "total"))?,
        next_cursor: shown
            .last()
            .filter(|_| rows.len() > LIST_ROWS)
            .map(|row| row.get::<i64, _>("post_id").to_string()),
    })
}

/// How many posts the owner's request covers.
pub(crate) async fn ask(
    db: &mut PgConnection,
    profile: i64,
    posts: &[&str],
    change: &Change<'_>,
) -> Result<i64> {
    let posts: Vec<String> = posts.iter().map(|post| (*post).to_owned()).collect();
    decide(candidates!("../../sql/compact/reopened/ask.sql"), profile)
        .bind(posts)
        .bind(change.request_id)
        .bind(change.actor.to_owned())
        .fetch_one(db)
        .await
        .map_err(database_error)
        .map(|row| row.get(0))
}

/// Notes that the owner chose this photo. False when it is no photo to get.
pub(crate) async fn want(
    db: &mut PgConnection,
    profile: i64,
    post: &str,
    slide: u32,
    change: &Change<'_>,
) -> Result<bool> {
    decide(candidates!("../../sql/compact/reopened/want.sql"), profile)
        .bind(post.to_owned())
        .bind(i64::from(slide))
        .bind(change.request_id)
        .bind(change.actor.to_owned())
        .execute(db)
        .await
        .map_err(database_error)
        .map(|done| done.rows_affected() == 1)
}

/// Notes that the owner wants larger files of these photos. Returns how many photos it is about.
pub(crate) async fn enlarge(
    db: &mut PgConnection,
    profile: i64,
    posts: &[String],
    photos: &LargerPhotos,
    change: &Change<'_>,
) -> Result<u64> {
    decide(
        candidates!("../../sql/compact/reopened/enlarge.sql"),
        profile,
    )
    .bind(posts.to_vec())
    .bind(i64::from(photos.narrower_than))
    .bind(photos.since.utc())
    .bind(change.request_id)
    .bind(change.actor.to_owned())
    .execute(db)
    .await
    .map_err(database_error)
    .map(|done| done.rows_affected())
}
