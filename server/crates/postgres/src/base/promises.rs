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
use sqlx::PgPool;

/// How many of the broken records are named.
const EXAMPLES: usize = 5;

struct Promise {
    name: &'static str,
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
        "저장된 장마다 사진이 있고, 그 사진의 자리가 적혀 있음",
        include_str!("../../sql/compact/promises/slides_hold_photos.sql"),
    ),
    promise(
        "slides_are_what_came",
        "앱이 보낸 사진과 저장한 사진의 내용이 똑같음",
        include_str!("../../sql/compact/promises/slides_are_what_came.sql"),
    ),
    promise(
        "removed_photos",
        "없어진 사진 표시가 사진의 자리와 맞음",
        include_str!("../../sql/compact/promises/removed_photos.sql"),
    ),
    promise(
        "captions_are_shown",
        "캡션이 있는 사진은 그중 하나를 보여 줌",
        include_str!("../../sql/compact/promises/captions_are_shown.sql"),
    ),
    promise(
        "finished_posts",
        "끝난 포스트의 장 수가 맞고, 모든 장이 끝났음",
        include_str!("../../sql/compact/promises/finished_posts.sql"),
    ),
    promise(
        "jobs_and_runs",
        "수집 중인 작업에만 일하는 컴퓨터가 있음",
        include_str!("../../sql/compact/promises/jobs_and_runs.sql"),
    ),
    promise(
        "finished_jobs",
        "성공한 작업에 남은 포스트나 사진이 없음",
        include_str!("../../sql/compact/promises/finished_jobs.sql"),
    ),
    promise(
        "receipts_go_on",
        "서버를 기다리는 사진은 모두 대기열에 있음",
        include_str!("../../sql/compact/promises/receipts_go_on.sql"),
    ),
    promise(
        "queue_goes_on",
        "시작한 저장 작업이 멈춘 채로 있지 않음",
        include_str!("../../sql/compact/promises/queue_goes_on.sql"),
    ),
    promise(
        "queue_is_wanted",
        "대기열에 필요 없는 일이 없음",
        include_str!("../../sql/compact/promises/queue_is_wanted.sql"),
    ),
    promise(
        "settings_are_there",
        "수집 기준, 저장소, 프로필 폴더가 정해져 있음",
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
                means: promise.means.into(),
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
    use super::PROMISES;

    #[test]
    fn the_owner_can_read_what_keeps_each_promise() {
        let written = include_str!("../../../../PROMISES.md");
        for promise in PROMISES {
            let line = format!("| `{}` | {} |", promise.name, promise.means);
            assert!(written.contains(&line), "PROMISES.md lacks {line}");
        }
    }
}
