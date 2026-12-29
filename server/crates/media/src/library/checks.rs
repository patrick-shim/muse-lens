//! Carries out the checks that the claims of jobs ask for. It works beside the queue of the
//! archive worker, because a collection waits for it. Its errors never stop the worker.
use crate::{library::profile_check::ProfileCheck, storage::FilesystemArchive};
use muselens_core::{Error, Result, base::limits::CHECK_LEASE};
use muselens_postgres::{
    base::bell::Bell,
    collection::archive_checks::{ArchiveChecks, ClaimedCheck},
};
use serde_json::Value;
use sqlx::PgPool;
use std::time::Duration;
use tokio::sync::watch;
use uuid::Uuid;

#[derive(Clone)]
pub struct Checks {
    tasks: ArchiveChecks,
    check: ProfileCheck,
    archive: Uuid,
}
impl Checks {
    pub fn new(pool: PgPool, files: FilesystemArchive) -> Self {
        Self {
            tasks: ArchiveChecks::new(pool.clone()),
            archive: files.archive_uuid,
            check: ProfileCheck::new(pool, files),
        }
    }
    pub fn settled_for(mut self, time: Duration) -> Self {
        self.check = self.check.settled_for(time);
        self
    }
    pub fn searching_for(mut self, time: Duration) -> Self {
        self.check = self.check.searching_for(time);
        self
    }
    /// True when it worked on a check.
    pub async fn run(&self, worker: Uuid) -> Result<bool> {
        let Some(claim) = self.tasks.claim(worker, self.archive).await? else {
            return Ok(false);
        };
        let result = tokio::select! {
            result = self.carry_out(&claim) => result,
            () = self.lost(&claim) => {
                tracing::warn!(event="lease_lost",task_id=%claim.id,stage="archive_check","Another program continues this check");
                return Ok(true);
            }
        };
        match &result {
            Ok(report) => {
                tracing::info!(event="folder_checked",task_id=%claim.id,stage="archive_check",detail=%told(report),"The database agrees with the folder");
            }
            Err(error) => {
                tracing::warn!(event="folder_check_failed",task_id=%claim.id,error_type=%error.code,stage="archive_check","The folder could not be checked, so the collection waits");
            }
        }
        self.tasks.finish(&claim, result).await?;
        Ok(true)
    }
    async fn carry_out(&self, claim: &ClaimedCheck) -> Result<Value> {
        let report = self.check.run(claim).await?;
        serde_json::to_value(&report).map_err(|_| Error::internal("The report is invalid."))
    }
    /// Ends when this program does not have the check any more.
    async fn lost(&self, claim: &ClaimedCheck) {
        loop {
            tokio::time::sleep(CHECK_LEASE / 3).await;
            // Without an answer the lease may still be extended the next time.
            if matches!(self.tasks.heartbeat(claim).await, Ok(false)) {
                return;
            }
        }
    }
    pub async fn serve(
        self,
        worker: Uuid,
        wait: Duration,
        mut bell: Bell,
        mut stopped: watch::Receiver<bool>,
    ) {
        while !*stopped.borrow() {
            match self.run(worker).await {
                Ok(true) => continue,
                Ok(false) => (),
                Err(error) => {
                    tracing::warn!(event="folder_check_later",error_type=%error.code,stage="archive_check","The next check is looked for later");
                }
            }
            tokio::select! {
                () = tokio::time::sleep(wait) => (),
                () = bell.rung() => (),
                changed = stopped.changed() => if changed.is_err() { return; },
            }
        }
    }
}

/// The report as the log may have it: how many instead of which files and posts.
fn told(report: &Value) -> Value {
    let mut told = report.clone();
    for value in told
        .as_object_mut()
        .into_iter()
        .flat_map(|all| all.values_mut())
    {
        if let Value::Array(names) = value {
            *value = names.len().into();
        }
    }
    told
}
