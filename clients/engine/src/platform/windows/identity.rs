//! Who runs this program, and what only that account may open.
use super::*;

pub(super) struct Local(pub(super) *mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the Win32 calls returning these allocations require LocalFree.
            unsafe { LocalFree(self.0) };
        }
    }
}
pub(super) struct Identity(Vec<usize>);
impl Identity {
    pub(super) fn current() -> Result<Self> {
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
    /// As text, which only this user of this computer has.
    pub(super) fn name(&self) -> Result<String> {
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
        String::from_utf16(unsafe { std::slice::from_raw_parts(text, len) }).map_err(|_| refused())
    }
    pub(super) fn descriptor(&self, directory: bool) -> Result<Local> {
        let sid = self.name()?;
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
    pub(super) fn verify(&self, file: &File) -> Result<()> {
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
