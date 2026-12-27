//! Windows filesystem and credential boundary. Native handles remain owned throughout I/O.
#![allow(unsafe_code)]
mod gauges;
use super::{FileLock, ImageDecoder, KeepAwake, KeyStore, Platform, PrivateDirectory, Stamp};
use crate::error::{Error, Kind, Result};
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
            FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT,
            FILE_WRITE_THROUGH, FileRenameInformation, NtCreateFile, NtSetInformationFile,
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
            LOCKFILE_FAIL_IMMEDIATELY, LockFileEx, OPEN_EXISTING, SetFileInformationByHandle,
            UnlockFileEx,
        },
        System::{
            IO::{IO_STATUS_BLOCK, OVERLAPPED},
            Power::{PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest},
            Threading::{
                GetCurrentProcess, OpenProcessToken, POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                REASON_CONTEXT, REASON_CONTEXT_0,
            },
            WindowsProgramming::QueryUnbiasedInterruptTime,
        },
    },
};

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

fn drive_path(path: &Path) -> Result<(&str, &str)> {
    let path = path.to_str().ok_or_else(refused)?;
    let root_length = if path.starts_with(r"\\?\") { 7 } else { 3 };
    let root = path.get(..root_length).ok_or_else(refused)?;
    let drive = &root.as_bytes()[root_length - 3..];
    if !drive[0].is_ascii_alphabetic() || drive[1..] != *b":\\" {
        return Err(refused());
    }
    let tail = &path[root_length..];
    if !tail.is_empty() {
        for name in tail.split('\\') {
            component(OsStr::new(name))?;
        }
    }
    Ok((root, tail))
}

pub fn absolute(path: &Path) -> Result<()> {
    drive_path(path).map(|_| ())
}

struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the Win32 calls returning these allocations require LocalFree.
            unsafe { LocalFree(self.0) };
        }
    }
}

