//! The order of a new run of all profiles. Whether a complete pass is owed follows the rule
//! of `covered_posts`. It is asked here for all profiles at once while other computers wait
//! for their work, so it reads the newest jobs first and stops at the one that decides.
use chrono::{DateTime, Utc};
use scrapper_core::{
    Result,
    contracts::web::ProfilePriority,
    pace::{RunProfile, run_order},
};
use sqlx::PgConnection;
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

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
    id: Uuid,
    profile_id: i64,
    job_type: String,
    started_at: DateTime<Utc>,
    date_from: Option<String>,
    closed: bool,
    reached_end: bool,
}
enum Pass {
    Owed(bool),
    /// First it has to be known whether the post limit left posts out of these.
    Unknown(Vec<Uuid>),
}
/// Same answer as `covered_posts::full_pass_owed`, from the newest job back.
fn pass(jobs: &[Job], date_from: Option<&str>, limited: &HashMap<Uuid, bool>, most: usize) -> Pass {
    let mut unknown = Vec::new();
    for job in jobs {
        let start = job.date_from.as_deref();
        let narrower =
            job.closed && start.is_some_and(|from| date_from.is_none_or(|now| from > now));
        if job.closed && job.reached_end && !narrower {
            match limited.get(&job.id) {
                Some(false) if unknown.is_empty() => return Pass::Owed(false),
                Some(_) => {}
                None => unknown.push(job.id),
            }
        }
        // A limited pass, or one that may be, decides only when the owner asked for it.
        if unknown.is_empty() && (job.job_type == "scan" || narrower) {
            return Pass::Owed(true);
        }
        if unknown.len() == most {
            break;
        }
    }
    if unknown.is_empty() {
        Pass::Owed(true)
    } else {
        Pass::Unknown(unknown)
    }
}

/// `rescan` means that every profile of this run gets a complete pass.
pub(crate) async fn order(
    connection: &mut PgConnection,
    candidates: Vec<Candidate>,
    rescan: bool,
) -> Result<Vec<i64>> {
    let ids: Vec<i64> = candidates.iter().map(|profile| profile.id).collect();
    let rows: Vec<Job> =
        sqlx::query_as(include_str!("../sql/compact/discovery/run_order_jobs.sql"))
            .bind(&ids)
            .fetch_all(&mut *connection)
            .await
            .map_err(super::database_error)?;
    let mut jobs: BTreeMap<i64, Vec<Job>> = BTreeMap::new();
    for job in rows {
        jobs.entry(job.profile_id).or_default().push(job);
    }
    let of = |id: i64| jobs.get(&id).map_or(&[][..], Vec::as_slice);
    let mut owed: HashMap<i64, bool> = HashMap::new();
    if rescan {
        owed.extend(ids.iter().map(|id| (*id, true)));
    }
    let mut limited: HashMap<Uuid, bool> = HashMap::new();
    let mut most = 1;
    while owed.len() < candidates.len() {
        let mut ask = Vec::new();
        for profile in &candidates {
            if owed.contains_key(&profile.id) {
                continue;
            }
            match pass(of(profile.id), profile.date_from.as_deref(), &limited, most) {
                Pass::Owed(answer) => {
                    owed.insert(profile.id, answer);
                }
                Pass::Unknown(jobs) => ask.extend(jobs),
            }
        }
        if ask.is_empty() {
            break;
        }
        let found: Vec<Uuid> =
            sqlx::query_scalar(include_str!("../sql/compact/discovery/limited_jobs.sql"))
                .bind(&ask)
                .fetch_all(&mut *connection)
                .await
                .map_err(super::database_error)?;
        limited.extend(ask.into_iter().map(|id| (id, false)));
        limited.extend(found.into_iter().map(|id| (id, true)));
        // A profile whose every pass was limited must not need a question for each.
        most *= 4;
    }
    Ok(run_order(
        candidates
            .into_iter()
            .map(|profile| RunProfile {
                id: profile.id,
                priority: profile.priority,
                needs_complete_pass: owed[&profile.id],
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The rule as `covered_posts` states it, oldest first.
    fn plain(jobs: &[Job], date_from: Option<&str>, limited: &HashMap<Uuid, bool>) -> bool {
        jobs.iter().rev().fold(true, |owed, job| {
            let narrower = job
                .date_from
                .as_deref()
                .is_some_and(|from| date_from.is_none_or(|now| from > now));
            if job.closed && job.reached_end && !limited[&job.id] && !narrower {
                false
            } else {
                owed || job.job_type == "scan" || (job.closed && narrower)
            }
        })
    }
    #[test]
    fn the_newest_deciding_job_gives_the_same_answer_as_all_jobs() {
        let mut seed = 7_u64;
        let mut below = |most: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % most
        };
        let mut answers = [0, 0];
        for _ in 0..20_000 {
            let mut truth = HashMap::new();
            let jobs: Vec<Job> = (0..below(7))
                .map(|n| {
                    let id = Uuid::from_u128(u128::from(n));
                    truth.insert(id, below(3) == 0);
                    Job {
                        id,
                        profile_id: 1,
                        job_type: if below(5) == 0 { "scan" } else { "sync" }.into(),
                        started_at: DateTime::UNIX_EPOCH,
                        date_from: (below(2) == 0).then(|| format!("2024-0{}-01", 1 + below(3))),
                        closed: below(4) > 0,
                        reached_end: below(2) == 0,
                    }
                })
                .collect();
            let now = [None, Some("2024-02-01")][below(2) as usize];
            let mut known = HashMap::new();
            let mut most = 1;
            let owed = loop {
                match pass(&jobs, now, &known, most) {
                    Pass::Owed(owed) => break owed,
                    Pass::Unknown(ids) => {
                        assert!(ids.iter().all(|id| !known.contains_key(id)));
                        known.extend(ids.iter().map(|id| (*id, truth[id])));
                    }
                }
                most *= 4;
            };
            assert_eq!(owed, plain(&jobs, now, &truth));
            answers[usize::from(owed)] += 1;
        }
        assert!(answers.iter().all(|count| *count > 1_000));
    }
}
