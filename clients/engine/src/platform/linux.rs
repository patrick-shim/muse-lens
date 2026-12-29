//! Linux: enough to build and test the engine. The Linux app is a later package.
use super::{Gauges, ImageDecoder, KeepAwake, KeyStore, Platform, unix};
use crate::base::error::{Error, Kind, Result};
use std::path::Path;

pub struct Linux;
impl Platform for Linux {
    type Directory = unix::Directory;
    type Lock = unix::NativeLock;
    type Keys = PrivateFile;
    type Decoder = Portable;
    type Awake = Unasked;
    type Gauges = Files;
    type Beside = super::Nobody;
    /// The server knows no Linux app yet, and the tests run on Linux too.
    #[cfg(any(test, feature = "soak"))]
    const NAME: &'static str = "macos";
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

/// Of the graphics processors only those of AMD tell it here without a library of their maker.
pub struct Files;
impl Gauges for Files {
    fn open() -> Self {
        Self
    }
    fn gpu(&mut self) -> Option<f32> {
        std::fs::read_dir("/sys/class/drm")
            .ok()?
            .filter_map(|card| {
                std::fs::read_to_string(card.ok()?.path().join("device").join("gpu_busy_percent"))
                    .ok()
            })
            .filter_map(|busy| busy.trim().parse::<f32>().ok())
            .map(|busy| busy / 100.0)
            .reduce(f32::max)
    }
    fn real_network(name: &str) -> bool {
        Path::new("/sys/class/net")
            .join(name)
            .join("device")
            .exists()
    }
}

pub struct Portable;
impl ImageDecoder for Portable {
    const PROVIDERS: &'static [&'static str] = &["onnx_cpu", "onnx_cuda"];
}
