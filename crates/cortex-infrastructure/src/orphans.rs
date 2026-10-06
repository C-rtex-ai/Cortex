//! What boot recovery needs to end the processes a crashed Cortex left alive
//! (Plan §31.2 step 8, §60.1 I-A12): the record of every launched process and
//! the identity checks that make ending one safe.
//!
//! A live PID is touched only if its OS creation time and its executable path
//! match the record the Process Manager wrote before the process ran. A PID
//! that fails the check belongs to another program now, and is never touched.
//! Descendants are found through the parent PID, accepted only if created
//! after their parent, which a reused parent PID cannot satisfy. Never by name.

use std::io;
use std::time::Duration;

use cortex_domain::ids::{AgentId, ProcessId, SessionId};
use cortex_domain::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::pty::Handle;

/// Storage key of the process records (`processes.json`).
pub(crate) const PROCESSES_RECORD: &str = "processes";

/// What `processes.json` keeps of a launched process, written after the
/// process joined its job and before it ran (intent before effect, Plan §46.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProcessRecord {
    pub(crate) process_id: ProcessId,
    pub(crate) session_id: SessionId,
    pub(crate) agent_id: AgentId,
    pub(crate) pid: u32,
    /// The OS creation time of the process, in 100 ns ticks since 1601-01-01
    /// (`GetProcessTimes`).
    pub(crate) os_created: u64,
    /// Absolute image path, as the OS reports it.
    pub(crate) executable: String,
    pub(crate) started_at: Timestamp,
}

/// What the OS says a process is, apart from its PID.
pub(crate) struct Identity {
    pub(crate) os_created: u64,
    pub(crate) executable: String,
}

/// What became of the process a record describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Survivor {
    /// No process has that PID any more.
    Gone,
    /// The PID is alive but is not the recorded process: left alone.
    Reused,
    /// It was the recorded process: its whole tree was ended.
    Terminated,
}

/// The identity of a process this Cortex just created, read from its handle.
pub(crate) fn identity_of(child: &std::process::Child) -> io::Result<Identity> {
    os::identity_of(child)
}

/// The same for a process created without `std::process`; `process` is its
/// handle, with query access.
pub(crate) fn identity_of_handle(process: Handle) -> io::Result<Identity> {
    os::identity_of_handle(process)
}

/// Ends the tree of the process `record` describes if, and only if, the
/// process with its PID is still that process; waits up to `wait` for the
/// whole tree to be gone, and fails if it is not.
pub(crate) fn end_survivor(record: &ProcessRecord, wait: Duration) -> io::Result<Survivor> {
    os::end_survivor(record.pid, record.os_created, &record.executable, wait)
}

