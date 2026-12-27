//! Everything that differs between operating systems. The rest of the engine
//! uses these traits and never asks which system it runs on.
//!
//! A system is one type that implements [`Platform`]. A new capability becomes a
//! further trait and associated type here, with one implementation per system.
use crate::error::{Error, Kind, Result};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    path::Path,
    time::Duration,
};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::absolute;
#[cfg(windows)]
pub mod windows;
#[cfg(target_os = "macos")]
pub use macos::MacOs as Current;
#[cfg(all(unix, not(target_os = "macos")))]
mod linux;
#[cfg(all(unix, not(target_os = "macos")))]
pub use linux::Linux as Current;
#[cfg(windows)]
pub use windows::{Windows as Current, absolute};

pub type Directory = <Current as Platform>::Directory;
pub type FileStamp = <Directory as PrivateDirectory>::Stamp;
pub type NativeLock = <Current as Platform>::Lock;
pub type Keys = <Current as Platform>::Keys;
pub type Decoder = <Current as Platform>::Decoder;

pub trait Platform {
    type Directory: PrivateDirectory;
    type Lock: FileLock;
    type Keys: KeyStore;
    type Decoder: ImageDecoder;
    type Awake: KeepAwake;
    type Gauges: Gauges;
    type Beside: Beside;
    /// The name that the server stores for this system.
    const NAME: &'static str = std::env::consts::OS;
    /// Browsers of earlier apps on this system. An enrollment that they left
    /// unfinished may still be completed.
    const BROWSERS_BEFORE: &'static [&'static str] = &[];
    /// What the last engine of this system did not advertise yet. An enrollment
    /// that it left unfinished is sent again without these, exactly as before.
    const CAPABILITIES_ADDED: &'static [&'static str] = &[
        "covered_posts_contracts",
        "pace_contracts",
        muselens_core::contracts::updates::CAPABILITY,
    ];
    fn os_version() -> Option<String>;
    /// Time on a clock that stops while the computer sleeps. None where the clock of the
    /// standard library is one.
    fn awake() -> Option<Duration> {
        None
    }
}

/// A file as it was when it was measured: identity, length and change times.
pub trait Stamp: Copy + Eq {
    fn of(file: &File) -> Result<Self>;
    fn length(self) -> u64;
}

/// A directory whose ancestors stay open, so no name on the way to it can be
/// exchanged unnoticed. "Private" means that only the current user has access.
pub trait PrivateDirectory: Sized {
    type Stamp: Stamp;
    fn open(path: &Path, create: bool) -> Result<Self>;
    fn child(&self, name: &OsStr, create: bool) -> Result<Self>;
    fn entries(&self, maximum: usize) -> Result<Vec<OsString>>;
    fn verify(&self) -> Result<()>;
    fn private(&self) -> Result<()>;
    /// Whether this directory has exactly the protection the engine gives its own.
    fn exact_private_directory(&self) -> Result<bool>;
    fn exists(&self, name: &OsStr) -> Result<bool>;
    fn open_file(&self, name: &OsStr, create: bool, private: bool) -> Result<File>;
    fn create_file(&self, name: &OsStr) -> Result<File>;
    /// Whether `name` still is this open file, and for `private` has exactly the
    /// protection the engine gives its own files.
    fn binds(&self, name: &OsStr, file: &File, private: bool) -> Result<bool>;
    fn verify_file(&self, name: &OsStr, file: &File, private: bool) -> Result<()> {
        if self.binds(name, file, private)? {
            Ok(())
        } else {
            Err(Error::new(Kind::Bootstrap))
        }
    }
    fn sync(&self) -> Result<()>;
    fn remove(&self, name: &OsStr) -> Result<()>;
    fn remove_file(&self, name: &OsStr, file: &File) -> Result<()>;
    fn remove_directory(&self, name: &OsStr, directory: &Self) -> Result<()>;
    fn rename_file(
        &self,
        name: &OsStr,
        file: &File,
        destination: &Self,
        target: &OsStr,
        replace: bool,
    ) -> Result<()>;
}

/// An exclusive lock between processes. Dropping it releases the lock.
pub trait FileLock: Sized {
    fn acquire(file: File, wait: Duration) -> Result<Self>;
    fn file(&self) -> &File;
}

pub trait KeyStore {
    /// Largest protected form of the server key that is read back.
    const MAXIMUM: usize;
    /// Protects the server key before it is written to its private file.
    fn protect(key: &[u8]) -> Result<Vec<u8>>;
    fn reveal(protected: Vec<u8>) -> Result<Vec<u8>>;
    /// Secrets of other services, kept by the system and not in a file.
    fn stored(service: &str, account: &str) -> Result<Vec<u8>>;
    fn store(service: &str, account: &str, secret: &[u8]) -> Result<()>;
    fn remove(_service: &str, _account: &str) -> Result<()> {
        Err(Error::new(Kind::Bootstrap))
    }
}

/// What each system tells in its own way about how busy the computer is. Everything here can
/// be read without rights of an administrator.
pub trait Gauges {
    fn open() -> Self;
    /// How busy the graphics processor is, from 0 to 1. None where the system does not tell.
    fn gpu(&mut self) -> Option<f32>;
    /// Whether the traffic of this network goes over a wire or through the air. What passes a
    /// tunnel or a bridge would count twice.
    fn real_network(name: &str) -> bool;
    /// Whether other windows hide this one completely. False where Electron knows it itself.
    fn covered(_window: u64) -> bool {
        false
    }
}

/// Keeps a program of ours running for this user, also while the app is closed.
pub trait Beside {
    /// Starts it now, when the user signs in, and so often after it has ended. What the system
    /// knows by this name already stays as it is, and so does what the owner turned off.
    fn keep(name: &str, program: &Path, words: &[&str], every: Duration) -> std::io::Result<()>;
}
/// Where no app writes captions beside itself yet.
pub struct NotYet;
impl Beside for NotYet {
    fn keep(_: &str, _: &Path, _: &[&str], _: Duration) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Asks the system not to sleep by itself. Dropping it ends the request.
pub trait KeepAwake: Sized + Send {
    fn hold(reason: &str) -> Option<Self>;
}

pub trait ImageDecoder {
    /// Inference providers that the native processor of this system can report.
    const PROVIDERS: &'static [&'static str];
}
