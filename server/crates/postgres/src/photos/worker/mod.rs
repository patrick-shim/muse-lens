//! Capability-specific archive persistence with explicit transaction ownership.
mod arrivals;
pub mod jobs;
pub mod publication;
mod queries;
pub mod queue;
pub mod receipts;
pub mod registry;
mod rows;
pub mod scanner;

/// What a passing failure is put down to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blame {
    /// It is away or full, and every photo fails. The photo keeps all of its tries.
    Archive,
    /// The database was busy or away for a moment. The photo keeps all of its tries.
    Database,
    /// Perhaps the photo itself: one of its tries is over.
    Photo,
}
impl Blame {
    const fn costs_a_try(self) -> bool {
        matches!(self, Self::Photo)
    }
    /// An archive that was away is looked for before anything is tried again, so nothing waits
    /// on its own for that.
    const fn waits(self) -> bool {
        !matches!(self, Self::Archive)
    }
}

/// Which photo came of the task. From here on the lines about its caption have only the photo's
/// number, so this line joins them to the job.
fn say_kept(scope: &muselens_core::photos::media::MediaWorkScope, photo: i64) {
    tracing::info!(event="photo_kept",task_id=%scope.task_id,trace_id=%scope.job_id,photo,"The photo of the task is kept");
}
