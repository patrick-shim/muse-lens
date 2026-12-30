//! Whether the disks of the server and the archive still have room.
use super::{CHECK_OFTEN, Check};
use async_trait::async_trait;
use muselens_core::{
    Error, Result,
    contracts::web::{Problem, ProblemKind},
};
use muselens_media::storage::room;
use std::{path::PathBuf, time::Duration};
/// The disks of the host, or the one of the archive. Each has its own words.
pub(super) struct Disks {
    pub(super) kind: ProblemKind,
    pub(super) folders: Vec<PathBuf>,
}
pub(super) const GIGABYTE: u64 = 1_000_000_000;
#[async_trait]
impl Check for Disks {
    fn name(&self) -> &'static str {
        match self.kind {
            ProblemKind::ArchiveFull => "archive_full",
            _ => "server_disk_full",
        }
    }
    fn every(&self) -> Duration {
        CHECK_OFTEN
    }
    async fn find(&mut self) -> Result<Vec<Problem>> {
        let rooms = rooms(self.folders.clone()).await?;
        Ok(disk_problem(self.kind, rooms.into_iter())
            .into_iter()
            .collect())
    }
}
/// All and free bytes of the disk of each folder that is there.
pub(super) async fn rooms(folders: Vec<PathBuf>) -> Result<Vec<(u64, u64)>> {
    tokio::task::spawn_blocking(move || {
        let there = folders.iter().filter(|folder| folder.exists());
        there
            .filter_map(|folder| room(folder).transpose())
            .collect::<Result<Vec<_>>>()
    })
    .await
    .map_err(|_| Error::unavailable("The disks were not looked at."))?
}
/// The fullest one, once less than 10 GB is left, or a tenth of a small one.
pub(super) fn disk_problem(
    kind: ProblemKind,
    rooms: impl Iterator<Item = (u64, u64)>,
) -> Option<Problem> {
    let short = rooms.filter(|&(all, free)| free < (all / 10).min(10 * GIGABYTE));
    short.map(|(_, free)| free).min().map(|free| Problem {
        kind,
        username: None,
        count: free / GIGABYTE,
        at: None,
        files: Vec::new(),
        said: None,
    })
}
