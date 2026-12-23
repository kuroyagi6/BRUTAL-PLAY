//! Windows DPAPI in place of Electron's safeStorage.
//!
//! CryptProtectData with CurrentUser scope (no CRYPTPROTECT_LOCAL_MACHINE): the
//! blob only decrypts for this Windows account on this machine, so a copied
//! store file is useless elsewhere — the same guarantee safeStorage gave.
//! Electron's safeStorage format (an AES-GCM blob keyed from Chromium's Local
//! State) is NOT read here; users who connected under Electron reconnect once.
//!
//! The functions are injected through `Vault` so tests can exercise the
//! "no secure storage" path that Electron handled (refuse to write, read as
//! empty, report `encryptionAvailable: false`).

/// App-specific secondary entropy: another program running as the same user
/// can't unwrap the blob with a bare CryptUnprotectData call.
#[cfg(windows)]
const ENTROPY: &[u8] = b"BRUTAL // google-drive-auth";

#[derive(Clone, Copy)]
pub(crate) struct Vault {
    pub available: fn() -> bool,
    pub protect: fn(&[u8]) -> Result<Vec<u8>, String>,
    pub unprotect: fn(&[u8]) -> Result<Vec<u8>, String>,
}

impl Vault {
    pub(crate) fn dpapi() -> Self {
        Self { available: dpapi_available, protect, unprotect }
    }
}

/// `safeStorage.isEncryptionAvailable()`: probed once with a real round-trip.
fn dpapi_available() -> bool {
    static PROBE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PROBE.get_or_init(|| {
        const SAMPLE: &[u8] = b"brutal-dpapi-probe";
        protect(SAMPLE).and_then(|c| unprotect(&c)).is_ok_and(|p| p == SAMPLE)
    })
}

#[cfg(windows)]
mod win {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    fn blob(data: &[u8]) -> Result<CRYPT_INTEGER_BLOB, String> {
        let len = u32::try_from(data.len()).map_err(|_| "DPAPI input too large".to_string())?;
        // DPAPI only reads the input blob; the *mut is the C signature.
        Ok(CRYPT_INTEGER_BLOB { cbData: len, pbData: data.as_ptr().cast_mut() })
    }

    /// Copy DPAPI's LocalAlloc'd output, wipe it, and free it.
    ///
    /// # Safety
    /// `out` must be a blob DPAPI just filled on success.
    unsafe fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if out.pbData.is_null() {
            return Vec::new();
        }
        let len = out.cbData as usize;
        let bytes = std::slice::from_raw_parts(out.pbData, len).to_vec();
        std::ptr::write_bytes(out.pbData, 0, len);
        LocalFree(out.pbData.cast());
        bytes
    }

    pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob(data)?;
        let entropy = blob(super::ENTROPY)?;
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        // SAFETY: every pointer is valid for the call; flags forbid any UI.
        let ok = unsafe {
            CryptProtectData(&input, null(), &entropy, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            return Err(format!("CryptProtectData failed: {}", std::io::Error::last_os_error()));
        }
        // SAFETY: success means `out` is a LocalAlloc'd buffer we now own.
        Ok(unsafe { take(out) })
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob(data)?;
        let entropy = blob(super::ENTROPY)?;
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        // SAFETY: as above; the description out-param is not requested.
        let ok = unsafe {
            CryptUnprotectData(&input, null_mut(), &entropy, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            return Err(format!("CryptUnprotectData failed: {}", std::io::Error::last_os_error()));
        }
        // SAFETY: as above.
        Ok(unsafe { take(out) })
    }
}

#[cfg(windows)]
pub(crate) use win::{protect, unprotect};

#[cfg(not(windows))]
pub(crate) fn protect(_: &[u8]) -> Result<Vec<u8>, String> {
    Err("DPAPI is only available on Windows".into())
}

#[cfg(not(windows))]
pub(crate) fn unprotect(_: &[u8]) -> Result<Vec<u8>, String> {
    Err("DPAPI is only available on Windows".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip() {
        let secret = br#"{"clientId":"id","refreshToken":"1//not-a-real-token"}"#;
        let sealed = protect(secret).expect("protect");
        assert_ne!(&sealed[..], &secret[..]);
        assert!(
            !sealed.windows(12).any(|w| w == b"refreshToken"),
            "plaintext must not survive in the blob"
        );
        assert_eq!(unprotect(&sealed).expect("unprotect"), secret);
    }

    #[test]
    fn dpapi_is_not_deterministic() {
        // Fresh salt per call: two seals of one value differ but both open.
        let a = protect(b"same").unwrap();
        let b = protect(b"same").unwrap();
        assert_ne!(a, b);
        assert_eq!(unprotect(&a).unwrap(), b"same");
        assert_eq!(unprotect(&b).unwrap(), b"same");
    }

    #[test]
    fn dpapi_rejects_tampered_and_garbage() {
        let mut sealed = protect(b"payload").unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 0xff;
        assert!(unprotect(&sealed).is_err());
        assert!(unprotect(b"not a dpapi blob").is_err());
        assert!(unprotect(b"").is_err());
    }

    #[test]
    fn dpapi_round_trips_empty_and_large() {
        assert_eq!(unprotect(&protect(b"").unwrap()).unwrap(), b"");
        let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        assert_eq!(unprotect(&protect(&big).unwrap()).unwrap(), big);
    }

    #[test]
    fn dpapi_probe_reports_available() {
        assert!((Vault::dpapi().available)());
    }
}
