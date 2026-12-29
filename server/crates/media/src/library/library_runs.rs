//! The check of the whole archive as a [`Chore`].
use crate::{
    library::{chores::Chore, library_check::LibraryCheck},
    storage::FilesystemArchive,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use muselens_core::{
    Result,
    archive::{chores::Ended, library_check::Findings},
};
use muselens_postgres::archive::{
    chores::{Chores, Claim},
    library_checks::LibraryChecks,
};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone)]
pub struct LibraryRuns {
    tasks: LibraryChecks,
    check: LibraryCheck,
    archive: Uuid,
}
impl LibraryRuns {
    pub fn new(pool: PgPool, files: FilesystemArchive) -> Self {
        Self {
            tasks: LibraryChecks::new(pool.clone()),
            archive: files.archive_uuid,
            check: LibraryCheck::new(pool, files),
        }
    }
    /// Another way to check, for tests.
    pub fn with(mut self, change: impl FnOnce(LibraryCheck) -> LibraryCheck) -> Self {
        self.check = change(self.check);
        self
    }
}
#[async_trait]
impl Chore for LibraryRuns {
    type Found = Findings;
    fn tasks(&self) -> &Chores {
        &self.tasks
    }
    fn archive(&self) -> Uuid {
        self.archive
    }
    async fn plan(&self, now: DateTime<Utc>) -> Result<()> {
        self.tasks.plan(now).await
    }
    async fn carry_out(&self, run: &Claim) -> Ended<Findings> {
        self.check.run(&run.clone().into()).await
    }
    fn report(&self, run: &Claim, found: &Findings) {
        let report = &found.report;
        tracing::info!(event="library_checked",task_id=%run.id,kind=run.mode,files=report.files,added=report.added,moved=report.moved,edited=report.edited,missing=report.missing,unseen=report.unseen,later=report.later,problems=report.problem_count,damaged=found.damaged.len(),agrees=report.agrees,asks=found.asked.is_some(),stage="library_check","The archive was checked");
    }
    async fn finish(&self, run: &Claim, ended: &Ended<Findings>) -> Result<()> {
        self.tasks.finish(&run.clone().into(), ended).await?;
        Ok(())
    }
}
