//! Keeping the key of this computer with the account of its owner.
use super::*;

/// Windows gives the key of the connection back only with the words that it was kept with.
pub(super) const FORMER_TOKEN_CONTEXT: &[u8] = b"Scrapper.Windows.Chromium.enrollment.v1";
pub(super) fn crypt(bytes: &[u8], context: &[u8], protect: bool) -> Result<Vec<u8>> {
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
/// DPAPI for the current user. The app keeps other secrets in its own store.
pub struct DataProtection;
impl DataProtection {
    /// A key that a version before 0.00.14 kept.
    pub fn reveal_former(protected: &[u8]) -> Result<Vec<u8>> {
        crypt(protected, FORMER_TOKEN_CONTEXT, false)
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
