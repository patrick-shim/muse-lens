//! The posts of a profile without all of their photos on the NAS: skipped ones and finished
//! ones that lost a photo. `candidates.sql` decides when each is opened again. The check
//! before a collection asks for them, and the first batch of the discovery adds them to the
//! job. A post that fails every time is not opened by every run, and thousands of missing
//! photos do not hold back new posts.
use crate::{archive_checks, database_error};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, Result,
    contracts::web::{NextTry, SkippedPage, SkippedPost},
    limits::{
        LIST_ROWS, REOPENED_IN_ONE_DAY, REOPENED_IN_ONE_RUN, REOPENED_IN_VAIN,
        REOPENED_IN_VAIN_AT_ALL, REOPENED_IN_VAIN_DAYS,
    },
    reopened::{Outlook, reasons},
    web_views::Change,
};
use sqlx::{PgConnection, Row, postgres::PgArguments, query::Query};
use uuid::Uuid;

macro_rules! candidates {
    ($file:literal) => {
        concat!(
            include_str!("../sql/compact/reopened/candidates.sql"),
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
        let posts: i64 = sqlx::query_scalar(include_str!("../sql/compact/reopened/settle.sql"))
            .bind(self.profile)
            .bind(Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false))
            .fetch_one(db)
            .await
            .map_err(database_error)?;
        usize::try_from(posts).map_err(|_| Error::conflict("Stored post counts are invalid."))
    }
    /// The posts for one run: the ones tried least, then the newest.
    pub async fn choose(self, db: &mut PgConnection) -> Result<Vec<ReopenedPost>> {
        let rows = decide(
            candidates!("../sql/compact/reopened/choose.sql"),
            self.profile,
        )
        .bind(self.full_pass)
        .bind(REOPENED_IN_ONE_RUN)
        .bind(REOPENED_IN_ONE_DAY)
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

/// Adds the posts that the check of this job chose. Only a new scan calls this.
pub(crate) async fn adopt(db: &mut PgConnection, job: Uuid, scan: i64) -> Result<()> {
    let posts = archive_checks::reopened(db, job).await?;
    if posts.is_empty() {
        return Ok(());
    }
    let added = sqlx::query(include_str!("../sql/compact/reopened/adopt.sql"))
        .bind(job)
        .bind(scan)
        .bind(posts)
        .execute(db)
        .await
        .map_err(database_error)?;
    tracing::info!(job_id=%job,posts=added.rows_affected(),stage="reopened_posts","Skipped posts and posts with missing photos are opened again");
    Ok(())
}

/// Before a job goes on in a new run: a skipped post that it opened again in vain is
/// skipped again, and only a later job tries it once more.
pub(crate) async fn rest(db: &mut PgConnection, job: Uuid, run: Uuid) -> Result<()> {
    sqlx::query(include_str!("../sql/compact/reopened/rest.sql"))
        .bind(job)
        .bind(run)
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
    let rows = decide(candidates!("../sql/compact/reopened/list.sql"), profile)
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
    decide(candidates!("../sql/compact/reopened/ask.sql"), profile)
        .bind(posts)
        .bind(change.request_id)
        .bind(change.actor.to_owned())
        .fetch_one(db)
        .await
        .map_err(database_error)
        .map(|row| row.get(0))
}
