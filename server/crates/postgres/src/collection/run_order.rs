//! The order of a new run of all profiles. It is asked for all of them at once while other
//! computers wait for their work, so the jobs come with one question.
use crate::collection::covered_posts::{PastPass, full_pass_owed};
use chrono::{DateTime, Utc};
use muselens_core::{
    Result,
    collection::pace::{RunProfile, run_order},
    contracts::web::ProfilePriority,
};
use sqlx::PgConnection;
use std::collections::BTreeMap;

pub(crate) struct Candidate {
    pub(crate) id: i64,
    pub(crate) priority: ProfilePriority,
    /// Start of the date range that applies now.
    pub(crate) date_from: Option<String>,
    /// Counts only for a profile whose jobs are gone.
    pub(crate) last_successful_sync: Option<DateTime<Utc>>,
}
#[derive(sqlx::FromRow)]
struct Job {
    profile_id: i64,
    job_type: String,
    started_at: DateTime<Utc>,
    date_from: Option<String>,
    closed: bool,
    reached_end: bool,
}
/// `rescan` means that every profile of this run gets a complete pass.
pub(crate) async fn order(
    connection: &mut PgConnection,
    candidates: Vec<Candidate>,
    rescan: bool,
) -> Result<Vec<i64>> {
    let ids: Vec<i64> = candidates.iter().map(|profile| profile.id).collect();
    let rows: Vec<Job> = sqlx::query_as(include_str!(
        "../../sql/compact/discovery/run_order_jobs.sql"
    ))
    .bind(&ids)
    .fetch_all(&mut *connection)
    .await
    .map_err(crate::database_error)?;
    let mut jobs: BTreeMap<i64, Vec<Job>> = BTreeMap::new();
    for job in rows {
        jobs.entry(job.profile_id).or_default().push(job);
    }
    let of = |id: i64| jobs.get(&id).map_or(&[][..], Vec::as_slice);
    let owed = |profile: &Candidate| {
        let passes = of(profile.id).iter().rev().map(|job| PastPass {
            job_type: &job.job_type,
            date_from: job.date_from.as_deref(),
            closed: job.closed,
            reached_end: job.reached_end,
        });
        rescan || full_pass_owed(passes, profile.date_from.as_deref())
    };
    Ok(run_order(
        candidates
            .into_iter()
            .map(|profile| RunProfile {
                id: profile.id,
                priority: profile.priority,
                needs_complete_pass: owed(&profile),
                // A look at the whole new part counts, even if one of its posts failed.
                last_checked_at: of(profile.id)
                    .iter()
                    .find(|job| job.closed)
                    .map(|job| job.started_at)
                    .or(profile.last_successful_sync),
            })
            .collect(),
    ))
}
