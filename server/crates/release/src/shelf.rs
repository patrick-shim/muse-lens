//! The folder through which the updater on the host and the server in its container meet.
//!
//! `shared/` is written by the updater and only read by the server: what it may show and
//! the packages it may hand to apps. `answers/` is written by the server: which build the
//! owner agreed to. An answer can only point at a release that the updater has already
//! verified, so the server can start nothing else.
use crate::{MANIFEST_FILE, Manifest, Package, Result, SIGNATURE_FILE};
use muselens_core::contracts::{
    Timestamp,
    updates::{OfferedUpdate, UpdateStatus},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

const STATUS: &str = "status.json";
const AGREED: &str = "agreed";
const BACKED_UP: &str = "backed-up";
/// The time of the newest backup that is not locked.
const OPEN: &str = "backed-up-open";
const COPIED: &str = "backup-copied";
const REHEARSED: &str = "backup-rehearsed.json";

/// What is known of restoring the newest backup for a trial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rehearsal {
    /// When it was tried for the first time.
    pub since: Timestamp,
    /// When it worked the last time.
    pub proven: Option<Timestamp>,
    /// When a backup could not be restored. Nothing once a later one could.
    pub failed: Option<Timestamp>,
}

#[derive(Debug, Clone)]
pub struct Shelf {
    shared: PathBuf,
    answers: PathBuf,
}

impl Shelf {
    pub fn new(root: &Path) -> Self {
        Self {
            shared: root.join("shared"),
            answers: root.join("answers"),
        }
    }

    // What the server reads.

    /// Nothing when no updater was ever set up here, or when its note cannot be read.
    pub fn status(&self) -> Option<UpdateStatus> {
        serde_json::from_str(&read(&self.shared.join(STATUS), 64 * 1024)?).ok()
    }
    /// The release that apps may have now.
    pub fn offered(&self) -> Option<OfferedUpdate> {
        let build = self.status()?.apps?;
        let folder = self.apps(build);
        Some(OfferedUpdate {
            build,
            manifest: read(
                &folder.join(MANIFEST_FILE),
                crate::manifest::MANIFEST_BYTES as usize,
            )?,
            signature: read(&folder.join(SIGNATURE_FILE), 256)?,
        })
    }
    /// What the apps may have now.
    pub fn offers(&self) -> Option<Manifest> {
        let offered = self.offered()?;
        let manifest: Manifest = serde_json::from_str(&offered.manifest).ok()?;
        (manifest.build == offered.build).then_some(manifest)
    }
    /// A package of the offered release. The updater checked its bytes when it put them
    /// here, and the app checks them again.
    pub fn package(&self, build: i64, file: &str) -> Option<(File, u64)> {
        let manifest = self.offers().filter(|offers| offers.build == build)?;
        // Only a name from the manifest reaches the file system.
        let package = manifest.app_packages().find(|known| known.file == file)?;
        let file = File::open(self.apps(build).join(&package.file)).ok()?;
        let size = file.metadata().ok()?.len();
        (size == package.bytes).then_some((file, size))
    }
    /// Whether the program on the host tells of its backups. One from before that leaves nothing,
    /// so nobody can say that its backup is late. The time is that of its last word.
    pub fn tells_backups(&self) -> Option<SystemTime> {
        fs::metadata(self.shared.join(BACKED_UP))
            .and_then(|note| note.modified())
            .ok()
    }
    /// When the newest backup of the database was found whole. Nothing before the first one
    /// that was noted.
    pub fn backed_up(&self) -> Option<Timestamp> {
        Timestamp::parse(read(&self.shared.join(BACKED_UP), 64)?.trim()).ok()
    }
    /// Whether the newest backup lies there without a lock. A program on the host from before the
    /// locks says nothing of it, and nor does this.
    pub fn backup_is_open(&self) -> bool {
        let open = read(&self.shared.join(OPEN), 64);
        let open = open.and_then(|at| Timestamp::parse(at.trim()).ok());
        open.is_some() && open == self.backed_up()
    }
    /// Since when backups are to be copied to a second place. Nothing without such a place.
    pub fn tells_copies(&self) -> Option<SystemTime> {
        fs::metadata(self.shared.join(COPIED))
            .and_then(|note| note.modified())
            .ok()
    }
    /// The time of the newest backup that has a copy there.
    pub fn copied(&self) -> Option<Timestamp> {
        Timestamp::parse(read(&self.shared.join(COPIED), 64)?.trim()).ok()
    }
    /// Nothing before the first trial, and with a program on the host that does not try.
    pub fn rehearsed(&self) -> Option<Rehearsal> {
        serde_json::from_str(&read(&self.shared.join(REHEARSED), 1024)?).ok()
    }
    pub fn agree(&self, build: i64) -> Result<()> {
        replace(&self.answers, AGREED, build.to_string().as_bytes())
    }

    // What the updater does.

