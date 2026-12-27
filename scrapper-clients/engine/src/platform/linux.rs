//! Linux: enough to build and test the engine. The Linux app is a later package.
use super::{ImageDecoder, KeepAwake, KeyStore, Platform, unix};
use crate::error::{Error, Kind, Result};

pub struct Linux;
impl Platform for Linux {
    type Directory = unix::Directory;
    type Lock = unix::NativeLock;
    type Keys = PrivateFile;
    type Decoder = Portable;
    type Awake = Unasked;
    const ARCHIVE: scrapper_core::archive_path::Platform =
        scrapper_core::archive_path::Platform::Linux;
    fn os_version() -> Option<String> {
        std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|version| version.trim().to_owned())
            .filter(|version| !version.is_empty() && version.len() <= 512)
    }
}

/// The server key stays a private file. There is no store for other secrets yet.
pub struct PrivateFile;
impl KeyStore for PrivateFile {
    const MAXIMUM: usize = unix::KEY_LIMIT;
    fn protect(key: &[u8]) -> Result<Vec<u8>> {
        Ok(key.to_vec())
    }
    fn reveal(protected: Vec<u8>) -> Result<Vec<u8>> {
        Ok(protected)
    }
    fn stored(_: &str, _: &str) -> Result<Vec<u8>> {
        Err(Error::new(Kind::Bootstrap))
    }
    fn store(_: &str, _: &str, _: &[u8]) -> Result<()> {
        Err(Error::new(Kind::Bootstrap))
    }
}

/// Nothing is asked of the system yet. The Linux app adds it.
pub struct Unasked;
impl KeepAwake for Unasked {
    fn hold(_: &str) -> Option<Self> {
        Some(Self)
    }
}

pub struct Portable;
impl ImageDecoder for Portable {
    const PROVIDERS: &'static [&'static str] = &["onnx_cpu", "onnx_cuda"];
    const CHECKS_CAPTIONS: bool = false;
}
