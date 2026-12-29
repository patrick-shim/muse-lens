//! Windows filesystem and credential boundary. Native handles remain owned throughout I/O.
#![allow(unsafe_code)]
mod folder;
mod gauges;
mod identity;
mod keys;
mod lock;
mod machine;
pub(crate) mod programs;
mod tasks;
use super::{FileLock, ImageDecoder, KeepAwake, KeyStore, Platform, PrivateDirectory, Stamp};
use crate::base::error::{Error, Kind, Result};
use std::{
    ffi::{OsStr, OsString, c_void},
    fs::File,
    mem::{MaybeUninit, offset_of, size_of},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    sync::Arc,
    time::{Duration, Instant},
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_CREATE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_IF,
            FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION, FILE_RENAME_POSIX_SEMANTICS,
            FILE_RENAME_REPLACE_IF_EXISTS, FILE_SYNCHRONOUS_IO_NONALERT, FILE_WRITE_THROUGH,
            FileRenameInformation, FileRenameInformationEx, NtCreateFile, NtSetInformationFile,
        },
    },
    Win32::{
        Foundation::{
            ERROR_LOCK_VIOLATION, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
            OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE, RtlNtStatusToDosError, STATUS_NO_SUCH_FILE,
            STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_PATH_NOT_FOUND, UNICODE_STRING,
        },
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
            },
            Cryptography::{
                CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
            },
            DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetTokenInformation, IsWellKnownSid,
            OWNER_SECURITY_INFORMATION, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser,
            WinLocalSystemSid,
        },
        Storage::FileSystem::{
            CreateFileW, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_BASIC_INFO,
            FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
            FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_FULL_DIR_INFO, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_ID_INFO,
            FILE_INFO_BY_HANDLE_CLASS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            FILE_STANDARD_INFO, FILE_TYPE_DISK, FileAttributeTagInfo, FileBasicInfo,
            FileDispositionInfoEx, FileFullDirectoryInfo, FileFullDirectoryRestartInfo, FileIdInfo,
            FileStandardInfo, GetFileInformationByHandleEx, GetFileType, LOCKFILE_EXCLUSIVE_LOCK,
            LOCKFILE_FAIL_IMMEDIATELY, LockFileEx, OPEN_EXISTING, SYNCHRONIZE,
            SetFileInformationByHandle, UnlockFileEx,
        },
        System::{
            IO::{IO_STATUS_BLOCK, OVERLAPPED},
            Power::{PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest},
            Threading::{
                CREATE_NO_WINDOW, GetCurrentProcess, OpenMutexW, OpenProcessToken,
                POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
            },
            WindowsProgramming::QueryUnbiasedInterruptTime,
        },
    },
};

use folder::*;
use identity::*;
use keys::*;
use lock::*;

const SHARE: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
const PRIVATE_FILE_ACCESS: u32 = FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE;
const TOKEN_LIMIT: usize = 8192;
const TOKEN_CONTEXT: &[u8] = b"MuseLens.Windows.Chromium.enrollment.v1";

fn refused() -> Error {
    Error::new(Kind::Bootstrap)
}

fn component(name: &OsStr) -> Result<Vec<u16>> {
    let text = name.to_str().ok_or_else(refused)?;
    let stem = text
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].into_iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if text.is_empty()
        || text.ends_with(['.', ' '])
        || device
        || text
            .chars()
            .any(|ch| ch.is_control() || r#"<>:"/\|?*"#.contains(ch))
    {
        return Err(refused());
    }
    let units = name.encode_wide().collect::<Vec<_>>();
    if units.len() > 255 {
        return Err(refused());
    }
    Ok(units)
}

