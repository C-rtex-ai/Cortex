//! The secrets Cortex keeps on disk (the user token of `mcp.json`, the OAuth
//! secrets of `mcp_oauth.json`) are sealed with Windows DPAPI for the current
//! user (SEC-002). That keeps them from another account and from a copy of
//! the data directory; it does not stop a process of the same user, which is
//! why the user token is also off until the user turns it on.
//!
//! A sealed value is `dpapi:` and the blob in lowercase hex. Elsewhere than on
//! Windows there is no DPAPI: the value is kept as `plain:` and the value.

use std::io;

const SEALED: &str = "dpapi:";
#[cfg(not(windows))]
const PLAIN: &str = "plain:";

/// Separates Cortex's blobs from those of other programs of the same user.
#[cfg(windows)]
const ENTROPY: &[u8] = b"Cortex local secret";

/// `value`, sealed for the current user.
pub fn seal(value: &str) -> io::Result<String> {
    #[cfg(windows)]
    {
        let blob = windows::protect(value.as_bytes())?;
        Ok(format!("{SEALED}{}", hex(&blob)))
    }
    #[cfg(not(windows))]
    {
        Ok(format!("{PLAIN}{value}"))
    }
}

/// The value [`seal`] sealed. A value that is not sealed, or sealed by
/// another user or on another machine, is an error.
pub fn unseal(stored: &str) -> io::Result<String> {
    if let Some(blob) = stored.strip_prefix(SEALED) {
        #[cfg(windows)]
        {
            let blob = unhex(blob).ok_or_else(|| invalid("the sealed value is not hex"))?;
            let plain = windows::unprotect(&blob)?;
            return String::from_utf8(plain).map_err(|_| invalid("the sealed value is not text"));
        }
        #[cfg(not(windows))]
        {
            let _ = blob;
            return Err(invalid("a DPAPI value can only be opened on Windows"));
        }
    }
    #[cfg(not(windows))]
    if let Some(value) = stored.strip_prefix(PLAIN) {
        return Ok(value.to_owned());
    }
    Err(invalid("the value is not sealed"))
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[cfg(windows)]
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(windows)]
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    use super::ENTROPY;

    pub(super) fn protect(data: &[u8]) -> io::Result<Vec<u8>> {
        call(data, |input, entropy, output| {
            // SAFETY: `input` and `entropy` point at live slices for the call,
            // `output` at a blob the system fills and `call` frees.
            unsafe {
                CryptProtectData(
                    input,
                    ptr::null(),
                    entropy,
                    ptr::null(),
                    ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    output,
                )
            }
        })
    }

    pub(super) fn unprotect(data: &[u8]) -> io::Result<Vec<u8>> {
        call(data, |input, entropy, output| {
            // SAFETY: as in `protect`; no description is asked for.
            unsafe {
                CryptUnprotectData(
                    input,
                    ptr::null_mut(),
                    entropy,
                    ptr::null(),
                    ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    output,
                )
            }
        })
    }

    /// Runs one DPAPI call over `data` and copies out what it produced.
    fn call(
        data: &[u8],
        api: impl FnOnce(
            *const CRYPT_INTEGER_BLOB,
            *const CRYPT_INTEGER_BLOB,
            *mut CRYPT_INTEGER_BLOB,
        ) -> windows_sys::core::BOOL,
    ) -> io::Result<Vec<u8>> {
        let length = u32::try_from(data.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the value is too long"))?;
        let input = CRYPT_INTEGER_BLOB {
            cbData: length,
            pbData: data.as_ptr().cast_mut(),
        };
        let entropy = CRYPT_INTEGER_BLOB {
            cbData: ENTROPY.len() as u32,
            pbData: ENTROPY.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        if api(&input, &entropy, &mut output) == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: on success `output` holds `cbData` bytes the system
        // allocated with LocalAlloc; they are copied, then freed once.
        let bytes = unsafe {
            let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            bytes
        };
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn a_sealed_value_opens_to_itself_and_does_not_show_it() {
        let sealed = seal(TOKEN).unwrap();

        assert!(!sealed.contains(TOKEN), "{sealed}");
        assert_eq!(unseal(&sealed).unwrap(), TOKEN);
    }

    #[cfg(windows)]
    #[test]
    fn a_value_that_is_not_sealed_or_was_tampered_with_is_refused() {
        assert!(unseal(TOKEN).is_err());
        assert!(unseal("dpapi:zz").is_err());
        let mut sealed = seal(TOKEN).unwrap();
        let last = sealed.pop().unwrap();
        sealed.push(if last == '0' { '1' } else { '0' });
        assert!(unseal(&sealed).is_err());
    }
}
