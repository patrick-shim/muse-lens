//! Locks what a backup holds, and opens it again.
//!
//! The format is that of age (age-encryption.org/v1), so whoever has the recovery key can open a
//! backup with the program `age` too, when nothing of this server is left. What was not locked is
//! read as it is. Digests, copies and retention only see the locked bytes and need no key.
//!
//! Nothing is locked with a key before its owner said that it is kept elsewhere: a backup that
//! only the lost computer could open would be worth nothing.
use super::*;
use age::{
    Decryptor, Encryptor, Recipient, secrecy::ExposeSecret as _, stream::StreamWriter,
    x25519::Identity,
};
use std::{
    fs::File,
    io::{BufReader, Seek, SeekFrom, Write},
    str::FromStr,
};

/// Beside the settings, in a folder that only the operator can read.
const FILE: &str = "recovery-keys.json";
/// How the file begins while it is being written. The copy of the settings leaves out all of these.
const UNFINISHED: &str = ".recovery-keys.";
const LOCK: &str = ".recovery-keys.lock";
const LIMIT: u64 = 65_536;
const HEADER: &[u8] = b"age-encryption.org/";
/// How many of its last characters the owner types to show that the key is kept elsewhere.
pub const LAST: usize = 6;

#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    /// `AGE-SECRET-KEY-1…`, whose end is a checksum.
    key: String,
    made_at: DateTime<Utc>,
    /// When the owner showed that it is kept elsewhere too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_at: Option<DateTime<Utc>>,
}
impl Kept {
    fn identity(&self) -> Result<Identity> {
        Identity::from_str(&self.key).map_err(|_| broken())
    }
}
#[derive(Default, Serialize, Deserialize)]
struct Kepts {
    version: u32,
    /// The newest of them that is kept elsewhere locks. None is ever taken out, as backups may need it.
    keys: Vec<Kept>,
}
fn broken() -> Error {
    Error::broken(
        "The file with the recovery keys (recovery-keys.json beside the settings) cannot be read. Move it away and enter the key that you kept: muselens-ops recovery-key --enter-file FILE",
    )
}

fn no_key() -> Error {
    Error::invalid("This is not a recovery key, or a part of it is missing.")
}

/// The recovery keys of this server.
pub struct Keys {
    folder: PathBuf,
    kept: Vec<Kept>,
}
/// What may be told of the keys.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct KeysState {
    /// New backups are locked.
    pub locks: bool,
    /// Which key locks them. It opens nothing.
    pub locked_to: Option<String>,
    /// A key that was made and waits for `--saved`.
    pub waits: bool,
    pub keys: usize,
}