struct Identity(Vec<usize>);
impl Identity {
    fn current() -> Result<Self> {
        let mut token = null_mut();
        // SAFETY: token is a valid output pointer; the process pseudo-handle is borrowed.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(refused());
        }
        // SAFETY: OpenProcessToken returned a new owned handle.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut len = 0;
        // SAFETY: null buffer with length zero requests the required byte size.
        unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut len) };
        if len < size_of::<TOKEN_USER>() as u32 || len > 4096 {
            return Err(refused());
        }
        let mut data = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
        // SAFETY: data is aligned, writable, and sized for the reported TokenUser length.
        if unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                data.as_mut_ptr().cast(),
                len,
                &mut len,
            )
        } == 0
        {
            return Err(refused());
        }
        Ok(Self(data))
    }
    fn sid(&self) -> PSID {
        // SAFETY: this aligned allocation retains the successfully read TOKEN_USER.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
    fn descriptor(&self, directory: bool) -> Result<Local> {
        let mut text = null_mut();
        // SAFETY: sid points into our TokenUser allocation, and text is an output pointer.
        if unsafe { ConvertSidToStringSidW(self.sid(), &mut text) } == 0 || text.is_null() {
            return Err(refused());
        }
        let _text = Local(text.cast());
        let mut len = 0;
        // SAFETY: the API returns a valid nul-terminated UTF-16 SID string.
        while len < 256 && unsafe { *text.add(len) } != 0 {
            len += 1;
        }
        if len == 256 {
            return Err(refused());
        }
        // SAFETY: the bounded loop identified the valid string extent.
        let sid = String::from_utf16(unsafe { std::slice::from_raw_parts(text, len) })
            .map_err(|_| refused())?;
        let inheritance = if directory { "OICI" } else { "" };
        let sddl = format!("O:{sid}D:P(A;{inheritance};FA;;;{sid})(A;{inheritance};FA;;;SY)\0")
            .encode_utf16()
            .collect::<Vec<_>>();
        let mut result = Local(null_mut());
        // SAFETY: sddl is nul-terminated and the output descriptor is owned by Local.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut result.0,
                null_mut(),
            )
        } == 0
            || result.0.is_null()
        {
            return Err(refused());
        }
        Ok(result)
    }
    fn verify(&self, file: &File) -> Result<()> {
        let mut owner = null_mut();
        let mut dacl: *mut ACL = null_mut();
        let mut descriptor = Local(null_mut());
        // SAFETY: all requested output pointers are valid and the file handle remains open.
        let status = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut descriptor.0,
            )
        };
        if status != 0 || owner.is_null() || dacl.is_null() || descriptor.0.is_null() {
            return Err(refused());
        }
        // SAFETY: GetSecurityInfo returned pointers into the retained descriptor.
        let count = unsafe { (*dacl).AceCount };
        if unsafe { EqualSid(owner, self.sid()) } == 0 || !(1..=32).contains(&count) {
            return Err(refused());
        }
        let mut owner_access = false;
        for index in 0..count {
            let mut ace = null_mut();
            // SAFETY: GetAce bounds-checks the index in this retained ACL.
            if unsafe { GetAce(dacl, u32::from(index), &mut ace) } == 0 || ace.is_null() {
                return Err(refused());
            }
            // SAFETY: a returned ACE starts with an ACE_HEADER.
            let header = unsafe { &*ace.cast::<ACE_HEADER>() };
            // ACCESS_ALLOWED_ACE_TYPE is zero. Refuse other layouts instead of misreading a SID.
            if header.AceType != 0
                || usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>() + 4
            {
                return Err(refused());
            }
            // SAFETY: the ACE type and its minimum size establish the SidStart field.
            let sid =
                unsafe { std::ptr::addr_of_mut!((*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart) }
                    .cast();
            // SAFETY: both SIDs belong to validated Windows security objects.
            if unsafe { EqualSid(sid, self.sid()) } != 0 {
                owner_access = true;
            } else if unsafe { IsWellKnownSid(sid, WinLocalSystemSid) } == 0 {
                return Err(refused());
            }
        }
        owner_access.then_some(()).ok_or_else(refused)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct EntryId(u64, [u8; 16]);
struct Attributes {
    id: EntryId,
    basic: FILE_BASIC_INFO,
    standard: FILE_STANDARD_INFO,
}
impl Attributes {
    fn read(file: &File, directory: bool) -> Result<Self> {
        let handle = file.as_raw_handle();
        // SAFETY: the handle remains owned by file.
        if unsafe { GetFileType(handle) } != FILE_TYPE_DISK {
            return Err(refused());
        }
        let tags: FILE_ATTRIBUTE_TAG_INFO = query(handle, FileAttributeTagInfo)?;
        let standard: FILE_STANDARD_INFO = query(handle, FileStandardInfo)?;
        if (tags.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
            || tags.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || standard.Directory != directory
            || standard.DeletePending
            || (!directory && standard.NumberOfLinks != 1)
            || standard.EndOfFile < 0
        {
            return Err(refused());
        }
        let id: FILE_ID_INFO = query(handle, FileIdInfo)?;
        Ok(Self {
            id: EntryId(id.VolumeSerialNumber, id.FileId.Identifier),
            basic: query(handle, FileBasicInfo)?,
            standard,
        })
    }
}

fn query<T>(handle: HANDLE, class: FILE_INFO_BY_HANDLE_CLASS) -> Result<T> {
    let mut value = MaybeUninit::<T>::uninit();
    // SAFETY: callers use the matching initialized output structure for each class.
    if unsafe {
        GetFileInformationByHandleEx(
            handle,
            class,
            value.as_mut_ptr().cast(),
            size_of::<T>() as u32,
        )
    } == 0
    {
        return Err(refused());
    }
    // SAFETY: a successful query wrote the requested structure.
    Ok(unsafe { value.assume_init() })
}

fn relative(
    parent: &File,
    name: &OsStr,
    access: u32,
    directory: Option<bool>,
    disposition: u32,
    security: Option<&Local>,
) -> Result<Option<File>> {
    let mut name = component(name)?;
    let length = (name.len() * 2) as u16;
    let counted = UNICODE_STRING {
        Length: length,
        MaximumLength: length,
        Buffer: name.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &counted,
        Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        SecurityDescriptor: security.map_or(null(), |sd| sd.0.cast()),
        SecurityQualityOfService: null(),
    };
    let kind = match directory {
        Some(true) => FILE_DIRECTORY_FILE,
        Some(false) => FILE_NON_DIRECTORY_FILE,
        None => 0,
    };
    let write_through = if disposition != FILE_OPEN || access == PRIVATE_FILE_ACCESS {
        FILE_WRITE_THROUGH
    } else {
        0
    };
    let mut status = IO_STATUS_BLOCK::default();
    let mut handle = null_mut();
    // SAFETY: handles and counted UTF-16 buffer remain live, and creation is synchronized.
    let result = unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut status,
            null(),
            FILE_ATTRIBUTE_NORMAL,
            SHARE,
            disposition,
            kind | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT | write_through,
            null(),
            0,
        )
    };
    if matches!(
        result,
        STATUS_OBJECT_NAME_NOT_FOUND | STATUS_OBJECT_PATH_NOT_FOUND | STATUS_NO_SUCH_FILE
    ) {
        return Ok(None);
    }
    if result < 0 {
        // SAFETY: only translates the status, so that a full disk is told as one.
        let code = unsafe { RtlNtStatusToDosError(result) };
        return Err(crate::error::filesystem(std::io::Error::from_raw_os_error(
            code as i32,
        )));
    }
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(refused());
    }
    // SAFETY: the successful call gave this function exclusive ownership of a new handle.
    Ok(Some(unsafe { File::from_raw_handle(handle) }))
}

