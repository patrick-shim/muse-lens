//! What must be true of the records at every moment, whatever stopped and in whichever order.
//! The database itself keeps what a constraint can say (`tables.sql`). These here go over several
//! tables, so the code keeps them, and this one list finds out where it did not. The command
//! `muselens server database verify` and the ends of the random tests read it.
//! Whether the files agree with the records is the matter of [`crate::archive::library_checks`].
use crate::database_error;
use async_trait::async_trait;
use chrono::Utc;
use muselens_core::{
    Result,
    archive::records_check::RecordsReader,
    contracts::records_check::{RecordPromise, RecordsCheck},
};
use muselens_language::phrase;
use sqlx::PgPool;

/// How many of the broken records are named.
const EXAMPLES: usize = 5;

struct Promise {
    name: &'static str,
    /// In English. The catalog of the server has the Korean.
    means: &'static str,
    /// Finds the records that break it, one row with an `id` for each.
    broken: &'static str,
}
const fn promise(name: &'static str, means: &'static str, broken: &'static str) -> Promise {
    Promise {
        name,
        means,
        broken,
    }
}
const PROMISES: &[Promise] = &[
    promise(
        "slides_hold_photos",
        "Every saved slide has a photo, and the place of that photo is recorded",
        include_str!("../../sql/compact/promises/slides_hold_photos.sql"),
    ),
    promise(
        "slides_are_what_came",
        "Every photo is saved exactly as the app sent it",
        include_str!("../../sql/compact/promises/slides_are_what_came.sql"),
    ),
    promise(
        "removed_photos",
        "Photos marked as gone have no place, and all others have one",
        include_str!("../../sql/compact/promises/removed_photos.sql"),
    ),
    promise(
        "captions_are_shown",
        "A photo with captions shows one of them",
        include_str!("../../sql/compact/promises/captions_are_shown.sql"),
    ),
    promise(
        "finished_posts",
        "Finished posts have the right number of slides, and all of them are finished",
        include_str!("../../sql/compact/promises/finished_posts.sql"),
    ),
    promise(
        "jobs_and_runs",
        "Only work that is being collected has a computer working on it",
        include_str!("../../sql/compact/promises/jobs_and_runs.sql"),
    ),
    promise(
        "finished_jobs",
        "Work that succeeded has no posts or photos left",
        include_str!("../../sql/compact/promises/finished_jobs.sql"),
    ),
    promise(
        "receipts_go_on",
        "All photos that wait for the server are in the queue",
        include_str!("../../sql/compact/promises/receipts_go_on.sql"),
    ),
    promise(
        "queue_goes_on",
        "No save that was started stands still",
        include_str!("../../sql/compact/promises/queue_goes_on.sql"),
    ),
    promise(
        "queue_is_wanted",
        "The queue holds nothing that is not needed",
        include_str!("../../sql/compact/promises/queue_is_wanted.sql"),
    ),
    promise(
        "settings_are_there",
        "The collecting rules, the storage and the profile folders are set",
        include_str!("../../sql/compact/promises/settings_are_there.sql"),
    ),
];

pub struct Records {
    pool: PgPool,
}
impl Records {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl RecordsReader for Records {
    async fn check(&self) -> Result<RecordsCheck> {
        // One moment for all of them, so that work in progress breaks none.
        let mut moment = self.pool.begin().await.map_err(database_error)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ,READ ONLY")
            .execute(&mut *moment)
            .await
            .map_err(database_error)?;
        let mut checks = Vec::with_capacity(PROMISES.len());
        for promise in PROMISES {
            let statement = format!(
                "SELECT count(*),coalesce((array_agg(id ORDER BY id))[1:{EXAMPLES}],'{{}}') FROM ({}) broken",
                promise.broken
            );
            let (broken, examples): (i64, Vec<String>) = sqlx::query_as(&statement)
                .fetch_one(&mut *moment)
                .await
                .map_err(database_error)?;
            if broken > 0 {
                tracing::error!(
                    event = "promise_broken",
                    promise = promise.name,
                    records = broken,
                    "Records break a promise"
                );
            }
            checks.push(RecordPromise {
                name: promise.name.into(),
                means: phrase(promise.means).into(),
                broken: broken.unsigned_abs(),
                examples,
            });
        }
        moment.commit().await.map_err(database_error)?;
        Ok(RecordsCheck {
            checked_at: Utc::now().into(),
            broken: checks.iter().map(|check| check.broken).sum(),
            checks,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{PROMISES, phrase};

    #[test]
    fn the_owner_can_read_what_keeps_each_promise() {
        let written = include_str!("../../../../PROMISES.md");
        for promise in PROMISES {
            let line = format!("| `{}` | {} |", promise.name, phrase(promise.means));
            assert!(written.contains(&line), "PROMISES.md lacks {line}");
        }
    }
}