#[cfg(windows)]
mod os {
    use std::collections::HashSet;
    use std::io;
    use std::mem::size_of;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    };

    use super::{Identity, Survivor};

    /// The longest path Windows has (32,767 UTF-16 units) plus the terminator.
    const MAX_IMAGE_PATH: usize = 32_768;
    /// Exit code of the processes ended by the recovery.
    const ORPHAN_EXIT_CODE: u32 = 1;

    pub(super) fn identity_of(child: &Child) -> io::Result<Identity> {
        identity_of_handle(child.as_raw_handle())
    }

    pub(super) fn identity_of_handle(handle: HANDLE) -> io::Result<Identity> {
        Ok(Identity {
            os_created: creation_time(handle)?,
            executable: image_path(handle)?,
        })
    }

    pub(super) fn end_survivor(
        pid: u32,
        os_created: u64,
        executable: &str,
        wait: Duration,
    ) -> io::Result<Survivor> {
        let root = match open(pid) {
            Ok(root) => root,
            Err(error) if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => {
                return Ok(Survivor::Gone);
            }
            // Not ours to open: a process of ours is always accessible to us.
            Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
                return Ok(Survivor::Reused);
            }
            Err(error) => return Err(error),
        };
        if !is_alive(&root) {
            return Ok(Survivor::Gone);
        }
        if creation_time(root.as_raw_handle())? != os_created
            || !same_executable(&image_path(root.as_raw_handle())?, executable)
        {
            return Ok(Survivor::Reused);
        }
        // The handles stay open until the end: a PID cannot be reused while
        // one is, so what is validated here is what is terminated.
        let mut seen = HashSet::from([pid]);
        let mut ended = Vec::new();
        let mut level = vec![(pid, os_created, root)];
        while !level.is_empty() {
            for (_, _, process) in &level {
                if is_alive(process) {
                    // SAFETY: the handle is valid and has terminate access.
                    unsafe { TerminateProcess(process.as_raw_handle(), ORPHAN_EXIT_CODE) };
                }
            }
            // Taken after the parents ended, so none can start another one.
            let snapshot = process_list()?;
            let mut next = Vec::new();
            for (parent, parent_created, _) in &level {
                for &(child, parent_of_child) in &snapshot {
                    if parent_of_child != *parent || !seen.insert(child) {
                        continue;
                    }
                    let Ok(process) = open(child) else { continue };
                    let Ok(created) = creation_time(process.as_raw_handle()) else {
                        continue;
                    };
                    if created >= *parent_created {
                        next.push((child, created, process));
                    }
                }
            }
            ended.append(&mut level);
            level = next;
        }
        let deadline = Instant::now() + wait;
        for (child, _, process) in &ended {
            let left = deadline.saturating_duration_since(Instant::now());
            let millis = u32::try_from(left.as_millis()).unwrap_or(u32::MAX);
            // SAFETY: the handle is valid and has synchronize access.
            if unsafe { WaitForSingleObject(process.as_raw_handle(), millis) } == WAIT_TIMEOUT {
                return Err(io::Error::other(format!(
                    "process {child} of the tree did not end within {} s",
                    wait.as_secs()
                )));
            }
        }
        Ok(Survivor::Terminated)
    }

    /// Whether the two paths name the same file: Windows paths ignore case and
    /// accept both separators.
    fn same_executable(found: &str, recorded: &str) -> bool {
        let normalize = |path: &str| path.replace('/', "\\").to_lowercase();
        normalize(found) == normalize(recorded)
    }

    fn open(pid: u32) -> io::Result<OwnedHandle> {
        // SAFETY: plain call; the returned handle is owned below.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `handle` is a valid handle nobody else owns.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    fn is_alive(process: &OwnedHandle) -> bool {
        // SAFETY: the handle is valid and has synchronize access.
        unsafe { WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }

    fn creation_time(process: HANDLE) -> io::Result<u64> {
        let mut created = FILETIME::default();
        let (mut exited, mut kernel, mut user) = (created, created, created);
        // SAFETY: the handle has query access and every pointer is valid.
        let queried =
            unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) };
        if queried == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }

    fn image_path(process: HANDLE) -> io::Result<String> {
        let mut buffer = vec![0_u16; MAX_IMAGE_PATH];
        let mut length = buffer.len() as u32;
        // SAFETY: the handle has query access; `length` is the buffer's size.
        let queried =
            unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) };
        if queried == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(String::from_utf16_lossy(&buffer[..length as usize]))
    }

    /// `(pid, parent pid)` of every process, at this moment.
    fn process_list() -> io::Result<Vec<(u32, u32)>> {
        // SAFETY: plain call; the snapshot handle is owned below.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..PROCESSENTRY32W::default()
        };
        let mut processes = Vec::new();
        // SAFETY: `entry.dwSize` is set as the API requires.
        let mut found = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        while found {
            processes.push((entry.th32ProcessID, entry.th32ParentProcessID));
            // SAFETY: as above.
            found = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }
        // SAFETY: the snapshot handle is owned here.
        unsafe { CloseHandle(snapshot) };
        Ok(processes)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn executables_match_ignoring_case_and_separator_style() {
            assert!(same_executable(
                r"C:\Windows\System32\cmd.exe",
                "c:/windows/system32/CMD.EXE"
            ));
            assert!(!same_executable(
                r"C:\Windows\System32\cmd.exe",
                r"C:\Windows\System32\ping.exe"
            ));
        }
    }
}

#[cfg(not(windows))]
mod os {
    //! Process trees are only controlled on Windows for now (Plan §47).

    use std::io;
    use std::process::Child;
    use std::time::Duration;

    use super::{Identity, Survivor};
    use crate::pty::Handle;

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "process identity is only checked on Windows",
        )
    }

    pub(super) fn identity_of(_child: &Child) -> io::Result<Identity> {
        Err(unsupported())
    }

    pub(super) fn identity_of_handle(_process: Handle) -> io::Result<Identity> {
        Err(unsupported())
    }

    pub(super) fn end_survivor(
        _pid: u32,
        _os_created: u64,
        _executable: &str,
        _wait: Duration,
    ) -> io::Result<Survivor> {
        Err(unsupported())
    }
}
