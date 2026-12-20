//! Windows DPAPI (per-user scope): protects the vault key at rest for Windows Hello unlock.

use crate::VaultError;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData,
};
use windows::core::w;

/// SAFETY contract: `blob` must have been filled by a successful DPAPI call; its buffer is
/// copied out and then released with `LocalFree`.
unsafe fn take_blob(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if blob.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: DPAPI returned `cbData` valid bytes at `pbData`.
    let v = unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize) }.to_vec();
    // SAFETY: the buffer was allocated by DPAPI with LocalAlloc and is not used afterwards.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(blob.pbData as *mut _)));
    }
    v
}

pub fn protect(data: &[u8]) -> Result<Vec<u8>, VaultError> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` points to `data`, which outlives the call; `out` is a valid out-parameter.
    unsafe {
        CryptProtectData(&input, w!("Chrust"), None, None, None, 0, &mut out)
            .map_err(|e| VaultError::Crypto(format!("DPAPI protect: {e}")))?;
        Ok(take_blob(out))
    }
}

pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, VaultError> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`; the description out-parameter is not requested.
    unsafe {
        CryptUnprotectData(&input, None, None, None, None, 0, &mut out)
            .map_err(|e| VaultError::Crypto(format!("DPAPI unprotect: {e}")))?;
        Ok(take_blob(out))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dpapi_roundtrip() {
        let secret = [7u8; 32];
        let p = super::protect(&secret).unwrap();
        assert_ne!(&p[..], &secret[..]);
        assert_eq!(super::unprotect(&p).unwrap(), secret);
        let mut bad = p.clone();
        let n = bad.len() - 1;
        bad[n] ^= 1;
        assert!(super::unprotect(&bad).is_err());
    }
}
