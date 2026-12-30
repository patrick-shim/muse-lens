//! Published releases in a folder, for a server that does not reach GitHub or that tries one before
//! it is published there. The folder has the files of one release under their names. Whoever can
//! write there decides nothing: the signature, the hashes and the number are checked like any other.
use super::{Published, Releases};
use async_trait::async_trait;
use muselens_core::contracts::updates::UpdateProblem;
use muselens_release::{MANIFEST_FILE, Package, SIGNATURE_FILE, manifest::MANIFEST_BYTES};
use std::{
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

pub struct SharedFolder(pub PathBuf);

type Answer<T> = std::result::Result<T, UpdateProblem>;

impl SharedFolder {
    /// A plain file of the folder, or nothing when it is not there.
    fn open(&self, name: &str) -> Answer<Option<fs::File>> {
        let path = self.0.join(name);
        match fs::metadata(&path) {
            Ok(found) if found.is_file() => fs::File::open(path)
                .map(Some)
                .map_err(|_| UpdateProblem::AccessRefused),
            Err(error) if error.kind() != ErrorKind::NotFound => Err(UpdateProblem::AccessRefused),
            _ => Ok(None),
        }
    }
    fn small(&self, name: &str, most: u64) -> Answer<Option<Vec<u8>>> {
        let Some(file) = self.open(name)? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        file.take(most + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| UpdateProblem::Unreachable)?;
        if bytes.len() as u64 > most {
            return Err(UpdateProblem::NotGenuine);
        }
        Ok(Some(bytes))
    }
}

#[async_trait]
impl Releases for SharedFolder {
    async fn latest(&self) -> Answer<Option<Published>> {
        // A share that is not mounted is no folder without a release.
        if !self.0.is_dir() {
            return Err(UpdateProblem::Unreachable);
        }
        let (Some(manifest), Some(signature)) = (
            self.small(MANIFEST_FILE, MANIFEST_BYTES)?,
            self.small(SIGNATURE_FILE, 1024)?,
        ) else {
            return Ok(None);
        };
        Ok(Some(Published {
            manifest,
            signature: String::from_utf8(signature).map_err(|_| UpdateProblem::NotGenuine)?,
        }))
    }

    async fn fetch(&self, package: &Package, path: &Path) -> Answer<()> {
        let mut from = self
            .open(&package.file)?
            .ok_or(UpdateProblem::Unreachable)?;
        // It is still being copied there. The next pass looks again.
        if (from.metadata()).is_ok_and(|found| found.len() < package.bytes) {
            return Err(UpdateProblem::Unreachable);
        }
        let mut to = fs::File::create(path).map_err(|_| UpdateProblem::NotFitting)?;
        let most = package.bytes + 1;
        let copied = tokio::task::spawn_blocking(move || {
            std::io::copy(&mut (&mut from).take(most), &mut to)
        });
        match copied.await {
            Ok(Ok(_)) => Ok(()),
            _ => Err(UpdateProblem::Unreachable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use muselens_release::Target;

    #[tokio::test]
    async fn a_folder_has_a_release_only_when_all_of_it_is_there() {
        let place = tempfile::tempdir().unwrap();
        let shared = SharedFolder(place.path().join("releases"));
        assert_eq!(
            shared.latest().await.err(),
            Some(UpdateProblem::Unreachable),
            "not mounted"
        );
        fs::create_dir(&shared.0).unwrap();
        assert!(shared.latest().await.unwrap().is_none());
        fs::write(shared.0.join(MANIFEST_FILE), "the list").unwrap();
        assert!(shared.latest().await.unwrap().is_none(), "not signed yet");
        fs::write(shared.0.join(SIGNATURE_FILE), "signature").unwrap();
        let whole = shared.latest().await.unwrap().unwrap();
        assert_eq!(
            (&whole.manifest[..], &whole.signature[..]),
            (&b"the list"[..], "signature")
        );
        fs::write(shared.0.join(SIGNATURE_FILE), "x".repeat(1025)).unwrap();
        assert_eq!(shared.latest().await.err(), Some(UpdateProblem::NotGenuine));

        let app = shared.0.join("app.dmg");
        fs::write(&app, "the app").unwrap();
        let package = Package::describe(Target::MacArm64, &app).unwrap();
        let there = place.path().join("there");
        fs::remove_file(&app).unwrap();
        let missing = shared.fetch(&package, &there).await;
        assert_eq!(missing, Err(UpdateProblem::Unreachable));
        fs::write(&app, "the").unwrap();
        let arriving = shared.fetch(&package, &there).await;
        assert_eq!(arriving, Err(UpdateProblem::Unreachable));
        assert!(!there.exists());
        fs::write(&app, "the app").unwrap();
        // What an earlier pass left there is no part of it.
        fs::write(&there, "something longer").unwrap();
        shared.fetch(&package, &there).await.unwrap();
        package.verify(&there).unwrap();
        fs::write(&app, "the app and more").unwrap();
        shared.fetch(&package, &there).await.unwrap();
        assert!(package.verify(&there).is_err());
    }
}
