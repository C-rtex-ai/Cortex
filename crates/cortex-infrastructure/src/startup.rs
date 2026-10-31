//! Launch at sign-in (S13.1, ADR 0030): the `Cortex` value of
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, the per-user list
//! Windows starts at sign-in. No service, no scheduled task, no admin right.

use std::io;
use std::path::Path;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Cortex";

/// One value of a per-user registry key that holds a command line.
pub struct LaunchAtSignIn {
    key: String,
    value: String,
}

impl LaunchAtSignIn {
    /// The real entry Windows reads at sign-in.
    pub fn for_user() -> Self {
        Self::at(RUN_KEY, RUN_VALUE)
    }

    /// The entry `value` of `HKCU\<key>` (tests use a key of their own).
    pub fn at(key: &str, value: &str) -> Self {
        Self {
            key: key.to_owned(),
            value: value.to_owned(),
        }
    }

    /// The command registered now, if any.
    pub fn command(&self) -> io::Result<Option<String>> {
        registry::read(&self.key, &self.value)
    }

    /// Whether `executable` is what Windows starts at sign-in.
    pub fn is_enabled_for(&self, executable: &Path) -> io::Result<bool> {
        Ok(self.command()?.as_deref() == Some(command_line(executable).as_str()))
    }

    pub fn enable(&self, executable: &Path) -> io::Result<()> {
        registry::write(&self.key, &self.value, &command_line(executable))
    }

    /// Removes the entry; one that is not there is not an error.
    pub fn disable(&self) -> io::Result<()> {
        registry::delete(&self.key, &self.value)
    }
}

/// The executable, quoted: its path may hold spaces.
fn command_line(executable: &Path) -> String {
    format!("\"{}\"", executable.display())
}

#[cfg(windows)]
mod registry {
    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };

    /// The longest command line read back.
    const MAX_VALUE_BYTES: u32 = 8 * 1024;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn checked(status: WIN32_ERROR) -> io::Result<()> {
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    }

    pub(super) fn read(key: &str, value: &str) -> io::Result<Option<String>> {
        let (key, name) = (wide(key), wide(value));
        let mut buffer = vec![0u16; (MAX_VALUE_BYTES / 2) as usize];
        let mut size = MAX_VALUE_BYTES;
        // SAFETY: valid null-terminated strings; `buffer` holds `size` bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        checked(status)?;
        buffer.truncate((size as usize) / 2);
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        Ok(Some(String::from_utf16_lossy(&buffer)))
    }

    pub(super) fn write(key: &str, value: &str, data: &str) -> io::Result<()> {
        let (key, name, data) = (wide(key), wide(value), wide(data));
        let bytes = u32::try_from(data.len() * 2)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "command too long"))?;
        // SAFETY: valid null-terminated strings; `data` holds `bytes` bytes,
        // its terminating null included. The key is created when missing.
        checked(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                data.as_ptr().cast(),
                bytes,
            )
        })
    }

    /// Removes the key `key` itself when it holds nothing (tests only).
    #[cfg(test)]
    pub(super) fn delete_key(key: &str) {
        let key = wide(key);
        // SAFETY: a valid null-terminated string.
        unsafe {
            windows_sys::Win32::System::Registry::RegDeleteKeyW(HKEY_CURRENT_USER, key.as_ptr())
        };
    }

    pub(super) fn delete(key: &str, value: &str) -> io::Result<()> {
        let (key, name) = (wide(key), wide(value));
        // SAFETY: valid null-terminated strings.
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        checked(status)
    }
}

#[cfg(not(windows))]
mod registry {
    //! Launch at sign-in is a Windows feature (Plan §47).

    use std::io;

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "launch at sign-in needs Windows",
        )
    }

    pub(super) fn read(_key: &str, _value: &str) -> io::Result<Option<String>> {
        Err(unsupported())
    }

    pub(super) fn write(_key: &str, _value: &str, _data: &str) -> io::Result<()> {
        Err(unsupported())
    }

    pub(super) fn delete(_key: &str, _value: &str) -> io::Result<()> {
        Err(unsupported())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A key of its own under `HKCU\Software`, never the real `Run`, removed
    /// at the end.
    fn entry() -> LaunchAtSignIn {
        LaunchAtSignIn::at(
            &format!(r"Software\Cortex-tests\{}", uuid::Uuid::new_v4()),
            "Cortex",
        )
    }

    #[test]
    fn enabling_writes_the_quoted_executable_and_disabling_removes_it_once_or_twice() {
        let entry = entry();
        let executable = PathBuf::from(r"C:\Program Files\Cortex\Cortex.exe");
        assert_eq!(entry.command().unwrap(), None);
        assert!(!entry.is_enabled_for(&executable).unwrap());

        entry.enable(&executable).unwrap();
        assert_eq!(
            entry.command().unwrap().as_deref(),
            Some(r#""C:\Program Files\Cortex\Cortex.exe""#)
        );
        assert!(entry.is_enabled_for(&executable).unwrap());
        assert!(
            !entry
                .is_enabled_for(&PathBuf::from(r"C:\Other.exe"))
                .unwrap()
        );

        entry.disable().unwrap();
        entry.disable().unwrap();
        assert_eq!(entry.command().unwrap(), None);
        registry::delete_key(&entry.key);
        registry::delete_key(r"Software\Cortex-tests");
    }

    #[test]
    fn the_real_entry_is_the_run_key_of_the_user() {
        let entry = LaunchAtSignIn::for_user();
        assert_eq!(entry.key, r"Software\Microsoft\Windows\CurrentVersion\Run");
        assert_eq!(entry.value, "Cortex");
    }
}
