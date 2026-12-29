//! Folders and files that are opened by their handles, so nobody can put another one in between.
use super::*;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct EntryId(u64, [u8; 16]);
pub(super) struct Attributes {
    pub(super) id: EntryId,
    basic: FILE_BASIC_INFO,
    standard: FILE_STANDARD_INFO,
}
impl Attributes {
    pub(super) fn read(file: &File, directory: bool) -> Result<Self> {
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
pub(super) fn query<T>(handle: HANDLE, class: FILE_INFO_BY_HANDLE_CLASS) -> Result<T> {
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
        return Err(crate::base::error::filesystem(
            std::io::Error::from_raw_os_error(code as i32),
        ));
    }
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(refused());
    }
    // SAFETY: the successful call gave this function exclusive ownership of a new handle.
    Ok(Some(unsafe { File::from_raw_handle(handle) }))
}
#[derive(Clone)]
pub(super) struct Node {
    pub(super) name: OsString,
    pub(super) handle: Arc<File>,
    pub(super) id: EntryId,
}
pub struct Directory {
    pub(super) root: Arc<File>,
    nodes: Vec<Node>,
}
impl Directory {
    fn open_parts(root: &str, names: &[&str], create: bool) -> Result<Self> {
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
        for name in names {
            directory.push(OsStr::new(name), create, false)?;
        }
        directory.verify()?;
        Ok(directory)
    }
    pub(super) fn handle(&self) -> &File {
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
            (*info).RootDirectory = self.handle().as_raw_handle();
            (*info).FileNameLength = length as u32;
            std::ptr::copy_nonoverlapping(
                target_units.as_ptr(),
                info.cast::<u8>().add(offset).cast(),
                target_units.len(),
            );
        }
        // The older class has a truth value in the place of the flags, which is the lowest one here.
        let rename = |class, flags| {
            // SAFETY: the storage above holds the whole request, and the handle stays open.
            unsafe {
                (*info).Anonymous.Flags = flags;
                NtSetInformationFile(
                    file.as_raw_handle(),
                    &mut IO_STATUS_BLOCK::default(),
                    info.cast(),
                    bytes as u32,
                    class,
                ) >= 0
            }
        };
        let replace = if replace {
            FILE_RENAME_REPLACE_IF_EXISTS
        } else {
            0
        };
        // Another program may read the file that is replaced. It goes on with the one before.
        // Not every file system knows that.
        if !rename(
            FileRenameInformationEx,
            replace | FILE_RENAME_POSIX_SEMANTICS,
        ) && !rename(FileRenameInformation, replace)
        {
            return Err(refused());
        }
        file.sync_all().map_err(crate::base::error::filesystem)
    }
}
impl PrivateDirectory for Directory {
    type Stamp = FileStamp;
    fn open(path: &Path, create: bool) -> Result<Self> {
        let (root, names) = drive_path(path)?;
        Self::open_parts(root, &names, create)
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
