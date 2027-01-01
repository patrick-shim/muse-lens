//! The covered posts of a profile, worked out from the scans in the database. The rule
//! itself is `muselens_core::collection::coverage`, which the apps use too.
use chrono::{DateTime, Utc};
use muselens_core::{
    Result,
    collection::coverage::{
        CoveredPosts, LoadedPost, NextStep, Pin, ScanMode, SeenPost, next_step,
    },
};
use sqlx::{PgConnection, Row};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

/// The longest list in a claim. An app that gets a shorter list only scrolls further.
const CLAIM_POSTS: usize = 10_000;

/// So many posts of before are never all deleted, and the answer stays small.
const KNOWN_POSTS: i64 = 200;

/// Posts by which an app sees that the name of the profile did not go to somebody else. A list
/// that never closed covers none of them, and the covered ones may be deleted by now.
pub(crate) async fn known_posts(
    connection: &mut PgConnection,
    profile_id: i64,
) -> Result<Vec<String>> {
    sqlx::query_scalar(include_str!("../../sql/compact/discovery/known_posts.sql"))
        .bind(profile_id)
        .bind(KNOWN_POSTS)
        .fetch_all(connection)
        .await
        .map_err(crate::database_error)
}

/// How many posts of the profile the lists of its jobs showed.
pub(crate) async fn listed_posts(connection: &mut PgConnection, profile_id: i64) -> Result<i64> {
    sqlx::query_scalar(include_str!("../../sql/compact/discovery/listed_posts.sql"))
        .bind(profile_id)
        .fetch_one(connection)
        .await
        .map_err(crate::database_error)
}

#[derive(sqlx::FromRow)]
struct StartedJob {
    id: Uuid,
    job_type: String,
    cutoff: DateTime<Utc>,
    date_from: Option<String>,
    date_to: Option<String>,
    scans: Vec<i64>,
    reached_end: bool,
}
/// What one job did to the question whether a complete pass is owed.
pub(crate) struct PastPass<'a> {
    pub(crate) job_type: &'a str,
    pub(crate) date_from: Option<&'a str>,
    pub(crate) closed: bool,
    pub(crate) reached_end: bool,
}
/// A scan for new posts is not enough: no complete pass closed yet, the start of the date
/// range moved back, or the owner asked for one. An interrupted pass does not count, so the
/// next run makes another one. One that a limit on the posts ended early does: what it left is
/// adopted by the next job. `jobs` go from the oldest to the newest, and dates are ISO dates.
pub(crate) fn full_pass_owed<'a>(
    jobs: impl IntoIterator<Item = PastPass<'a>>,
    date_from: Option<&str>,
) -> bool {
    jobs.into_iter().fold(true, |owed, job| {
        // Its scan left out older posts that today's start asks for.
        let narrower = job
            .date_from
            .is_some_and(|from| date_from.is_none_or(|now| from > now));
        if job.closed && job.reached_end && !narrower {
            false
        } else {
            owed || job.job_type == "scan" || (job.closed && narrower)
        }
    })
}

#[derive(sqlx::FromRow)]
struct SeenRow {
    number: i64,
    shortcode: String,
    published_at_utc: Option<String>,
    publication_calendar_date: Option<String>,
}
impl SeenRow {
    fn published(&self) -> Option<DateTime<Utc>> {
        let time = DateTime::parse_from_rfc3339(self.published_at_utc.as_deref()?).ok()?;
        Some(time.with_timezone(&Utc))
    }
    /// None when it is older than the start that applied then and not older than today's. One
    /// without a date is finished, or nobody opened it yet and the next job adopts it.
    fn seen(&self, job: &StartedJob, date_from: Option<&str>) -> Option<SeenPost<'_>> {
        let post = |after_cutoff| SeenPost {
            post_code: &self.shortcode,
            after_cutoff,
        };
        let (Some(published), Some(date)) =
            (self.published(), self.publication_calendar_date.as_deref())
        else {
            return Some(post(false));
        };
        let before = |from: Option<&str>| from.is_some_and(|from| date < from);
        if before(job.date_from.as_deref()) && !before(date_from) {
            return None;
        }
        let after_range = job.date_to.as_deref().is_some_and(|to| date > to);
        Some(post(published > job.cutoff || after_range))
    }
}

