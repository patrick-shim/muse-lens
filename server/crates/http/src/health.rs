//! Problems of the server itself, found before they stop the work. One loop looks now and
//! then; the progress shows what it found last, so no page waits for a check.
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use muselens_core::{
    Result,
    contracts::web::{Problem, ProblemKind, Progress},
    retry::Backoff,
    web_views::{ProgressReader, WatchKind, Watermarks},
};
use muselens_postgres::{certificate, connection::DatabasePolicy};
use std::{sync::Arc, time::Duration};
use tokio::{sync::watch, task::JoinHandle};

const CHECK_EVERY: Duration = Duration::from_secs(12 * 60 * 60);
/// While something is wrong, so that it is gone soon after it was put right.
const CHECK_AGAIN: Duration = Duration::from_secs(60 * 60);
const RETRY_FIRST: Duration = Duration::from_secs(60);
/// An owner who looks once a week still has a week to change the certificate.
const NOTICE_DAYS: i64 = 14;

type Found = Vec<Problem>;

/// The certificate as a problem, once its end is near.
fn certificate_problem(end: DateTime<Utc>, now: DateTime<Utc>) -> Option<Problem> {
    let days = (end - now).num_days();
    (days < NOTICE_DAYS).then(|| Problem {
        kind: ProblemKind::DatabaseCertificate,
        username: None,
        count: u64::try_from(days).unwrap_or(0),
        at: Some(end.into()),
    })
}

/// Look until the service ends. A check that did not work keeps what was found before.
async fn look(policy: DatabasePolicy, found: watch::Sender<Found>) {
    let mut retry = Backoff::new(RETRY_FIRST, CHECK_EVERY);
    loop {
        let wait = match certificate::ends(&policy).await {
            Ok(end) => {
                retry.reset();
                let problem = certificate_problem(end, Utc::now());
                let now: Found = problem.into_iter().collect();
                let changed = found.send_if_modified(|before| {
                    let changed = *before != now;
                    before.clone_from(&now);
                    changed
                });
                // Once a day, when the days that are left change.
                if let (true, Some(problem)) = (changed, now.first()) {
                    tracing::warn!(
                        code = "database_certificate",
                        days_left = problem.count,
                        ends = %end,
                        "The certificate of the database ends soon"
                    );
                }
                if now.is_empty() {
                    CHECK_EVERY
                } else {
                    CHECK_AGAIN
                }
            }
            Err(error) => {
                let wait = retry.next_delay();
                tracing::warn!(
                    code = "database_certificate_unknown",
                    reason = %error.message,
                    retry_delay_seconds = wait.as_secs(),
                );
                wait
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// The progress of the work together with the problems of the server.
pub(crate) struct WithHealth {
    work: Arc<dyn ProgressReader>,
    found: watch::Receiver<Found>,
    looking: JoinHandle<()>,
}
impl WithHealth {
    pub(crate) fn start(work: Arc<dyn ProgressReader>, policy: DatabasePolicy) -> Self {
        let (sender, found) = watch::channel(Found::new());
        Self {
            work,
            found,
            looking: tokio::spawn(look(policy, sender)),
        }
    }
}
impl Drop for WithHealth {
    fn drop(&mut self) {
        self.looking.abort();
    }
}

#[async_trait]
impl ProgressReader for WithHealth {
    async fn progress(&self) -> Result<Progress> {
        let mut progress = self.work.progress().await?;
        progress
            .problems
            .splice(0..0, self.found.borrow().iter().cloned());
        Ok(progress)
    }
    async fn watermarks(&self) -> Result<Watermarks> {
        let mut marks = self.work.watermarks().await?;
        marks.insert(
            (WatchKind::Progress, "health".to_owned()),
            format!("{:?}", *self.found.borrow()),
        );
        Ok(marks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use muselens_core::contracts::web::TodayCounts;

    struct Nothing;
    #[async_trait]
    impl ProgressReader for Nothing {
        async fn progress(&self) -> Result<Progress> {
            Ok(Progress {
                running: Vec::new(),
                waiting: Vec::new(),
                waiting_total: 0,
                problems: Vec::new(),
                today: TodayCounts {
                    photos_saved: 0,
                    photos_without_person: 0,
                    photos_failed: 0,
                    profiles_finished: 0,
                },
                computers: Vec::new(),
            })
        }
        async fn watermarks(&self) -> Result<Watermarks> {
            Ok(Watermarks::new())
        }
    }

    #[test]
    fn a_certificate_is_a_problem_in_its_last_two_weeks() {
        let now = Utc::now();
        let left = |days| {
            certificate_problem(now + chrono::Duration::days(days), now).map(|found| found.count)
        };
        assert_eq!([left(400), left(14), left(13)], [None, None, Some(13)]);
        assert_eq!([left(0), left(-3)], [Some(0), Some(0)]);
    }

    #[tokio::test]
    async fn what_was_found_is_in_the_progress_and_changes_it() {
        let (sender, found) = watch::channel(Found::new());
        let health = WithHealth {
            work: Arc::new(Nothing),
            found,
            looking: tokio::spawn(async {}),
        };
        let before = health.watermarks().await.unwrap();
        assert!(health.progress().await.unwrap().problems.is_empty());
        let end = Utc::now() + chrono::Duration::days(5);
        sender.send_replace(certificate_problem(end, Utc::now()).into_iter().collect());
        let problems = health.progress().await.unwrap().problems;
        assert_eq!(problems[0].kind, ProblemKind::DatabaseCertificate);
        assert_ne!(before, health.watermarks().await.unwrap());
    }
}
