//! macOS: POSIX files, the login keychain, power assertions and `sw_vers`.
#![allow(unsafe_code)]
mod gauges;
use super::{Beside, ImageDecoder, KeepAwake, KeyStore, Platform, unix};
use crate::{
    base::error::{Error, Kind, Result},
    platform::launchd::Launchd,
};
use core_foundation::{
    base::TCFType,
    string::{CFString, CFStringRef},
};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use std::{path::Path, time::Duration};

unsafe extern "C" {
    /// Seconds and nanoseconds to wait for the answer at most.
    fn gethostuuid(number: *mut u8, wait: *const [i64; 2]) -> i32;
}

pub struct MacOs;
impl Platform for MacOs {
    type Directory = unix::Directory;
    type Lock = unix::NativeLock;
    type Keys = Keychain;
    type Decoder = ImageIo;
    type Awake = Assertion;
    type Gauges = gauges::Registry;
    type Beside = Launchd;
    const BROWSERS_BEFORE: &'static [&'static str] = &["webkit"];
    /// As "Hardware UUID" in the system report.
    fn machine() -> Option<String> {
        let mut number = [0_u8; 16];
        let a_second = [1, 0];
        // SAFETY: the call writes the 16 bytes that live here and reads the time.
        let refused = unsafe { gethostuuid(number.as_mut_ptr(), &a_second) };
        (refused == 0).then(|| uuid::Uuid::from_bytes(number).to_string())
    }
    fn os_version() -> Option<String> {
        std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|version| version.trim().to_owned())
            .filter(|version| !version.is_empty() && version.len() <= 512)
    }
}

impl Beside for Launchd {
    fn keep(name: &str, program: &Path, words: &[&str], every: Duration) -> std::io::Result<()> {
        Self::this()
            .ok_or(std::io::ErrorKind::NotFound)?
            .set_up(name, program, words, every)
    }
}

/// The server key stays a private file. The keychain holds the caption keys.
pub struct Keychain;
impl KeyStore for Keychain {
    const MAXIMUM: usize = unix::KEY_LIMIT;
    fn protect(key: &[u8]) -> Result<Vec<u8>> {
        Ok(key.to_vec())
    }
    fn reveal(protected: Vec<u8>) -> Result<Vec<u8>> {
        Ok(protected)
    }
    fn stored(service: &str, account: &str) -> Result<Vec<u8>> {
        get_generic_password(service, account).map_err(|_| Error::new(Kind::Bootstrap))
    }
    fn store(service: &str, account: &str, secret: &[u8]) -> Result<()> {
        set_generic_password(service, account, secret).map_err(|_| Error::new(Kind::Bootstrap))
    }
    fn remove(service: &str, account: &str) -> Result<()> {
        delete_generic_password(service, account).map_err(|_| Error::new(Kind::Bootstrap))
    }
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        kind: CFStringRef,
        level: u32,
        name: CFStringRef,
        id: *mut u32,
    ) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}
/// `pmset -g assertions` shows it. Automatic sleep waits, the screen may turn off.
pub struct Assertion(u32);
impl KeepAwake for Assertion {
    fn hold(reason: &str) -> Option<Self> {
        const ON: u32 = 255;
        let kind = CFString::from_static_string("PreventUserIdleSystemSleep");
        let name = CFString::new(reason);
        let mut id = 0;
        // SAFETY: both strings live through the call, which writes only the identifier.
        let refused = unsafe {
            IOPMAssertionCreateWithName(
                kind.as_concrete_TypeRef(),
                ON,
                name.as_concrete_TypeRef(),
                &mut id,
            )
        };
        (refused == 0).then_some(Self(id))
    }
}
impl Drop for Assertion {
    fn drop(&mut self) {
        // SAFETY: this value owns the assertion and releases it once.
        unsafe { IOPMAssertionRelease(self.0) };
    }
}

pub struct ImageIo;
impl ImageDecoder for ImageIo {
    const PROVIDERS: &'static [&'static str] = &["onnx_cpu", "onnx_cuda", "onnx_coreml"];
}