/// The drive and the names behind it. Windows itself takes both `\` and `/` between names, and
/// `Path::join` keeps the ones it was given. Only behind `\\?\` is a `/` part of a name, which no
/// file may have.
fn drive_path(path: &Path) -> Result<(&str, Vec<&str>)> {
    let path = path.to_str().ok_or_else(refused)?;
    let verbatim = path.starts_with(r"\\?\");
    let root_length = if verbatim { 7 } else { 3 };
    let root = path.get(..root_length).ok_or_else(refused)?;
    let drive = &root.as_bytes()[root_length - 3..];
    if !drive[0].is_ascii_alphabetic() || drive[1..] != *b":\\" {
        return Err(refused());
    }
    let tail = &path[root_length..];
    let mut names = Vec::new();
    if !tail.is_empty() {
        names.extend(tail.split(|ch| ch == '\\' || (ch == '/' && !verbatim)));
    }
    for name in &names {
        component(OsStr::new(name))?;
    }
    Ok((root, names))
}

pub fn absolute(path: &Path) -> Result<()> {
    drive_path(path).map(|_| ())
}

pub struct Windows;
impl Platform for Windows {
    type Directory = Directory;
    type Lock = NativeLock;
    type Keys = DataProtection;
    type Decoder = NativeProcessor;
    type Awake = PowerRequest;
    type Gauges = gauges::Counters;
    type Beside = tasks::TaskScheduler;
    const CAPABILITIES_ADDED: &'static [&'static str] = &[
        "claim_conflict_reasons",
        "covered_posts_contracts",
        "known_posts_contracts",
        "open_list_contracts",
        "post_skip_contracts",
        "pace_contracts",
        muselens_core::contracts::updates::CAPABILITY,
    ];
    const PROCESSOR: &'static str = r"helpers\muselens-processor.exe";
    const PROCESSING: &'static str = "processing";
    fn app_changes() -> bool {
        // `SetupMutex` in `clients/windows/Scripts/MuseLens.iss`.
        let name: Vec<u16> = "MuseLensInstaller\0".encode_utf16().collect();
        // SAFETY: the name ends with a zero and lives through the call.
        let setup = unsafe { OpenMutexW(SYNCHRONIZE, 0, name.as_ptr()) };
        if setup.is_null() {
            return false;
        }
        // SAFETY: the call returned a new handle that nobody else owns.
        drop(unsafe { OwnedHandle::from_raw_handle(setup) });
        true
    }
    fn unseen(program: &mut tokio::process::Command) {
        program.creation_flags(CREATE_NO_WINDOW);
    }
    fn machine() -> Option<String> {
        machine::number()
    }
    fn os_version() -> Option<String> {
        // The desktop app reports it. The version API reports what the program
        // declares to support and not what is installed.
        std::env::var("MUSELENS_HOST_OS_VERSION")
            .ok()
            .filter(|version| {
                version.len() <= 32
                    && version.split('.').count() == 3
                    && version.split('.').all(|part| part.parse::<u32>().is_ok())
            })
    }
    fn awake() -> Option<Duration> {
        let mut units = 0;
        // SAFETY: the call only writes one integer that lives here.
        let known = unsafe { QueryUnbiasedInterruptTime(&mut units) };
        // In steps of 100 nanoseconds.
        (known != 0).then(|| Duration::from_micros(units / 10))
    }
}

/// `powercfg /requests` shows it below SYSTEM. The screen may turn off.
pub struct PowerRequest {
    /// The system drops the request together with its only handle.
    _handle: OwnedHandle,
}
impl KeepAwake for PowerRequest {
    fn hold(reason: &str) -> Option<Self> {
        let mut reason: Vec<u16> = reason.encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT {
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: reason.as_mut_ptr(),
            },
            ..REASON_CONTEXT::default()
        };
        // SAFETY: the context and its text live through the call, which copies them.
        let handle = unsafe { PowerCreateRequest(&context) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        // SAFETY: the call returned a new handle that nobody else owns.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        // SAFETY: the handle is open and is a power request.
        let set = unsafe { PowerSetRequest(handle.as_raw_handle(), PowerRequestSystemRequired) };
        (set != 0).then_some(Self { _handle: handle })
    }
}

pub struct NativeProcessor;
impl ImageDecoder for NativeProcessor {
    const PROVIDERS: &'static [&'static str] = &["onnx_cpu", "onnx_cuda"];
}

#[cfg(test)]
mod tests;