    pub fn prepare(&self) -> Result<()> {
        fs::create_dir_all(self.shared.join("apps"))?;
        // Empty until the first backup is noted.
        if self.tells_backups().is_none() {
            replace(&self.shared, BACKED_UP, b"")?;
        }
        Ok(fs::create_dir_all(&self.answers)?)
    }
    pub fn tell(&self, status: &UpdateStatus) -> Result<()> {
        let text = serde_json::to_vec(status).map_err(std::io::Error::from)?;
        replace(&self.shared, STATUS, &text)
    }
    pub fn note_backup(&self, at: &Timestamp, locked: bool) -> Result<()> {
        if !locked {
            replace(&self.shared, OPEN, at.to_string().as_bytes())?;
        }
        replace(&self.shared, BACKED_UP, at.to_string().as_bytes())
    }
    /// Whether there is a second place. The first copy is waited for from the first yes on.
    pub fn expect_copies(&self, wanted: bool) -> Result<()> {
        match (wanted, self.tells_copies()) {
            (true, None) => replace(&self.shared, COPIED, b""),
            (false, Some(_)) => Ok(fs::remove_file(self.shared.join(COPIED))?),
            _ => Ok(()),
        }
    }
    pub fn note_copy(&self, at: &Timestamp) -> Result<()> {
        replace(&self.shared, COPIED, at.to_string().as_bytes())
    }
    /// How a trial ended. With neither, it could not be tried.
    pub fn note_rehearsal(&self, now: &Timestamp, proven: bool, failed: bool) -> Result<()> {
        let mut known = self.rehearsed().unwrap_or_else(|| Rehearsal {
            since: now.clone(),
            proven: None,
            failed: None,
        });
        if proven {
            known.proven = Some(now.clone());
            known.failed = None;
        } else if failed {
            known.failed = Some(now.clone());
        }
        let text = serde_json::to_vec(&known).map_err(std::io::Error::from)?;
        replace(&self.shared, REHEARSED, &text)
    }
    pub fn agreed(&self) -> Option<i64> {
        read(&self.answers.join(AGREED), 32)?.trim().parse().ok()
    }
    pub fn forget_answers(&self) {
        let _ = fs::remove_file(self.answers.join(AGREED));
    }
    /// Put verified packages where apps can get them. `from` holds the release files.
    pub fn stock(&self, manifest: &Manifest, from: &Path) -> Result<()> {
        let folder = self.apps(manifest.build);
        let partial = folder.with_extension("partial");
        let _ = fs::remove_dir_all(&partial);
        fs::create_dir_all(&partial)?;
        let names = [MANIFEST_FILE, SIGNATURE_FILE]
            .into_iter()
            .chain(manifest.app_packages().map(|package| package.file.as_str()));
        for name in names {
            let (source, target) = (from.join(name), partial.join(name));
            if fs::hard_link(&source, &target).is_err() {
                fs::copy(&source, &target)?;
            }
        }
        for package in manifest.app_packages() {
            Package::verify(package, &partial.join(&package.file))?;
        }
        let _ = fs::remove_dir_all(&folder);
        Ok(fs::rename(partial, folder)?)
    }
    /// Remove the packages of every other build.
    pub fn keep_only(&self, builds: &[i64]) {
        let Ok(entries) = fs::read_dir(self.shared.join("apps")) else {
            return;
        };
        for entry in entries.flatten() {
            let build = entry.file_name().to_string_lossy().parse::<i64>().ok();
            if build.is_some_and(|build| !builds.contains(&build)) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    fn apps(&self, build: i64) -> PathBuf {
        self.shared.join("apps").join(build.to_string())
    }
}

/// A small text file, or nothing when it is missing, larger or not text.
fn read(path: &Path, most: usize) -> Option<String> {
    let mut text = String::new();
    let file = File::open(path).ok()?;
    file.take(most as u64 + 1).read_to_string(&mut text).ok()?;
    (text.len() <= most).then_some(text)
}

/// Readers see the old file or the new one, never a part.
pub fn replace(folder: &Path, name: &str, content: &[u8]) -> Result<()> {
    let partial = folder.join(format!(".{name}.partial"));
    match fs::remove_file(&partial) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    let mut file = File::create_new(&partial)?;
    file.write_all(content)?;
    file.sync_all()?;
    Ok(fs::rename(partial, folder.join(name))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Target, manifest::tests::sample};
    use muselens_core::contracts::updates::UpdateState;

    fn status(apps: Option<i64>) -> UpdateStatus {
        serde_json::from_value(serde_json::json!({
            "seen_at":"2026-12-27T00:00:00Z","state":UpdateState::UpToDate,"apps":apps
        }))
        .unwrap()
    }

    #[test]
    fn apps_get_only_the_stocked_release_and_only_its_files() {
        let folder = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(folder.path());
        assert!(shelf.status().is_none() && shelf.offered().is_none());
        shelf.prepare().unwrap();

        let inbox = folder.path().join("inbox");
        fs::create_dir(&inbox).unwrap();
        fs::write(inbox.join("MuseLens.dmg"), b"app").unwrap();
        fs::write(inbox.join("server.tar"), b"server").unwrap();
        let mut manifest = sample(161);
        manifest.packages = vec![
            Package::describe(Target::MacArm64, &inbox.join("MuseLens.dmg")).unwrap(),
            Package::describe(Target::Server, &inbox.join("server.tar")).unwrap(),
        ];
        fs::write(
            inbox.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(inbox.join(SIGNATURE_FILE), "signature").unwrap();
        shelf.stock(&manifest, &inbox).unwrap();
        assert!(shelf.offered().is_none(), "Not before the status says so");
        shelf.tell(&status(Some(161))).unwrap();
        assert_eq!(shelf.offered().unwrap().signature, "signature");
        assert_eq!(shelf.package(161, "MuseLens.dmg").unwrap().1, 3);
        for (build, file) in [
            (160, "MuseLens.dmg"),
            (161, "server.tar"),
            (161, MANIFEST_FILE),
            (161, "../../status.json"),
        ] {
            assert!(shelf.package(build, file).is_none(), "{file}");
        }

        fs::write(inbox.join("MuseLens.dmg"), b"bad").unwrap();
        let mut newer = manifest.clone();
        newer.build = 162;
        assert!(shelf.stock(&newer, &inbox).is_err());
        shelf.keep_only(&[162]);
        assert!(shelf.offered().is_none());
    }

    #[test]
    fn the_newest_backup_is_noted_and_damage_is_no_backup() {
        let root = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(root.path());
        let [first, next] = ["2026-12-26T18:20:00Z", "2026-12-27T18:20:05.25Z"]
            .map(|at| Timestamp::parse(at).unwrap());
        assert!(shelf.note_backup(&first, true).is_err());
        assert!(shelf.tells_backups().is_none());
        shelf.prepare().unwrap();
        assert!(shelf.tells_backups().is_some() && shelf.backed_up().is_none());
        shelf.note_backup(&first, false).unwrap();
        assert!(shelf.backup_is_open());
        shelf.note_backup(&next, true).unwrap();
        assert!(!shelf.backup_is_open());
        shelf.prepare().unwrap();
        assert_eq!(shelf.backed_up(), Some(next));
        fs::write(shelf.shared.join(BACKED_UP), "2026-").unwrap();
        assert_eq!(shelf.backed_up(), None);
    }

    #[test]
    fn a_trial_is_known_until_a_later_one_ends_otherwise() {
        let root = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(root.path());
        shelf.prepare().unwrap();
        let [one, two, three] = [1, 2, 3].map(|day| {
            let at = format!("2027-01-0{day}T03:20:00Z");
            Timestamp::parse(&at).unwrap()
        });
        assert_eq!(shelf.rehearsed(), None);
        let known = || {
            let known = shelf.rehearsed().unwrap();
            (known.since, known.proven, known.failed)
        };
        shelf.note_rehearsal(&one, false, false).unwrap();
        assert_eq!(known(), (one.clone(), None, None));
        shelf.note_rehearsal(&two, true, false).unwrap();
        assert_eq!(known(), (one.clone(), Some(two.clone()), None));
        shelf.note_rehearsal(&three, false, true).unwrap();
        assert_eq!(known(), (one.clone(), Some(two), Some(three.clone())));
        shelf.note_rehearsal(&three, true, false).unwrap();
        assert_eq!(known(), (one, Some(three), None));
    }

    #[test]
    fn copies_are_expected_only_with_a_second_place() {
        let root = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(root.path());
        shelf.prepare().unwrap();
        assert!(shelf.tells_copies().is_none());
        shelf.expect_copies(false).unwrap();
        shelf.expect_copies(true).unwrap();
        let since = shelf.tells_copies().unwrap();
        assert_eq!(shelf.copied(), None);
        let at = Timestamp::parse("2026-12-28T18:20:00Z").unwrap();
        shelf.note_copy(&at).unwrap();
        shelf.expect_copies(true).unwrap();
        assert_eq!(shelf.copied(), Some(at));
        assert!(shelf.tells_copies().unwrap() >= since);
        shelf.expect_copies(false).unwrap();
        assert!(shelf.tells_copies().is_none() && shelf.copied().is_none());
    }

    #[test]
    fn answers_are_replaced_and_forgotten() {
        let folder = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(folder.path());
        shelf.prepare().unwrap();
        assert_eq!(shelf.agreed(), None);
        shelf.agree(161).unwrap();
        shelf.agree(162).unwrap();
        assert_eq!(shelf.agreed(), Some(162));
        shelf.forget_answers();
        assert_eq!(shelf.agreed(), None);
    }
}