impl Keys {
    pub fn of(settings: &DeploymentSettings) -> Result<Self> {
        let folder = settings
            .environment_file
            .parent()
            .ok_or_else(|| Error::invalid("The folder of the settings is unknown."))?;
        Self::in_folder(folder)
    }
    pub(super) fn in_folder(folder: &Path) -> Result<Self> {
        let path = folder.join(FILE);
        let kept = match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            _ => {
                let read: Kepts =
                    serde_json::from_slice(&read_private(&path, LIMIT)?).map_err(|_| broken())?;
                if read.version != 1 || read.keys.is_empty() {
                    return Err(broken());
                }
                read.keys
            }
        };
        for one in &kept {
            one.identity()?;
        }
        Ok(Self {
            folder: folder.to_owned(),
            kept,
        })
    }
    /// The newest one that is kept elsewhere too.
    fn current(&self) -> Option<&Kept> {
        self.kept.iter().rev().find(|key| key.saved_at.is_some())
    }
    fn waiting(&self) -> Option<&Kept> {
        self.kept.last().filter(|key| key.saved_at.is_none())
    }
    /// Names the key that locks new backups, if there is one.
    pub fn locked_to(&self) -> Option<String> {
        let identity = self.current()?.identity().ok()?;
        Some(identity.to_public().to_string())
    }
    pub fn state(&self) -> KeysState {
        let locked_to = self.locked_to();
        KeysState {
            locks: locked_to.is_some(),
            locked_to,
            waits: self.waiting().is_some(),
            keys: self.kept.len(),
        }
    }

    /// The key to keep elsewhere: the one that waits for it, else the one in use.
    pub fn shown(&self) -> Option<&str> {
        self.waiting()
            .or_else(|| self.current())
            .map(|key| key.key.as_str())
    }
    /// Makes a key. Backups go on with the one of before until this one is kept elsewhere.
    pub fn make(&mut self) -> Result<()> {
        if self.waiting().is_some() {
            return Ok(());
        }
        let key = Identity::generate().to_string();
        self.add(self.kept.len(), key.expose_secret().to_owned(), None)
    }
    /// The owner types the end of the key from where it is kept.
    pub fn saved(&mut self, end: &str) -> Result<()> {
        let Some(waiting) = self.waiting() else {
            return Err(Error::conflict("No recovery key waits to be saved."));
        };
        let right = &waiting.key[waiting.key.len() - LAST..];
        if !right.eq_ignore_ascii_case(end.trim()) {
            return Err(Error::invalid(
                "These are not the last six characters of the recovery key.",
            ));
        }
        self.change(|kept| {
            if let Some(last) = kept.last_mut() {
                last.saved_at = Some(Utc::now());
            }
        })
    }
    /// Only the one that somebody typed, before there is a folder for it.
    pub(super) fn entered(key: &str) -> Result<Self> {
        let key = key.trim().to_ascii_uppercase();
        Identity::from_str(&key).map_err(|_| no_key())?;
        Ok(Self {
            folder: PathBuf::new(),
            kept: vec![Kept {
                key,
                made_at: Utc::now(),
                saved_at: None,
            }],
        })
    }
    /// A key that comes from where it was kept, on a computer that does not have it. Beside
    /// other keys it only opens what it locked: the one in use, and one that waits, stay so.
    pub fn enter(&mut self, key: &str) -> Result<()> {
        let key = key.trim().to_ascii_uppercase();
        let identity = Identity::from_str(&key).map_err(|_| no_key())?;
        let known = identity.to_public().to_string();
        for (place, one) in self.kept.iter().enumerate() {
            if one.identity()?.to_public().to_string() == known {
                return self.change(|kept| {
                    kept[place].saved_at.get_or_insert_with(Utc::now);
                });
            }
        }
        self.add(0, key, Some(Utc::now()))
    }
    fn add(&mut self, place: usize, key: String, saved_at: Option<DateTime<Utc>>) -> Result<()> {
        self.change(|kept| {
            kept.insert(
                place,
                Kept {
                    key,
                    made_at: Utc::now(),
                    saved_at,
                },
            );
        })
    }
    /// Whole or not at all: a part of this file would lose every backup.
    fn change(&mut self, change: impl FnOnce(&mut Vec<Kept>)) -> Result<()> {
        let failed = |_| Error::unavailable("The recovery key could not be stored.");
        let directory = Directory::open(&self.folder, false, true)?;
        let _alone = directory.in_turn(LOCK)?;
        let now = Self::in_folder(&self.folder)?.kept;
        if now.len() != self.kept.len() {
            return Err(Error::conflict("The recovery keys changed meanwhile."));
        }
        let mut kept = now;
        change(&mut kept);
        let text = serde_json::to_vec_pretty(&Kepts {
            version: 1,
            keys: kept.clone(),
        })
        .map_err(|_| Error::internal("Encoding failed."))?;
        let mut file = tempfile::Builder::new()
            .prefix(UNFINISHED)
            .tempfile_in(&self.folder)
            .map_err(failed)?;
        file.write_all(&text).map_err(failed)?;
        file.as_file().sync_all().map_err(failed)?;
        file.persist(self.folder.join(FILE))
            .map_err(|error| failed(error.error))?;
        directory.descriptor().sync_all().map_err(failed)?;
        self.kept = kept;
        Ok(())
    }

    /// Writes locked into `out` when a key is in use, else as it comes. Without `finish` what
    /// was written cannot be opened.
    pub fn seal<W: Write>(&self, out: W) -> Result<Sealing<W>> {
        let Some(key) = self.current() else {
            return Ok(Sealing::Open(out));
        };
        let recipient = key.identity()?.to_public();
        let writer = Encryptor::with_recipients(std::iter::once(&recipient as &dyn Recipient))
            .map_err(|_| Error::internal("The backup could not be locked."))?
            .wrap_output(out)
            .map_err(|_| Error::unavailable("The backup could not be written."))?;
        Ok(Sealing::Locked(Box::new(writer)))
    }
    /// Reads what `seal` wrote, with whichever key it was. A file that was cut or changed
    /// gives an error before its end.
    pub fn open(&self, mut file: File) -> Result<Box<dyn Read + Send>> {
        if !is_locked(&mut file)? {
            return Ok(Box::new(file));
        }
        self.unlocked(file)
    }
    /// The same for something small that is always locked.
    pub(super) fn unlock(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        let mut text = Vec::new();
        self.unlocked(std::io::Cursor::new(sealed.to_vec()))?
            .read_to_end(&mut text)
            .map_err(|_| Error::conflict("The locked settings are damaged."))?;
        Ok(text)
    }
    fn unlocked(&self, sealed: impl Read + Send + 'static) -> Result<Box<dyn Read + Send>> {
        let unread = |_| Error::unavailable("The backup could not be read.");
        let damaged = || Error::conflict("The locked backup is damaged.");
        let locked = Decryptor::new(BufReader::new(sealed)).map_err(|_| damaged())?;
        let keys = self
            .kept
            .iter()
            .map(Kept::identity)
            .collect::<Result<Vec<_>>>()?;
        let mut opened = locked
            .decrypt(keys.iter().map(|key| key as &dyn age::Identity))
            .map_err(|error| match error {
                age::DecryptError::NoMatchingKeys => Error::conflict(
                    "The backup is locked with a recovery key that is not here. Enter it with: muselens-ops recovery-key --enter-file FILE",
                ),
                _ => damaged(),
            })?;
        // The first part tells whether the rest belongs to this key.
        let mut first = vec![0; 1];
        let count = opened.read(&mut first).map_err(unread)?;
        first.truncate(count);
        Ok(Box::new(std::io::Cursor::new(first).chain(opened)))
    }
}
/// Reads a dump. The keys are only asked for when it is locked, so what is open stays readable
/// also when their file is broken.
pub fn open(settings: &DeploymentSettings, mut file: File) -> Result<Box<dyn Read + Send>> {
    if is_locked(&mut file)? {
        Keys::of(settings)?.open(file)
    } else {
        Ok(Box::new(file))
    }
}
/// Whether a file is locked, by its first bytes. It is at its beginning again afterwards.
fn is_locked(file: &mut File) -> Result<bool> {
    let unread = |_| Error::unavailable("The backup could not be read.");
    let mut start = Vec::new();
    file.seek(SeekFrom::Start(0)).map_err(unread)?;
    Read::by_ref(file)
        .take(HEADER.len() as u64)
        .read_to_end(&mut start)
        .map_err(unread)?;
    file.seek(SeekFrom::Start(0)).map_err(unread)?;
    Ok(start == HEADER)
}

/// What [`Keys::seal`] gives.
pub enum Sealing<W: Write> {
    Open(W),
    Locked(Box<StreamWriter<W>>),
}
impl<W: Write> Sealing<W> {
    pub fn finish(self) -> Result<W> {
        let failed = |_| Error::unavailable("The backup could not be written.");
        match self {
            Self::Open(mut out) => {
                out.flush().map_err(failed)?;
                Ok(out)
            }
            Self::Locked(writer) => writer.finish().map_err(failed),
        }
    }
}
impl<W: Write> Write for Sealing<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Open(out) => out.write(bytes),
            Self::Locked(writer) => writer.write(bytes),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Open(out) => out.flush(),
            Self::Locked(writer) => writer.flush(),
        }
    }
}

#[cfg(test)]
mod tests;