pub(crate) struct ProfileCoverage {
    pub(crate) full_pass_owed: bool,
    covered: CoveredPosts,
    /// Newest first.
    codes: Vec<String>,
}
impl ProfileCoverage {
    /// `date_from` is the start of the date range that applies now.
    pub(crate) async fn load(
        connection: &mut PgConnection,
        profile_id: i64,
        date_from: Option<&str>,
    ) -> Result<Self> {
        let jobs: Vec<StartedJob> =
            sqlx::query_as(include_str!("../../sql/compact/discovery/covered_jobs.sql"))
                .bind(profile_id)
                .fetch_all(&mut *connection)
                .await
                .map_err(crate::database_error)?;
        let closed: Vec<(&StartedJob, i64)> = jobs
            .iter()
            .flat_map(|job| job.scans.iter().map(move |scan| (job, *scan)))
            .collect();
        let rows: Vec<SeenRow> =
            sqlx::query_as(include_str!("../../sql/compact/discovery/covered_seen.sql"))
                .bind(closed.iter().map(|(job, _)| job.id).collect::<Vec<_>>())
                .bind(closed.iter().map(|(_, scan)| *scan).collect::<Vec<_>>())
                .fetch_all(connection)
                .await
                .map_err(crate::database_error)?;
        let mut scans: BTreeMap<i64, Vec<&SeenRow>> = BTreeMap::new();
        for row in &rows {
            scans.entry(row.number).or_default().push(row);
        }
        let mut covered = CoveredPosts::default();
        for (number, (job, _)) in (1..).zip(&closed) {
            let seen = scans.get(&number).into_iter().flatten();
            covered.close_scan(seen.filter_map(|row| row.seen(job, date_from)));
        }
        let mut listed = HashSet::new();
        let mut newest: Vec<_> = rows
            .iter()
            .filter(|row| covered.contains(&row.shortcode) && listed.insert(&row.shortcode))
            .map(|row| (row.published(), &row.shortcode))
            .collect();
        newest.sort_unstable_by(|a, b| b.cmp(a));
        Ok(Self {
            full_pass_owed: full_pass_owed(
                jobs.iter().map(|job| PastPass {
                    job_type: &job.job_type,
                    date_from: job.date_from.as_deref(),
                    closed: !job.scans.is_empty(),
                    reached_end: job.reached_end,
                }),
                date_from,
            ),
            codes: newest.into_iter().map(|(_, code)| code.clone()).collect(),
            covered,
        })
    }
    pub(crate) fn claim_posts(mut self) -> Vec<String> {
        self.codes.truncate(CLAIM_POSTS);
        self.codes
    }
    /// The check of the server when an app closes a scan for new posts before the end of
    /// the profile.
    pub(crate) async fn may_stop(
        &self,
        connection: &mut PgConnection,
        job_id: Uuid,
        scan_id: i64,
        pass: i32,
    ) -> Result<bool> {
        let rows = sqlx::query(include_str!("../../sql/compact/discovery/covered_pass.sql"))
            .bind(job_id)
            .bind(scan_id)
            .bind(pass)
            .fetch_all(connection)
            .await
            .map_err(crate::database_error)?;
        let posts: Vec<LoadedPost<'_>> = rows
            .iter()
            .map(|row| {
                let post_code: &str = row.get("shortcode");
                LoadedPost {
                    post_code,
                    pin: match row.get("pin_state") {
                        "pinned" => Pin::Pinned,
                        "unpinned" => Pin::Unpinned,
                        _ => Pin::Unknown,
                    },
                    covered: self.covered.contains(post_code),
                }
            })
            .collect();
        Ok(next_step(ScanMode::NewPosts, &posts, false) == NextStep::StopAtKnownPosts)
    }
}
