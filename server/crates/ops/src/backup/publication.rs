//! Puts a whole set in its place, or none of it.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PublicationPhase {
    Dump,
    Checksum,
    Manifest,
}
pub(super) struct PublishedBackupSet<'a> {
    pub(super) directory: &'a Directory,
    pub(super) path: PathBuf,
    pub(super) members: Vec<PublishedFile>,
}
impl PublishedBackupSet<'_> {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn rollback(self) -> Result<()> {
        let mut failed = false;
        for member in self.members.into_iter().rev() {
            if member.remove(self.directory).is_err() {
                failed = true;
            }
        }
        if failed {
            Err(Error::unavailable(
                "The incomplete backup set could not be rolled back completely.",
            ))
        } else {
            Ok(())
        }
    }
}
pub(super) fn abort_publication<T>(published: PublishedBackupSet<'_>, cause: Error) -> Result<T> {
    match published.rollback() {
        Ok(()) => Err(cause),
        Err(cleanup) => Err(cleanup),
    }
}
pub(super) fn publish_backup_set<'a>(
    directory: &'a Directory,
    pending: PendingFile,
    name: &str,
    digest: &str,
    manifest: &BackupManifest,
    mut after_phase: impl FnMut(PublicationPhase) -> Result<()>,
) -> Result<PublishedBackupSet<'a>> {
    let mut published = PublishedBackupSet {
        directory,
        path: directory.path().join(name),
        members: Vec::with_capacity(3),
    };
    let result = (|| {
        published.members.push(pending.publish_tracked(name)?);
        after_phase(PublicationPhase::Dump)?;

        published.members.push(directory.publish_tracked(
            &format!("{name}.sha256"),
            format!("{digest}  {name}\n").as_bytes(),
        )?);
        after_phase(PublicationPhase::Checksum)?;

        // The manifest is the completion marker and is deliberately published last.
        published.members.push(directory.publish_tracked(
            &format!("{name}.manifest.json"),
            &manifest_payload(manifest)?,
        )?);
        after_phase(PublicationPhase::Manifest)
    })();
    match result {
        Ok(()) => Ok(published),
        Err(error) => abort_publication(published, error),
    }
}