#[derive(Clone)]
struct Node {
    name: OsString,
    handle: Arc<File>,
    id: EntryId,
}
pub struct Directory {
    root: Arc<File>,
    nodes: Vec<Node>,
}
impl Directory {
    fn open_parts(root: &str, tail: &str, create: bool) -> Result<Self> {
        let root = root.encode_utf16().chain([0]).collect::<Vec<_>>();
        // SAFETY: the root is a nul-terminated, validated drive root.
        let handle = unsafe {
            CreateFileW(
                root.as_ptr(),
                FILE_GENERIC_READ,
                SHARE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(refused());
        }
        // SAFETY: CreateFileW returned a new owned handle.
        let root = Arc::new(unsafe { File::from_raw_handle(handle) });
        Attributes::read(&root, true)?;
        let mut directory = Self {
            root,
            nodes: Vec::new(),
        };
        if !tail.is_empty() {
            for name in tail.split('\\').map(OsStr::new) {
                directory.push(name, create, false)?;
            }
        }
        directory.verify()?;
        Ok(directory)
    }
    fn handle(&self) -> &File {
        self.nodes
            .last()
            .map_or(self.root.as_ref(), |node| node.handle.as_ref())
    }
    fn push(&mut self, name: &OsStr, create: bool, exclusive: bool) -> Result<()> {
        let file = if exclusive {
            None
        } else {
            relative(
                self.handle(),
                name,
                FILE_GENERIC_READ,
                Some(true),
                FILE_OPEN,
                None,
            )?
        };
        let file = match file {
            Some(file) => file,
            None if create => {
                let owner = Identity::current()?;
                let acl = owner.descriptor(true)?;
                let file = relative(
                    self.handle(),
                    name,
                    FILE_GENERIC_READ,
                    Some(true),
                    FILE_CREATE,
                    Some(&acl),
                )?
                .ok_or_else(refused)?;
                owner.verify(&file)?;
                file
            }
            None => return Err(refused()),
        };
        let id = Attributes::read(&file, true)?.id;
        self.nodes.push(Node {
            name: name.to_owned(),
            handle: Arc::new(file),
            id,
        });
        Ok(())
    }
    fn create_owned_file(&self, name: &OsStr) -> Result<File> {
        self.verify()?;
        let identity = Identity::current()?;
        let security = identity.descriptor(false)?;
        let file = relative(
            self.handle(),
            name,
            PRIVATE_FILE_ACCESS,
            Some(false),
            FILE_CREATE,
            Some(&security),
        )?
        .ok_or_else(refused)?;
        self.verify_file(name, &file, false)?;
        identity.verify(&file)?;
        Ok(file)
    }
    fn remove_entry(&self, name: &OsStr, entry: &File, directory: bool) -> Result<()> {
        self.verify()?;
        let current = relative(
            self.handle(),
            name,
            FILE_GENERIC_READ | DELETE,
            Some(directory),
            FILE_OPEN,
            None,
        )?
        .ok_or_else(refused)?;
        if Attributes::read(&current, directory)?.id != Attributes::read(entry, directory)?.id {
            return Err(refused());
        }
        let identity = Identity::current()?;
        identity.verify(&current)?;
        let info = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
        };
        // SAFETY: current is the verified entry, opened with DELETE and correct info layout.
        if unsafe {
            SetFileInformationByHandle(
                current.as_raw_handle(),
                FileDispositionInfoEx,
                (&raw const info).cast(),
                size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
            )
        } == 0
        {
            return Err(refused());
        }
        drop(current);
        if self.exists(name)? {
            return Err(refused());
        }
        self.verify()
    }
    fn rename_bound(&self, file: &File, target: &OsStr, replace: bool) -> Result<()> {
        let target_units = component(target)?;
        let length = target_units.len() * 2;
        // Use the native rename class to retain the destination directory handle.
        let offset = offset_of!(FILE_RENAME_INFORMATION, FileName);
        let bytes = size_of::<FILE_RENAME_INFORMATION>() + length;
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        // SAFETY: the storage is aligned and large enough for the fixed header and UTF-16 tail.
        unsafe {
            (*info).Anonymous.ReplaceIfExists = replace;
            (*info).RootDirectory = self.handle().as_raw_handle();
            (*info).FileNameLength = length as u32;
            std::ptr::copy_nonoverlapping(
                target_units.as_ptr(),
                info.cast::<u8>().add(offset).cast(),
                target_units.len(),
            );
            if NtSetInformationFile(
                file.as_raw_handle(),
                &mut IO_STATUS_BLOCK::default(),
                info.cast(),
                bytes as u32,
                FileRenameInformation,
            ) < 0
            {
                return Err(refused());
            }
        }
        file.sync_all().map_err(crate::error::filesystem)
    }
}
impl PrivateDirectory for Directory {
    type Stamp = FileStamp;
    fn open(path: &Path, create: bool) -> Result<Self> {
        let (root, tail) = drive_path(path)?;
        Self::open_parts(root, tail, create)
    }
    fn child(&self, name: &OsStr, create: bool) -> Result<Self> {
        self.private()?;
        let mut child = Self {
            root: self.root.clone(),
            nodes: self.nodes.clone(),
        };
        child.push(name, create, create)?;
        child.private()?;
        Ok(child)
    }
    fn verify(&self) -> Result<()> {
        let mut parent = self.root.as_ref();
        Attributes::read(parent, true)?;
        for node in &self.nodes {
            let visible = relative(
                parent,
                &node.name,
                FILE_GENERIC_READ,
                Some(true),
                FILE_OPEN,
                None,
            )?
            .ok_or_else(refused)?;
            if Attributes::read(&visible, true)?.id != node.id
                || Attributes::read(&node.handle, true)?.id != node.id
            {
                return Err(refused());
            }
            parent = node.handle.as_ref();
        }
        Ok(())
    }
    fn private(&self) -> Result<()> {
        self.verify()?;
        Identity::current()?.verify(self.handle())
    }
    fn exact_private_directory(&self) -> Result<bool> {
        self.private()?;
        Ok(true)
    }
    fn entries(&self, maximum: usize) -> Result<Vec<OsString>> {
        self.verify()?;
        let mut parent = self.root.as_ref();
        let (node, ancestors) = self.nodes.split_last().ok_or_else(refused)?;
        if let Some(parent_node) = ancestors.last() {
            parent = parent_node.handle.as_ref();
        }
        let directory = relative(
            parent,
            &node.name,
            FILE_GENERIC_READ,
            Some(true),
            FILE_OPEN,
            None,
        )?
        .ok_or_else(refused)?;
        if Attributes::read(&directory, true)?.id != node.id {
            return Err(refused());
        }
        let mut buffer = vec![0u64; 8192];
        let mut class = FileFullDirectoryRestartInfo;
        let mut names = Vec::new();
        let mut pages = 0usize;
        loop {
            if pages > maximum.saturating_add(2) {
                return Err(refused());
            }
            pages += 1;
            // SAFETY: buffer is aligned and writable for the advertised byte size.
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    directory.as_raw_handle(),
                    class,
                    buffer.as_mut_ptr().cast(),
                    (buffer.len() * size_of::<u64>()) as u32,
                )
            };
            if ok == 0 {
                if std::io::Error::last_os_error().raw_os_error()
                    == Some(ERROR_NO_MORE_FILES as i32)
                {
                    break;
                }
                return Err(refused());
            }
            class = FileFullDirectoryInfo;
            // SAFETY: reinterpreting initialized aligned integer storage as bytes is valid.
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    buffer.as_ptr().cast::<u8>(),
                    buffer.len() * size_of::<u64>(),
                )
            };
            let mut offset = 0usize;
            loop {
                let header = offset_of!(FILE_FULL_DIR_INFO, FileName);
                let record = bytes.get(offset..).ok_or_else(refused)?;
                if record.len() < header {
                    return Err(refused());
                }
                let u32_at = |index: usize| {
                    u32::from_le_bytes(
                        record[index..index + 4]
                            .try_into()
                            .expect("directory record header was checked"),
                    ) as usize
                };
                let next = u32_at(offset_of!(FILE_FULL_DIR_INFO, NextEntryOffset));
                let length = u32_at(offset_of!(FILE_FULL_DIR_INFO, FileNameLength));
                let end = header.checked_add(length).ok_or_else(refused)?;
                if length == 0
                    || length > 510
                    || length % 2 != 0
                    || end > record.len()
                    || (next != 0 && !(end..=record.len()).contains(&next))
                {
                    return Err(refused());
                }
                let units = record[header..end]
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect::<Vec<_>>();
                let name = OsString::from_wide(&units);
                if name != "." && name != ".." {
                    if names.len() >= maximum {
                        return Err(Error::new(Kind::Validation));
                    }
                    names.push(name);
                }
                if next == 0 {
                    break;
                }
                offset += next;
            }
        }
        self.verify()?;
        Ok(names)
    }
    fn exists(&self, name: &OsStr) -> Result<bool> {
        self.verify()?;
        Ok(relative(
            self.handle(),
            name,
            FILE_GENERIC_READ,
            None,
            FILE_OPEN,
            None,
        )?
        .is_some())
    }
    fn open_file(&self, name: &OsStr, create: bool, private: bool) -> Result<File> {
        self.verify()?;
        if create && !private {
            return Err(refused());
        }
        let identity = private.then(Identity::current).transpose()?;
        let security = if create {
            Some(identity.as_ref().ok_or_else(refused)?.descriptor(false)?)
        } else {
            None
        };
        let file = relative(
            self.handle(),
            name,
            if private {
                PRIVATE_FILE_ACCESS
            } else {
                FILE_GENERIC_READ
            },
            Some(false),
            if create { FILE_OPEN_IF } else { FILE_OPEN },
            security.as_ref(),
        )?
        .ok_or_else(refused)?;
        self.verify_file(name, &file, private)?;
        Ok(file)
    }
    fn create_file(&self, name: &OsStr) -> Result<File> {
        self.private()?;
        self.create_owned_file(name)
    }
    fn binds(&self, name: &OsStr, file: &File, private: bool) -> Result<bool> {
        self.verify()?;
        let visible = relative(
            self.handle(),
            name,
            FILE_GENERIC_READ,
            Some(false),
            FILE_OPEN,
            None,
        )?
        .ok_or_else(refused)?;
        if Attributes::read(file, false)?.id != Attributes::read(&visible, false)?.id {
            return Ok(false);
        }
        if private {
            let identity = Identity::current()?;
            identity.verify(self.handle())?;
            identity.verify(file)?;
        }
        self.verify()?;
        Ok(true)
    }
    fn sync(&self) -> Result<()> {
        // Windows flushes the write-through file handle in rename_file. Directory
        // handles are retained for identity, not treated as POSIX directory fsync.
        self.private()
    }
    fn remove(&self, name: &OsStr) -> Result<()> {
        let file = self.open_file(name, false, true)?;
        self.remove_file(name, &file)
    }
    fn remove_file(&self, name: &OsStr, file: &File) -> Result<()> {
        self.verify_file(name, file, true)?;
        self.remove_entry(name, file, false)
    }
    fn remove_directory(&self, name: &OsStr, directory: &Self) -> Result<()> {
        self.private()?;
        directory.private()?;
        self.remove_entry(name, directory.handle(), true)
    }
    fn rename_file(
        &self,
        name: &OsStr,
        file: &File,
        destination: &Self,
        target: &OsStr,
        replace: bool,
    ) -> Result<()> {
        self.verify_file(name, file, true)?;
        destination.private()?;
        destination.rename_bound(file, target, replace)?;
        destination.verify_file(target, file, true)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct FileStamp(EntryId, u64, i64, i64);
impl Stamp for FileStamp {
    fn of(file: &File) -> Result<Self> {
        let info = Attributes::read(file, false)?;
        Ok(Self(
            info.id,
            info.standard.EndOfFile as u64,
            info.basic.LastWriteTime,
            info.basic.ChangeTime,
        ))
    }
    fn length(self) -> u64 {
        self.1
    }
}

pub struct NativeLock(File);
impl FileLock for NativeLock {
    fn file(&self) -> &File {
        &self.0
    }
    fn acquire(file: File, wait: Duration) -> Result<Self> {
        let end = Instant::now() + wait;
        loop {
            let mut offset = OVERLAPPED::default();
            // SAFETY: offset is a local zero-initialized range, file is synchronous, and the call cannot wait.
            if unsafe {
                LockFileEx(
                    file.as_raw_handle(),
                    LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                    0,
                    1,
                    0,
                    &mut offset,
                )
            } != 0
            {
                return Ok(Self(file));
            }
            if std::io::Error::last_os_error().raw_os_error() != Some(ERROR_LOCK_VIOLATION as i32)
                || Instant::now() >= end
            {
                return Err(Error::new(Kind::Busy));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
impl Drop for NativeLock {
    fn drop(&mut self) {
        let mut offset = OVERLAPPED::default();
        // SAFETY: this is the same live handle and range used by acquire.
        unsafe { UnlockFileEx(self.0.as_raw_handle(), 0, 1, 0, &mut offset) };
    }
}

fn crypt(bytes: &[u8], context: &[u8], protect: bool) -> Result<Vec<u8>> {
    if bytes.is_empty()
        || bytes.len()
            > if protect {
                TOKEN_LIMIT
            } else {
                TOKEN_LIMIT * 2
            }
    {
        return Err(refused());
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: context.len() as u32,
        pbData: context.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: DPAPI reads the borrowed input/entropy and allocates the output.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &input,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    let _allocation = Local(output.pbData.cast());
    if ok == 0
        || output.pbData.is_null()
        || output.cbData == 0
        || output.cbData as usize
            > if protect {
                TOKEN_LIMIT * 2
            } else {
                TOKEN_LIMIT
            }
    {
        return Err(refused());
    }
    // SAFETY: success binds output.pbData to exactly output.cbData allocated bytes.
    let value =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    if !protect {
        // SAFETY: this result buffer is exclusively owned and no longer needed.
        for index in 0..output.cbData as usize {
            unsafe { std::ptr::write_volatile(output.pbData.add(index), 0) };
        }
    }
    Ok(value)
}

pub struct Windows;
impl Platform for Windows {
    type Directory = Directory;
    type Lock = NativeLock;
    type Keys = DataProtection;
    type Decoder = NativeProcessor;
    type Awake = PowerRequest;
    type Gauges = gauges::Counters;
    type Beside = super::NotYet;
    const CAPABILITIES_ADDED: &'static [&'static str] = &[
        "claim_conflict_reasons",
        "covered_posts_contracts",
        "post_skip_contracts",
        "pace_contracts",
        muselens_core::contracts::updates::CAPABILITY,
    ];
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

/// DPAPI for the current user. The app keeps other secrets in its own store.
pub struct DataProtection;
impl DataProtection {
    /// A key that a version before 0.00.14 kept.
    pub fn reveal_former(protected: &[u8]) -> Result<Vec<u8>> {
        crypt(protected, crate::former::FORMER_TOKEN_CONTEXT, false)
    }
}
impl KeyStore for DataProtection {
    const MAXIMUM: usize = 16384;
    fn protect(key: &[u8]) -> Result<Vec<u8>> {
        crypt(key, TOKEN_CONTEXT, true)
    }
    fn reveal(protected: Vec<u8>) -> Result<Vec<u8>> {
        crypt(&protected, TOKEN_CONTEXT, false).or_else(|_| Self::reveal_former(&protected))
    }
    fn stored(_: &str, _: &str) -> Result<Vec<u8>> {
        Err(refused())
    }
    fn store(_: &str, _: &str, _: &[u8]) -> Result<()> {
        Err(refused())
    }
}

pub struct NativeProcessor;
impl ImageDecoder for NativeProcessor {
    const PROVIDERS: &'static [&'static str] = &["onnx_cpu", "onnx_cuda"];
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_share_of_another_computer_is_never_opened() {
        for share in [
            r"\\host\share",
            r"\\host\사진\日本",
            r"\\?\UNC\host\share",
            r"\\.\pipe",
        ] {
            let share = std::path::Path::new(share);
            assert!(super::absolute(share).is_err());
            assert!(super::Directory::open(share, false).is_err());
        }
    }
    use super::*;
    use crate::{
        bootstrap::{atomic_private, private_directory, read_regular},
        journal::StateLock,
    };

    #[test]
    fn windows_storage_reopens_and_refuses_foreign_file_identities() {
        let root = tempfile::tempdir().unwrap();
        let root_path = root.path().canonicalize().unwrap();
        let state = root_path.join("State");
        private_directory(&state, true).unwrap();
        let current = state.join("current.json");
        atomic_private(&current, b"first", false).unwrap();
        assert!(atomic_private(&current, b"collision", false).is_err());
        assert_eq!(read_regular(&current, 64, true).unwrap(), b"first");
        atomic_private(&current, b"replacement", true).unwrap();
        assert_eq!(read_regular(&current, 64, true).unwrap(), b"replacement");
        let hard_link = state.join("other.json");
        std::fs::hard_link(&current, &hard_link).unwrap();
        assert!(read_regular(&current, 64, true).is_err());
        std::fs::remove_file(&hard_link).unwrap();
        let directory = Directory::open(&state, false).unwrap();
        let held = directory
            .open_file(OsStr::new("current.json"), false, true)
            .unwrap();
        std::fs::rename(&current, state.join("displaced.json")).unwrap();
        atomic_private(&current, b"new identity", false).unwrap();
        assert!(
            directory
                .verify_file(OsStr::new("current.json"), &held, true)
                .is_err()
        );
        assert!(
            directory
                .remove_file(OsStr::new("current.json"), &held)
                .is_err()
        );
        assert_eq!(read_regular(&current, 64, true).unwrap(), b"new identity");
        assert_eq!(directory.entries(2).unwrap().len(), 2);
        assert!(directory.entries(1).is_err());
    }

    #[test]
    fn windows_private_locks_dpapi_and_export_keep_exclusive_ownership() {
        let root = tempfile::tempdir().unwrap();
        let root_path = root.path().canonicalize().unwrap();
        let state = root_path.join("State");
        private_directory(&state, true).unwrap();
        let lock_path = state.join("campaign-run.lock");
        let owner = StateLock::acquire(&lock_path, true, Duration::ZERO).unwrap();
        assert!(StateLock::acquire(&lock_path, false, Duration::ZERO).is_err());
        drop(owner);
        StateLock::acquire(&lock_path, false, Duration::ZERO).unwrap();
        let credential = b"isolated fixture";
        let bytes = DataProtection::protect(credential).unwrap();
        assert!(
            !bytes
                .windows(credential.len())
                .any(|window| window == credential)
        );
        assert_eq!(DataProtection::reveal(bytes).unwrap(), credential);
        assert!(DataProtection::reveal(credential.to_vec()).is_err());

        // A connection from before 0.00.14 goes on, and is protected in the new way from then on.
        let former = crate::former::FORMER_TOKEN_CONTEXT;
        let bytes = crypt(credential, former, true).unwrap();
        assert_eq!(DataProtection::reveal(bytes.clone()).unwrap(), credential);
        let key = state.join("agent.token");
        atomic_private(&key, &bytes, false).unwrap();
        crate::former::protect_anew(&key);
        let anew = std::fs::read(&key).unwrap();
        assert!(crypt(&anew, former, false).is_err());
        assert_eq!(DataProtection::reveal(anew).unwrap(), credential);
    }
}
