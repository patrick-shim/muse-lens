//! The private copy of a photo on this computer, until the server has it.
use super::*;

/// Bytes in a private file for the detector. The file and its directory go away with it.
pub(crate) struct PrivateOriginal {
    pub path: PathBuf,
    pub(super) root: Directory,
    directory: Directory,
    directory_name: OsString,
    pub(super) file: File,
    stamp: FileStamp,
}
pub struct Fetched {
    pub(super) original: PrivateOriginal,
    pub bytes: Arc<Vec<u8>>,
    pub identity: ByteIdentity,
    pub mime: String,
    pub suffix: String,
    pub source_hash: String,
    pub host: String,
    pub source_path: String,
}
impl PrivateOriginal {
    pub fn create(root_path: &Path, bytes: &[u8]) -> Result<Self> {
        let refused =
            || Error::new(Kind::Validation).at_local_operation(LocalOperation::OriginalValidation);
        let root = Directory::open(root_path, false)
            .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
        root.private()
            .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
        let directory_name = OsString::from(format!("instagram-agent-{}", Uuid::new_v4().simple()));
        let directory = root
            .child(&directory_name, true)
            .map_err(|error| error.at_local_operation(LocalOperation::OriginalValidation))?;
        let path = root_path.join(&directory_name).join("media.part");
        let mut file = directory
            .create_file(OsStr::new("media.part"))
            .map_err(|_| refused())?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| refused())?;
        let stamp = FileStamp::of(&file).map_err(|_| refused())?;
        Ok(Self {
            path,
            root,
            directory,
            directory_name,
            file,
            stamp,
        })
    }
    /// Another private file beside this one.
    pub fn beside(&self, bytes: &[u8]) -> Result<Self> {
        let root = self.path.ancestors().nth(2).ok_or_else(|| {
            Error::new(Kind::Validation).at_local_operation(LocalOperation::OriginalValidation)
        })?;
        Self::create(root, bytes)
    }
    pub fn verify(&self) -> Result<()> {
        (|| {
            self.root.private()?;
            self.directory.private()?;
            let visible = self
                .directory
                .open_file(OsStr::new("media.part"), false, true)?;
            if FileStamp::of(&self.file)? != self.stamp || FileStamp::of(&visible)? != self.stamp {
                return Err(Error::new(Kind::Validation));
            }
            Ok(())
        })()
        .map_err(|error: Error| error.at_local_operation(LocalOperation::OriginalValidation))
    }
}
impl Fetched {
    pub(crate) fn original(&self) -> &PrivateOriginal {
        &self.original
    }
    pub fn verify(&self) -> Result<()> {
        self.original.verify()
    }
    #[cfg(all(test, unix))]
    pub(crate) fn invented(root: &Path, bytes: &[u8]) -> Result<Self> {
        let (mime, suffix) = sniff(bytes).unwrap();
        Ok(Self {
            original: PrivateOriginal::create(root, bytes)?,
            bytes: Arc::new(bytes.to_vec()),
            identity: hash_bytes(bytes)?,
            mime: mime.to_owned(),
            suffix: suffix.to_owned(),
            source_hash: hex::encode(Sha256::digest(bytes)),
            host: "fixture.cdninstagram.com".to_owned(),
            source_path: "/invented".to_owned(),
        })
    }
}
impl Drop for PrivateOriginal {
    fn drop(&mut self) {
        if self.verify().is_ok() {
            let _ = self
                .directory
                .remove_file(OsStr::new("media.part"), &self.file);
            if self.directory.verify().is_ok() {
                let _ = self
                    .root
                    .remove_directory(&self.directory_name, &self.directory);
            }
        }
    }
}
pub fn hash_bytes(bytes: &[u8]) -> Result<ByteIdentity> {
    let identity = ByteIdentity {
        byte_size: bytes.len() as u64,
        sha256: hex::encode(Sha256::digest(bytes)),
        sha512: hex::encode(Sha512::digest(bytes)),
        blake3: blake3::hash(bytes).to_hex().to_string(),
    };
    identity.validate()?;
    Ok(identity)
}
pub fn reclaim(root: &Path) -> Result<()> {
    let result = (|| {
        let root = Directory::open(root, true)?;
        root.private()?;
        let pattern =
            regex::Regex::new(r"^instagram-agent-[0-9a-f]{32}$").map_err(crate::error::protocol)?;
        for name in root.entries(10000)? {
            if !name.to_str().is_some_and(|s| pattern.is_match(s)) {
                continue;
            }
            let Ok(directory) = root.child(&name, false) else {
                continue;
            };
            if !directory.exact_private_directory()? {
                continue;
            }
            let Ok(entries) = directory.entries(1) else {
                continue;
            };
            if entries.first().is_some_and(|n| n != "media.part") {
                continue;
            }
            if let Some(file_name) = entries.first() {
                let Ok(file) = directory.open_file(file_name, false, true) else {
                    continue;
                };
                if !directory.binds(file_name, &file, true)? {
                    continue;
                }
                directory.remove_file(file_name, &file)?;
            }
            root.remove_directory(&name, &directory)?;
            root.verify()?;
        }
        Ok(())
    })();
    result.map_err(|error: Error| error.at_local_operation(LocalOperation::RecoveryScan))
}
