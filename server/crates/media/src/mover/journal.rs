//! The intents of the archive writer in the eighteen tables.
use super::{Closed, Expected, FilePath, LEASE, Lease, MoveJournal, Order, Source};
use muselens_core::{Error, Result};
use muselens_postgres::archive::moves::{
    ArchiveMoves, ArchivePath, ClaimedMove, MoveReason, MoveSource, PhotoBytes,
};
use std::time::Duration;
use uuid::Uuid;

impl From<ArchivePath> for FilePath {
    fn from(path: ArchivePath) -> Self {
        Self {
            folder: path.folder,
            name: path.name,
        }
    }
}
fn stored(path: &FilePath) -> ArchivePath {
    ArchivePath {
        folder: path.folder.clone(),
        name: path.name.clone(),
    }
}
fn expected(bytes: PhotoBytes) -> Result<Expected> {
    Ok(Expected {
        byte_size: u64::try_from(bytes.byte_size)
            .map_err(|_| Error::conflict("The stored photo size is invalid."))?,
        sha256: bytes.sha256,
        sha512: bytes.sha512,
        blake3: bytes.blake3,
    })
}
/// The writer of one program, registered as `worker` in `library.clients`.
#[derive(Clone)]
pub struct DatabaseJournal {
    moves: ArchiveMoves,
    worker: Uuid,
}
impl DatabaseJournal {
    pub fn new(moves: ArchiveMoves, worker: Uuid) -> Self {
        Self { moves, worker }
    }
}
impl MoveJournal for DatabaseJournal {
    type Claim = ClaimedMove;

    async fn claim(&self) -> Result<Option<Order<ClaimedMove>>> {
        let Some(claim) = self.moves.claim(self.worker, LEASE).await? else {
            return Ok(None);
        };
        Ok(Some(Order {
            id: claim.id,
            fence: claim.fence,
            place: claim.place,
            archive: claim.archive,
            root: claim.root.clone(),
            needs_other_copy: claim.reason == MoveReason::Trash && !claim.also_the_last_copy,
            for_good: claim.reason == MoveReason::Delete,
            from: claim.from.clone().into(),
            to: claim.to.clone().into(),
            expected: expected(claim.bytes.clone())?,
            step: claim.step.clone(),
            claim,
        }))
    }
    async fn step(&self, claim: &ClaimedMove, step: &str, lease: Lease) -> Result<bool> {
        let lease = match lease {
            Lease::Keep => LEASE,
            Lease::End => Duration::ZERO,
        };
        self.moves.step(claim, step, lease).await
    }
    async fn close(
        &self,
        claim: &ClaimedMove,
        problem: Option<&str>,
        at: Option<&FilePath>,
    ) -> Result<bool> {
        let at = at.map(stored);
        match (problem, &at) {
            (Some(problem), at) => self.moves.stop(claim, problem, at.as_ref()).await,
            (None, Some(at)) => self.moves.finish(claim, at).await,
            (None, None) => Err(Error::internal("A finished move has a target.")),
        }
    }
    async fn name_taken(&self, root: &str, at: &FilePath, place: Option<i64>) -> Result<bool> {
        self.moves.name_taken(root, &stored(at), place).await
    }
    async fn other_copies(&self, claim: &ClaimedMove) -> Result<Vec<FilePath>> {
        let paths = self.moves.other_copies(claim).await?;
        Ok(paths.into_iter().map(Into::into).collect())
    }
    async fn source(&self, id: Uuid) -> Result<Source> {
        Ok(match self.moves.source(id).await? {
            MoveSource::Busy => Source::Busy,
            MoveSource::Unknown => Source::Unknown,
            MoveSource::Closed(closed) => Source::Closed(Box::new(Closed {
                root: closed.root,
                place: closed.place,
                from: closed.from.into(),
                now: closed.now.map(Into::into),
                expected: expected(closed.bytes)?,
            })),
        })
    }
}
