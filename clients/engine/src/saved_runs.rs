//! Durable, descriptor-bound movement of complete Journal3 checkpoints.
use crate::{
    error::{Error, Kind, Result},
    journal::{State, StateLock, parse_state},
    platform::{Directory, FileStamp, PrivateDirectory, Stamp},
};
use std::{
    ffi::OsStr,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

/// Far more than anyone leaves unfinished. Ended work is not kept, see [`OwnedRuns::discard`].
pub const MAX_SAVED_RUNS: usize = 256;
const CURRENT: &str = "protocol-outbox.json";
const SAVED: &str = "saved-runs";
const ASIDE: &str = "retry-recovery";
const MAX_BYTES: u64 = 1_048_576;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    pub campaign_id: Uuid,
    pub job_id: Option<Uuid>,
}
impl Identity {
    pub fn matches(self, state: &State) -> bool {
        state.campaign.as_ref().is_some_and(|campaign| {
            campaign.campaign_id == self.campaign_id
                && campaign.job.as_ref().map(|job| job.job_id) == self.job_id
        })
    }
}

pub struct Snapshot {
    pub current: State,
    pub saved: Vec<State>,
}

/// Holding this object prevents another campaign owner from executing or moving
/// checkpoints. Read-only discovery never creates the lock, directory or journal.
pub struct OwnedRuns {
    _owner: Option<StateLock>,
    root: Directory,
    path: PathBuf,
}
impl OwnedRuns {
    pub fn acquire(path: &Path) -> Result<Self> {
        let root = Directory::open(path, false)?;
        root.private()?;
        let owner = StateLock::acquire(&path.join("campaign-run.lock"), true, Duration::ZERO)?;
        Ok(Self {
            _owner: Some(owner),
            root,
            path: path.to_owned(),
        })
    }
    pub fn read(path: &Path) -> Result<Self> {
        let root = Directory::open(path, false)?;
        root.private()?;
        let owner = if exists(&root, "campaign-run.lock")? {
            Some(StateLock::acquire(
                &path.join("campaign-run.lock"),
                false,
                Duration::ZERO,
            )?)
        } else {
            // Every executable campaign creates its global lock before any
            // checkpoint. Missing lock beside persisted work is unsafe.
            if exists(&root, CURRENT)? || exists(&root, SAVED)? {
                return Err(Error::new(Kind::SavedRunRefused));
            }
            None
        };
        Ok(Self {
            _owner: owner,
            root,
            path: path.to_owned(),
        })
    }
    /// See [`set_damaged_aside`]. Without an owner there is nothing yet.
    pub fn set_damaged_aside(&self) -> Result<usize> {
        match self._owner {
            Some(_) => set_damaged_aside(&self.path),
            None => Ok(0),
        }
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        let current = match self.current_file()? {
            Some(checkpoint) => checkpoint.state,
            None => State::default(),
        };
        let mut saved = Vec::new();
        if let Some(directory) = self.saved_directory(false)? {
            let mut names = directory.entries(MAX_SAVED_RUNS + 1)?;
            if names.len() > MAX_SAVED_RUNS {
                return Err(Error::new(Kind::SavedRunLimit));
            }
            names.sort();
            // The file manager of a computer leaves hidden files of its own.
            names.retain(|name| !hidden(name));
            for name in names {
                let id = filename_identity(&name)?;
                let checkpoint = Checkpoint::read(&directory, &name)?;
                if checkpoint
                    .state
                    .campaign
                    .as_ref()
                    .map(|campaign| campaign.campaign_id)
                    != Some(id)
                    || current
                        .campaign
                        .as_ref()
                        .is_some_and(|campaign| campaign.campaign_id == id)
                {
                    return Err(Error::new(Kind::SavedRunRefused));
                }
                saved.push(checkpoint.state);
            }
        }
        self.root.private()?;
        Ok(Snapshot { current, saved })
    }
    /// Puts the work of one profile aside, so that another one can be chosen at any moment. A
    /// request that a stop cut off goes with it: its record stays in the file, and is settled with
    /// the server when the work goes on, exactly as if it had never been moved. Nothing is asked
    /// or told here. A server that still counts the browser of this work as running lets the next
    /// work wait until that lease ends.
    ///
    /// `authorized` was read while the global owner remained held. Re-read and bind its
    /// bytes/inode before the no-clobber move.
    pub fn save(&self, expected: Identity, authorized: &State) -> Result<()> {
        self.save_with(expected, authorized, |_| Ok(()))
    }
    fn save_with(
        &self,
        expected: Identity,
        authorized: &State,
        fault: impl FnMut(MoveStage) -> Result<()>,
    ) -> Result<()> {
        let checkpoint = self.current_file()?.ok_or_else(refused)?;
        if !expected.matches(&checkpoint.state) || &checkpoint.state != authorized {
            return Err(refused());
        }
        let snapshot = self.snapshot()?;
        if snapshot.saved.len() >= MAX_SAVED_RUNS {
            return Err(Error::new(Kind::SavedRunLimit));
        }
        let destination = self.saved_directory(true)?.ok_or_else(refused)?;
        relocate(
            &self.root,
            OsStr::new(CURRENT),
            &destination,
            OsStr::new(&format!("{}.json", expected.campaign_id)),
            checkpoint,
            fault,
        )
    }
    pub fn restore(&self, expected: Identity, authorized: &State) -> Result<()> {
        self.restore_with(expected, authorized, |_| Ok(()))
    }
    fn restore_with(
        &self,
        expected: Identity,
        authorized: &State,
        fault: impl FnMut(MoveStage) -> Result<()>,
    ) -> Result<()> {
        let directory = self.saved_directory(false)?.ok_or_else(refused)?;
        let name = format!("{}.json", expected.campaign_id);
        let checkpoint = Checkpoint::read(&directory, OsStr::new(&name))?;
        if !expected.matches(&checkpoint.state) || &checkpoint.state != authorized {
            return Err(refused());
        }
        self.snapshot()?;
        // Only an empty or a finished checkpoint makes room. No unfinished campaign can be
        // overwritten.
        if let Some(current) = self.current_file()? {
            if !reclaimable(&current.state) {
                return Err(refused());
            }
            current.verify(&self.root, OsStr::new(CURRENT))?;
            self.root.remove_file(OsStr::new(CURRENT), &current.file)?;
            self.root.private()?;
        }
        relocate(
            &directory,
            OsStr::new(&name),
            &self.root,
            OsStr::new(CURRENT),
            checkpoint,
            fault,
        )
    }
    /// Forgets work that never goes on. The caller read that from the server for exactly this
    /// state.
    pub fn discard(&self, ended: &State) -> Result<()> {
        let id = ended
            .campaign
            .as_ref()
            .map(|campaign| campaign.campaign_id)
            .ok_or_else(refused)?;
        let remove = |directory: &Directory, name: &OsStr| -> Result<bool> {
            if !directory.exists(name)? {
                return Ok(false);
            }
            let checkpoint = Checkpoint::read(directory, name)?;
            if &checkpoint.state != ended {
                return Ok(false);
            }
            checkpoint.verify(directory, name)?;
            directory.remove_file(name, &checkpoint.file)?;
            Ok(true)
        };
        if remove(&self.root, OsStr::new(CURRENT))? {
            return Ok(());
        }
        match self.saved_directory(false)? {
            Some(saved) if remove(&saved, OsStr::new(&format!("{id}.json")))? => Ok(()),
            _ => Err(refused()),
        }
    }
    fn current_file(&self) -> Result<Option<Checkpoint>> {
        if exists(&self.root, CURRENT)? {
            Ok(Some(Checkpoint::read(&self.root, OsStr::new(CURRENT))?))
        } else {
            Ok(None)
        }
    }
    fn saved_directory(&self, create: bool) -> Result<Option<Directory>> {
        if !exists(&self.root, SAVED)? && !create {
            return Ok(None);
        }
        let directory = Directory::open(&self.path.join(SAVED), create)?;
        directory.private()?;
        if create {
            self.root.sync()?;
        }
        self.root.private()?;
        Ok(Some(directory))
    }
}
/// A power cut can leave a file that is empty or cut off. Nobody can go on with it, and it would
/// stop every other run too, so it is kept in a folder beside them. The server still knows the
/// work and gives it out again. Whatever can be read, also of a newer version, stays where it is.
/// The caller holds the lock of the runs. Says how many files were set aside.
pub fn set_damaged_aside(path: &Path) -> Result<usize> {
    let root = Directory::open(path, false)?;
    root.private()?;
    let mut damaged = Vec::new();
    if exists(&root, CURRENT)?
        && let Some(file) = cut_off(&root, OsStr::new(CURRENT))?
    {
        damaged.push((Directory::open(path, false)?, CURRENT.into(), file));
    }
    if exists(&root, SAVED)? {
        let saved = path.join(SAVED);
        for name in Directory::open(&saved, false)?.entries(MAX_SAVED_RUNS + 1)? {
            let directory = Directory::open(&saved, false)?;
            if filename_identity(&name).is_ok()
                && let Some(file) = cut_off(&directory, &name)?
            {
                damaged.push((directory, name, file));
            }
        }
    }
    if damaged.is_empty() {
        return Ok(0);
    }
    let aside = Directory::open(&path.join(ASIDE), true)?;
    aside.private()?;
    root.sync()?;
    for (directory, name, file) in &damaged {
        let kept = format!("damaged-{}.json", Uuid::new_v4());
        directory.rename_file(name, file, &aside, OsStr::new(&kept), false)?;
        aside.sync()?;
        directory.sync()?;
    }
    Ok(damaged.len())
}
/// The file, if what it holds is not even JSON.
fn cut_off(directory: &Directory, name: &OsStr) -> Result<Option<File>> {
    let mut file = directory.open_file(name, false, true)?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(crate::error::filesystem)?;
    let whole = bytes.len() as u64 > MAX_BYTES
        || serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).is_ok();
    Ok((!whole).then_some(file))
}
/// The runs that are kept for later in the folder of the work, by the names of their files.
pub fn kept_campaigns(path: &Path) -> Result<Vec<Uuid>> {
    let root = Directory::open(path, false)?;
    if !exists(&root, SAVED)? {
        return Ok(Vec::new());
    }
    Directory::open(&path.join(SAVED), false)?
        .entries(MAX_SAVED_RUNS + 1)?
        .iter()
        .filter(|name| !hidden(name))
        .map(|name| filename_identity(name))
        .collect()
}
fn hidden(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b".")
}
fn refused() -> Error {
    Error::new(Kind::SavedRunRefused)
}
fn exists(directory: &Directory, name: &str) -> Result<bool> {
    directory.exists(OsStr::new(name))
}
fn filename_identity(name: &OsStr) -> Result<Uuid> {
    let name = name.to_str().ok_or_else(refused)?;
    let raw = name.strip_suffix(".json").ok_or_else(refused)?;
    let id = Uuid::parse_str(raw).map_err(|_| refused())?;
    if id.is_nil() || id.to_string() != raw {
        return Err(refused());
    }
    Ok(id)
}
pub fn reclaimable(state: &State) -> bool {
    state
        .campaign
        .as_ref()
        .is_none_or(|campaign| campaign.exhausted && campaign.job.is_none())
}
struct Checkpoint {
    file: File,
    bytes: Vec<u8>,
    state: State,
}
impl Checkpoint {
    fn read(directory: &Directory, name: &OsStr) -> Result<Self> {
        let mut file = directory.open_file(name, false, true)?;
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(crate::error::filesystem)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(refused());
        }
        let state = parse_state(&bytes)?;
        let result = Self { file, bytes, state };
        result.verify(directory, name)?;
        Ok(result)
    }
    fn verify(&self, directory: &Directory, name: &OsStr) -> Result<()> {
        directory.private()?;
        if !directory.binds(name, &self.file, true)?
            || FileStamp::of(&self.file)?.length() != self.bytes.len() as u64
        {
            return Err(refused());
        }
        let mut file = &self.file;
        file.seek(SeekFrom::Start(0))
            .map_err(crate::error::filesystem)?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(crate::error::filesystem)?;
        if bytes != self.bytes {
            return Err(refused());
        }
        directory.private()
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MoveStage {
    BeforeRename,
    AfterRename,
    AfterDestinationSync,
}
fn relocate(
    source: &Directory,
    source_name: &OsStr,
    destination: &Directory,
    destination_name: &OsStr,
    checkpoint: Checkpoint,
    mut fault: impl FnMut(MoveStage) -> Result<()>,
) -> Result<()> {
    checkpoint.verify(source, source_name)?;
    destination.private()?;
    checkpoint
        .file
        .sync_all()
        .map_err(crate::error::filesystem)?;
    fault(MoveStage::BeforeRename)?;
    checkpoint.verify(source, source_name)?;
    destination.private()?;
    source.rename_file(
        source_name,
        &checkpoint.file,
        destination,
        destination_name,
        false,
    )?;
    fault(MoveStage::AfterRename)?;
    checkpoint.verify(destination, destination_name)?;
    if source.exists(source_name)? {
        return Err(refused());
    }
    destination.sync()?;
    fault(MoveStage::AfterDestinationSync)?;
    source.sync()?;
    checkpoint.verify(destination, destination_name)?;
    source.private()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{
        bootstrap,
        journal::{ActiveJob, Campaign},
    };
    use std::os::unix::fs::MetadataExt;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    fn directory() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        root
    }
    fn state(job: bool) -> State {
        State {
            version: 3,
            records: vec![],
            campaign: Some(Campaign {
                campaign_id: Uuid::new_v4(),
                profile_username: Some("fixture_profile".into()),
                exhausted: false,
                processing_model_manifest: "a".repeat(64),
                processing_upgrade: None,
                job: job.then(|| ActiveJob {
                    job_id: Uuid::new_v4(),
                    run_id: Uuid::new_v4(),
                    lease_expires_at: "2026-01-01T00:00:00.000000Z".into(),
                    resolution_intent: None,
                }),
            }),
        }
    }
    fn identity(state: &State) -> Identity {
        let campaign = state.campaign.as_ref().unwrap();
        Identity {
            campaign_id: campaign.campaign_id,
            job_id: campaign.job.as_ref().map(|job| job.job_id),
        }
    }
    fn seed(root: &Path, state: &State) -> Vec<u8> {
        let bytes = serde_json::to_vec_pretty(state).unwrap();
        bootstrap::atomic_private(&root.join(CURRENT), &bytes, true).unwrap();
        bytes
    }
    #[test]
    fn complete_checkpoint_moves_exact_bytes_and_inode_and_restores_without_execution() {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        let first = state(true);
        let expected = identity(&first);
        let bytes = seed(&path, &first);
        let original = fs::metadata(path.join(CURRENT)).unwrap();
        owner.save(expected, &first).unwrap();
        assert!(!path.join(CURRENT).exists());
        let saved = path
            .join(SAVED)
            .join(format!("{}.json", expected.campaign_id));
        let moved = fs::metadata(&saved).unwrap();
        assert_eq!((moved.dev(), moved.ino()), (original.dev(), original.ino()));
        assert_eq!(fs::read(&saved).unwrap(), bytes);
        let snapshot = owner.snapshot().unwrap();
        assert!(snapshot.current.campaign.is_none());
        assert_eq!(snapshot.saved.len(), 1);
        owner.restore(expected, &snapshot.saved[0]).unwrap();
        assert!(!saved.exists());
        assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
        assert_eq!(
            fs::metadata(path.join(CURRENT)).unwrap().ino(),
            original.ino()
        );
        assert!(owner.snapshot().unwrap().saved.is_empty());
    }
    #[test]
    fn only_the_exact_work_is_forgotten() {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        let first = state(true);
        seed(&path, &first);
        owner.save(identity(&first), &first).unwrap();
        let second = state(true);
        let kept = seed(&path, &second);
        assert!(owner.discard(&state(true)).is_err());
        owner.discard(&first).unwrap();
        assert!(owner.discard(&first).is_err());
        assert_eq!(owner.snapshot().unwrap().saved.len(), 0);
        assert_eq!(fs::read(path.join(CURRENT)).unwrap(), kept);
        owner.discard(&second).unwrap();
        assert!(!path.join(CURRENT).exists());
        assert!(owner.discard(&State::default()).is_err());
    }
    #[test]
    fn another_profile_can_be_current_but_restore_cannot_overwrite_it() {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        let first = state(true);
        let expected = identity(&first);
        let bytes = seed(&path, &first);
        owner.save(expected, &first).unwrap();
        let mut second = state(false);
        second.campaign.as_mut().unwrap().profile_username = Some("another_profile".into());
        let second_bytes = seed(&path, &second);
        assert!(owner.restore(expected, &first).is_err());
        assert_eq!(fs::read(path.join(CURRENT)).unwrap(), second_bytes);
        assert_eq!(owner.snapshot().unwrap().saved.len(), 1);
        seed(&path, &State::default());
        owner.restore(expected, &first).unwrap();
        assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
    }
    #[test]
    fn a_stale_identity_never_moves_current_work() {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        let original = state(true);
        let expected = identity(&original);
        let bytes = seed(&path, &original);
        for stale in [
            Identity {
                campaign_id: Uuid::new_v4(),
                ..expected
            },
            Identity {
                job_id: None,
                ..expected
            },
            Identity {
                job_id: Some(Uuid::new_v4()),
                ..expected
            },
        ] {
            assert!(owner.save(stale, &original).is_err());
            assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
        }
    }
    #[test]
    fn run_lock_refuses_a_competing_owner_and_read_only_catalog_does_not_create_files() {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let empty = OwnedRuns::read(&path).unwrap().snapshot().unwrap();
        assert!(empty.current.campaign.is_none() && empty.saved.is_empty());
        assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
        let owner = OwnedRuns::acquire(&path).unwrap();
        assert!(matches!(OwnedRuns::acquire(&path),Err(error) if error.kind==Kind::Busy));
        assert!(matches!(OwnedRuns::read(&path),Err(error) if error.kind==Kind::Busy));
        drop(owner);
        OwnedRuns::read(&path).unwrap();
    }
    #[test]
    fn crash_boundaries_retain_one_exact_recoverable_checkpoint() {
        for failure in [
            MoveStage::BeforeRename,
            MoveStage::AfterRename,
            MoveStage::AfterDestinationSync,
        ] {
            let fixture = directory();
            let path = fixture.path().canonicalize().unwrap();
            let owner = OwnedRuns::acquire(&path).unwrap();
            let first = state(true);
            let expected = identity(&first);
            let bytes = seed(&path, &first);
            assert!(
                owner
                    .save_with(expected, &first, |stage| if stage == failure {
                        Err(Error::new(Kind::Stopped))
                    } else {
                        Ok(())
                    })
                    .is_err()
            );
            drop(owner);
            let owner = OwnedRuns::read(&path).unwrap();
            let snapshot = owner.snapshot().unwrap();
            if failure == MoveStage::BeforeRename {
                assert_eq!(
                    snapshot.current.campaign.as_ref().unwrap().campaign_id,
                    expected.campaign_id
                );
                assert!(snapshot.saved.is_empty());
                assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
            } else {
                assert!(snapshot.current.campaign.is_none());
                assert_eq!(snapshot.saved.len(), 1);
                let saved = path
                    .join(SAVED)
                    .join(format!("{}.json", expected.campaign_id));
                assert_eq!(fs::read(saved).unwrap(), bytes);
                assert!(owner.save(expected, &first).is_err());
                owner.restore(expected, &snapshot.saved[0]).unwrap();
                assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
            }
        }
    }
    #[test]
    fn source_substitution_and_destination_collision_never_overwrite_other_files() {
        for substitute in [false, true] {
            let fixture = directory();
            let path = fixture.path().canonicalize().unwrap();
            let owner = OwnedRuns::acquire(&path).unwrap();
            let first = state(true);
            let expected = identity(&first);
            let bytes = seed(&path, &first);
            let destination = path
                .join(SAVED)
                .join(format!("{}.json", expected.campaign_id));
            let result = owner.save_with(expected, &first, |stage| {
                if stage == MoveStage::BeforeRename {
                    if substitute {
                        fs::rename(path.join(CURRENT), path.join("held-original")).unwrap();
                        bootstrap::atomic_private(&path.join(CURRENT), b"replacement", false)
                            .unwrap();
                    } else {
                        bootstrap::atomic_private(&destination, b"collision", false).unwrap();
                    }
                }
                Ok(())
            });
            assert!(result.is_err());
            if substitute {
                assert_eq!(fs::read(path.join("held-original")).unwrap(), bytes);
                assert_eq!(fs::read(path.join(CURRENT)).unwrap(), b"replacement");
            } else {
                assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
                assert_eq!(fs::read(destination).unwrap(), b"collision");
            }
        }
    }
    #[test]
    fn unsafe_names_links_modes_duplicates_and_capacity_fail_closed() {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        let first = state(true);
        let expected = identity(&first);
        let bytes = seed(&path, &first);
        let outside = directory();
        symlink(outside.path(), path.join(SAVED)).unwrap();
        assert!(owner.save(expected, &first).is_err());
        fs::remove_file(path.join(SAVED)).unwrap();
        fs::hard_link(path.join(CURRENT), path.join("other-link")).unwrap();
        assert!(owner.save(expected, &first).is_err());
        fs::remove_file(path.join("other-link")).unwrap();
        fs::set_permissions(path.join(CURRENT), fs::Permissions::from_mode(0o644)).unwrap();
        assert!(owner.save(expected, &first).is_err());
        fs::set_permissions(path.join(CURRENT), fs::Permissions::from_mode(0o600)).unwrap();
        let directory = owner.saved_directory(true).unwrap().unwrap();
        drop(directory);
        bootstrap::atomic_private(&path.join(SAVED).join("foreign.json"), b"foreign", false)
            .unwrap();
        assert!(owner.snapshot().is_err());
        fs::remove_file(path.join(SAVED).join("foreign.json")).unwrap();
        bootstrap::atomic_private(
            &path
                .join(SAVED)
                .join(format!("{}.json", expected.campaign_id)),
            &bytes,
            false,
        )
        .unwrap();
        assert!(owner.snapshot().is_err());
        fs::remove_file(
            path.join(SAVED)
                .join(format!("{}.json", expected.campaign_id)),
        )
        .unwrap();
        for _ in 0..MAX_SAVED_RUNS {
            let saved = state(false);
            let name = format!("{}.json", identity(&saved).campaign_id);
            bootstrap::atomic_private(
                &path.join(SAVED).join(name),
                &serde_json::to_vec(&saved).unwrap(),
                false,
            )
            .unwrap();
        }
        assert_eq!(owner.snapshot().unwrap().saved.len(), MAX_SAVED_RUNS);
        assert!(
            matches!(owner.save(expected,&first),Err(error) if error.kind==Kind::SavedRunLimit)
        );
        assert_eq!(fs::read(path.join(CURRENT)).unwrap(), bytes);
    }
    #[test]
    fn a_file_that_was_cut_off_stops_nothing_and_whatever_can_be_read_stays() {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        assert_eq!(owner.set_damaged_aside().unwrap(), 0);
        let (good, cut) = (state(true), state(true));
        for run in [&good, &cut] {
            seed(&path, run);
            owner.save(identity(run), run).unwrap();
        }
        let saved = |run| {
            let name = format!("{}.json", identity(run).campaign_id);
            path.join(SAVED).join(name)
        };
        let bytes = fs::read(saved(&cut)).unwrap();
        bootstrap::atomic_private(&saved(&cut), &bytes[..bytes.len() / 2], true).unwrap();
        bootstrap::atomic_private(&path.join(SAVED).join(".DS_Store"), b"finder", false).unwrap();
        for damage in [&b""[..], &[0; 300], b"{\"version\":3,"] {
            bootstrap::atomic_private(&path.join(CURRENT), damage, true).unwrap();
            assert!(owner.snapshot().is_err());
            assert!(owner.set_damaged_aside().unwrap() > 0);
            let snapshot = owner.snapshot().unwrap();
            assert!(snapshot.current.campaign.is_none());
            assert!(snapshot.saved == [good.clone()]);
        }
        // Three times the current one, and one that was saved.
        assert_eq!(fs::read_dir(path.join(ASIDE)).unwrap().count(), 4);
        let newer = br#"{"version":4,"campaign":null,"records":[],"more":1}"#;
        bootstrap::atomic_private(&path.join(CURRENT), newer, true).unwrap();
        assert_eq!(owner.set_damaged_aside().unwrap(), 0);
        assert!(owner.snapshot().is_err());
        assert_eq!(fs::read(path.join(CURRENT)).unwrap(), newer);
    }
    #[test]
    fn restoring_after_empty_current_reclamation_failure_keeps_saved_checkpoint() {
        let fixture = directory();
        let path = fixture.path().canonicalize().unwrap();
        let owner = OwnedRuns::acquire(&path).unwrap();
        let first = state(false);
        let expected = identity(&first);
        seed(&path, &first);
        owner.save(expected, &first).unwrap();
        seed(&path, &State::default());
        assert!(
            owner
                .restore_with(expected, &first, |stage| {
                    if stage == MoveStage::BeforeRename {
                        Err(Error::new(Kind::Stopped))
                    } else {
                        Ok(())
                    }
                })
                .is_err()
        );
        let snapshot = owner.snapshot().unwrap();
        assert!(snapshot.current.campaign.is_none());
        assert_eq!(snapshot.saved.len(), 1);
        owner.restore(expected, &snapshot.saved[0]).unwrap();
    }
}
