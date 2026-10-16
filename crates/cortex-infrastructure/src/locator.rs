//! Where executables are, as Windows has them now (ADR 0015).
//!
//! A process keeps the `PATH` it started with. When a CLI's installer adds its
//! folder to the user's `PATH` while Cortex runs (winget, the Codex
//! installer), or when Cortex was started from an installer whose environment
//! was older, Cortex's own `PATH` misses it. [`SystemLocator`] also reads the
//! machine's and the user's `PATH` from the registry on every call, so a CLI
//! installed a moment ago is found without restarting Cortex or the computer.
//! Nothing is ever written to either `PATH`.

use std::path::PathBuf;

use cortex_domain::setup::{EnvironmentLocator, ExecutableLocator, KnownFolder};

/// The process `PATH`, then the machine's and the user's `PATH` as the
/// registry holds them now, without repeats; the known folders come from the
/// profile variables.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemLocator;

impl ExecutableLocator for SystemLocator {
    fn search_path(&self) -> Vec<PathBuf> {
        let mut dirs = EnvironmentLocator.search_path();
        dirs.extend(registry::current_path());
        dedupe(dirs)
    }

    fn known_folder(&self, folder: KnownFolder) -> Option<PathBuf> {
        EnvironmentLocator.known_folder(folder)
    }
}

/// `dirs` in order, each kept once. Windows paths compare without case and
/// without a trailing separator.
fn dedupe(dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    dirs.into_iter()
        .filter(|dir| {
            let key = dir
                .to_string_lossy()
                .trim_end_matches(['\\', '/'])
                .to_lowercase();
            seen.insert(key)
        })
        .collect()
}

#[cfg(windows)]
mod registry {
    //! The `Path` values Windows gives new processes: the machine's, then the
    //! user's, with `%VARIABLES%` expanded.

    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::ptr;

    use cortex_domain::setup::split_search_path;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ,
        RRF_RT_REG_SZ, RegGetValueW,
    };

    const MACHINE_ENVIRONMENT: &str =
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    const USER_ENVIRONMENT: &str = "Environment";
    /// A `Path` value larger than this is not read (Windows limits a
    /// variable to 32,767 characters).
    const MAX_VALUE_BYTES: u32 = 64 * 1024;

    pub(super) fn current_path() -> Vec<PathBuf> {
        [
            (HKEY_LOCAL_MACHINE, MACHINE_ENVIRONMENT),
            (HKEY_CURRENT_USER, USER_ENVIRONMENT),
        ]
        .into_iter()
        .filter_map(|(root, key)| read_path(root, key))
        .flat_map(|value| split_search_path(&expand(&value)))
        .collect()
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// The `Path` value of `key`, unexpanded; `None` when it is missing or
    /// cannot be read.
    fn read_path(root: HKEY, key: &str) -> Option<Vec<u16>> {
        let key = wide(key);
        let name = wide("Path");
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
        let mut size: u32 = 0;
        // SAFETY: valid null-terminated strings; a null buffer asks for the size.
        let status = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                flags,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS || size == 0 || size > MAX_VALUE_BYTES {
            return None;
        }
        let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
        let mut written = size;
        // SAFETY: `buffer` holds `written` bytes, as the call is told.
        let status = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                flags,
                ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut written,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        buffer.truncate((written as usize) / 2);
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        Some(buffer)
    }

    /// `value` with `%VARIABLES%` replaced from Cortex's environment; the
    /// value itself when expansion fails.
    fn expand(value: &[u16]) -> OsString {
        let source: Vec<u16> = value.iter().copied().chain([0]).collect();
        // SAFETY: a null buffer of size 0 asks for the size, in characters.
        let needed = unsafe { ExpandEnvironmentStringsW(source.as_ptr(), ptr::null_mut(), 0) };
        if needed == 0 || needed > MAX_VALUE_BYTES {
            return OsString::from_wide(value);
        }
        let mut buffer = vec![0u16; needed as usize];
        // SAFETY: `buffer` holds `needed` characters, as the call is told.
        let written =
            unsafe { ExpandEnvironmentStringsW(source.as_ptr(), buffer.as_mut_ptr(), needed) };
        if written == 0 || written > needed {
            return OsString::from_wide(value);
        }
        buffer.truncate(written as usize);
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        OsString::from_wide(&buffer)
    }

    #[cfg(test)]
    mod tests {
        use std::os::windows::ffi::OsStrExt;

        use super::*;

        #[test]
        fn variables_are_expanded_and_unknown_ones_kept() {
            let windir = std::env::var("SystemRoot").unwrap();
            let value: Vec<u16> =
                std::ffi::OsStr::new(r"%SystemRoot%\System32;%CORTEX_NO_SUCH_VARIABLE%\bin")
                    .encode_wide()
                    .collect();
            let expanded = expand(&value);
            assert_eq!(
                expanded.to_string_lossy(),
                format!(r"{windir}\System32;%CORTEX_NO_SUCH_VARIABLE%\bin")
            );
        }

        #[test]
        fn the_machine_path_is_read() {
            // Every Windows machine has System32 in its machine Path.
            let system32 = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32");
            let dirs = current_path();
            assert!(
                dirs.iter().any(|dir| dir
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&system32.to_string_lossy())),
                "{dirs:?}"
            );
        }
    }
}

#[cfg(not(windows))]
mod registry {
    //! Only Windows keeps a `PATH` outside the process environment.

    use std::path::PathBuf;

    pub(super) fn current_path() -> Vec<PathBuf> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_are_dropped_ignoring_case_and_trailing_separators() {
        let dirs = dedupe(vec![
            PathBuf::from(r"C:\Tools"),
            PathBuf::from(r"c:\tools\"),
            PathBuf::from(r"C:\Other"),
            PathBuf::from(r"C:\TOOLS"),
        ]);
        assert_eq!(
            dirs,
            vec![PathBuf::from(r"C:\Tools"), PathBuf::from(r"C:\Other")]
        );
    }

    #[test]
    fn the_process_path_comes_first() {
        let process = EnvironmentLocator.search_path();
        let all = SystemLocator.search_path();
        let first: Vec<_> = dedupe(process).into_iter().take(3).collect();
        assert_eq!(&all[..first.len()], &first[..]);
    }
}
