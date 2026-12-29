//! Moving photos beside the other work.
use super::*;

/// How long an open change of a file name waits at most while photos keep arriving.
const MOVE_AT_LEAST: Duration = Duration::from_secs(30);
/// The archive writer of this worker for changes of names. Its errors never stop the
/// worker: the intent stays open and is continued.
pub(super) struct Moves {
    pub(super) files: FilesystemArchive,
    wishes: Option<ArchiveMoves>,
    pub(super) mover: Option<Arc<Mover<FilesystemArchive, DatabaseJournal>>>,
    pub(super) retry: Backoff,
    not_before: Instant,
    pub(super) overdue: Instant,
}
impl Moves {
    pub(super) fn new(files: FilesystemArchive) -> Self {
        let now = Instant::now();
        Self {
            files,
            wishes: None,
            mover: None,
            retry: writer_retry(),
            not_before: now,
            overdue: now,
        }
    }
    pub(super) fn start(&mut self, pool: &PgPool, worker: Uuid) {
        let wishes = ArchiveMoves::new(pool.clone());
        let journal = DatabaseJournal::new(wishes.clone(), worker);
        self.wishes = Some(wishes);
        self.mover = Some(Arc::new(Mover::new(self.files.clone(), journal)));
    }
    pub(super) async fn ask_again(&self) -> Result<usize> {
        match &self.wishes {
            Some(wishes) => wishes.ask_again().await,
            None => Ok(0),
        }
    }
    /// True when it worked on an intent.
    pub(super) async fn run(&mut self) -> bool {
        let Some(mover) = self
            .mover
            .clone()
            .filter(|_| Instant::now() >= self.not_before)
        else {
            return false;
        };
        let result = mover.run().await;
        let now = Instant::now();
        self.overdue = now + MOVE_AT_LEAST;
        match result {
            Ok(outcome) => {
                self.retry.reset();
                match outcome {
                    Outcome::Idle => return false,
                    Outcome::Done(id) => {
                        tracing::info!(event="file_renamed",task_id=%id,stage="archive_move","The file has its new name");
                    }
                    Outcome::Deleted(id) => {
                        tracing::info!(event="file_deleted_for_good",task_id=%id,stage="archive_move","The owner deleted the file out of the trash");
                    }
                    Outcome::Stopped(id, problem) => {
                        tracing::warn!(event="file_not_renamed",task_id=%id,error_type=problem.code(),stage="archive_move","The file keeps its name");
                    }
                    Outcome::Lost(id) => {
                        tracing::warn!(event="lease_lost",task_id=%id,stage="archive_move","Another program continues this change");
                    }
                }
                true
            }
            Err(error) => {
                let delay = self.retry.next_delay();
                self.not_before = now + delay;
                tracing::warn!(event="rename_later",error_type=%error.code,stage="archive_move",retry_delay_seconds=delay.as_secs(),"The change of a file name is continued later");
                false
            }
        }
    }
}
