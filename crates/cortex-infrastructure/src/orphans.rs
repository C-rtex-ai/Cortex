//! What boot recovery needs to end the processes a crashed Cortex left alive
//! (Plan §31.2 step 8, §60.1 I-A12): the record of every launched process and
//! the identity checks that make ending one safe.
//!
//! A live PID is touched only if its OS creation time and its executable path
//! match the record the Process Manager wrote before the process ran. A PID
//! that fails the check belongs to another program now, and is never touched.
//! Descendants are found through the parent PID, and accepted only if they
//! began after their parent, which a reused parent PID cannot satisfy, and if
//! the OS still names that parent once they are open, which a reused child PID
//! cannot satisfy (a PID does not change hands while a handle to it is open).
//! Never by name.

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
pub(crate) fn identity_of_handle(process: Handle<'_>) -> io::Result<Identity> {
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
    use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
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
        identity_of_handle(child.as_handle())
    }

    pub(super) fn identity_of_handle(handle: BorrowedHandle<'_>) -> io::Result<Identity> {
        let handle = handle.as_raw_handle();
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
            // Not ours to open. Cortex launched the process as this user, so a
            // denial most likely means the PID belongs to another process now,
            // or to one this Cortex has no right over (an elevated one). Either
            // way it is left alone and the record is dropped.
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
        end_tree(
            Member {
                pid,
                created: os_created,
                process: root,
                endable: true,
            },
            wait,
            &mut process_list,
            &mut open_descendant,
        )?;
        Ok(Survivor::Terminated)
    }

    /// A process of the tree, held open: while the handle is, its PID is
    /// neither reused nor reassigned, so what was checked is what is ended.
    struct Member {
        pid: u32,
        created: u64,
        process: OwnedHandle,
        /// Whether the handle may end the process. A descendant the OS lets
        /// Cortex read but not end can only be reported.
        endable: bool,
    }

    /// Ends the tree under `root`. The whole tree is found while its root is
    /// alive, so a failure to find it leaves the root, and with it the record,
    /// for the next boot to try again. Then every member is told to end, the
    /// root right after its descendants, and waited for; then whatever the tree
    /// started in between is found and ended, until nothing new appears.
    /// `list` is the process listing, `(pid, parent pid)` of every process, and
    /// `open` opens a listed descendant (see `open_descendant`). Fails, after
    /// ending what it can, if a member of the tree could not be ended in
    /// `wait`; a record kept for that helps only while the root is alive, since
    /// it names no one else.
    fn end_tree(
        root: Member,
        wait: Duration,
        list: &mut dyn FnMut() -> io::Result<Vec<(u32, u32)>>,
        open: &mut dyn FnMut(u32) -> Option<(OwnedHandle, bool)>,
    ) -> io::Result<()> {
        let mut seen = HashSet::from([root.pid]);
        let mut tree = vec![root];
        // A tree that never stops starting processes is not waited for here:
        // it is ended with what is known, and the sweep below chases the rest.
        let found_by = Instant::now() + wait;
        while Instant::now() < found_by && discover(&mut tree, &mut seen, list, open)? > 0 {}
        let deadline = Instant::now() + wait;
        let mut problems = Vec::new();
        // Nobody is waited for before everybody is told: a descendant slow to
        // end must not leave the root time to start a replacement.
        terminate_members(&tree[1..], &mut problems);
        terminate_members(&tree[..1], &mut problems);
        wait_members(&tree, deadline, wait, &mut problems);
        let mut handled = tree.len();
        loop {
            // At least one pass, even if waiting used all the time.
            let found = match discover(&mut tree, &mut seen, list, open) {
                Ok(found) => found,
                Err(error) => {
                    problems.push(format!("looking for more processes failed: {error}"));
                    break;
                }
            };
            if found == 0 {
                break;
            }
            terminate_members(&tree[handled..], &mut problems);
            wait_members(&tree[handled..], deadline, wait, &mut problems);
            handled = tree.len();
            if Instant::now() >= deadline {
                problems.push(format!(
                    "the tree kept starting processes for {} s",
                    wait.as_secs()
                ));
                break;
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(io::Error::other(problems.join("; ")))
        }
    }

    /// Adds to `tree` the processes the OS lists as children of one of its
    /// members that provably are: the number added. What is not provable is
    /// left alone, because a PID in the listing may be another program's by
    /// now. That includes a process that exits between its opening and the
    /// second listing: it cannot be told from a PID that changed hands, so it
    /// is not tracked and what it started is not found (the window is the time
    /// of two listings).
    fn discover(
        tree: &mut Vec<Member>,
        seen: &mut HashSet<u32>,
        list: &mut dyn FnMut() -> io::Result<Vec<(u32, u32)>>,
        open: &mut dyn FnMut(u32) -> Option<(OwnedHandle, bool)>,
    ) -> io::Result<usize> {
        let mut opened = Vec::new();
        for (child, parent) in list()? {
            if seen.contains(&child) || !tree.iter().any(|member| member.pid == parent) {
                continue;
            }
            if let Some((process, endable)) = open(child) {
                opened.push((child, parent, process, endable));
            }
        }
        if opened.is_empty() {
            return Ok(0);
        }
        // A PID does not change hands while a handle to it is open, so what
        // this listing says about each opened PID is about the opened process.
        let pinned = list()?;
        let mut added = 0;
        for (child, parent, process, endable) in opened {
            let pinned_parent = pinned
                .iter()
                .find(|&&(pid, _)| pid == child)
                .map(|&(_, parent)| parent);
            let Some(parent_created) = tree
                .iter()
                .find(|member| member.pid == parent)
                .map(|member| member.created)
            else {
                continue;
            };
            let Ok(created) = creation_time(process.as_raw_handle()) else {
                continue;
            };
            if is_child_of(parent, pinned_parent, created, parent_created) {
                seen.insert(child);
                tree.push(Member {
                    pid: child,
                    created,
                    process,
                    endable,
                });
                added += 1;
            }
        }
        Ok(added)
    }

    /// Whether an opened process is a child of the tree member `parent`: the
    /// listing taken once it was open (`pinned_parent`) still names that parent
    /// for its PID, so the PID was not another program's when it was listed,
    /// and it began (`created`) after the parent did (`parent_created`), which
    /// a reused parent PID cannot satisfy.
    fn is_child_of(
        parent: u32,
        pinned_parent: Option<u32>,
        created: u64,
        parent_created: u64,
    ) -> bool {
        pinned_parent == Some(parent) && created >= parent_created
    }

    /// Opens a listed descendant, with the right to end it if the OS gives it
    /// (`true`) and only to read it if that is all it gives (`false`). `None`
    /// when it is gone, or when the OS lets Cortex neither end nor read it, or
    /// fails some other way: a listed PID is not yet shown to belong to the
    /// tree, so what cannot be opened proves nothing about it, and a process
    /// of the same user can always be read. A process that is only readable is
    /// a member to report, never one to skip.
    fn open_descendant(pid: u32) -> Option<(OwnedHandle, bool)> {
        match open(pid) {
            Ok(process) => Some((process, true)),
            Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
                open_with(pid, READ_RIGHTS)
                    .ok()
                    .map(|process| (process, false))
            }
            Err(_) => None,
        }
    }

    /// Tells each of `members` that is still alive to end. `TerminateProcess`
    /// only starts the end, which `wait_members` waits for. A member that
    /// cannot be told is reported in `problems`.
    fn terminate_members(members: &[Member], problems: &mut Vec<String>) {
        for member in members.iter().filter(|member| is_alive(&member.process)) {
            if !member.endable {
                problems.push(format!(
                    "process {} of the tree cannot be ended: the OS denied it",
                    member.pid
                ));
                continue;
            }
            // SAFETY: the handle is valid and has terminate access (`open`
            // asked for it).
            let terminated =
                unsafe { TerminateProcess(member.process.as_raw_handle(), ORPHAN_EXIT_CODE) };
            if terminated == 0 {
                let error = io::Error::last_os_error();
                // A process that ended just now fails here too; only one that
                // is still alive is a problem.
                if is_alive(&member.process) {
                    problems.push(format!(
                        "process {} of the tree could not be ended: {error}",
                        member.pid
                    ));
                }
            }
        }
    }

    /// Waits, up to `deadline`, for each endable member to be gone; what is
    /// not is reported in `problems`.
    fn wait_members(
        members: &[Member],
        deadline: Instant,
        wait: Duration,
        problems: &mut Vec<String>,
    ) {
        for member in members.iter().filter(|member| member.endable) {
            let left = deadline.saturating_duration_since(Instant::now());
            let millis = u32::try_from(left.as_millis()).unwrap_or(u32::MAX);
            // SAFETY: the handle is valid and has synchronize access.
            let waited = unsafe { WaitForSingleObject(member.process.as_raw_handle(), millis) };
            if waited != WAIT_OBJECT_0 {
                problems.push(format!(
                    "process {} of the tree did not end within {} s",
                    member.pid,
                    wait.as_secs()
                ));
            }
        }
    }

    /// Whether the two paths name the same file: Windows paths ignore case and
    /// accept both separators.
    fn same_executable(found: &str, recorded: &str) -> bool {
        let normalize = |path: &str| path.replace('/', "\\").to_lowercase();
        normalize(found) == normalize(recorded)
    }

    /// What reading a process and waiting for its end take.
    const READ_RIGHTS: u32 = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;

    /// Opens `pid` with the right to end it as well.
    fn open(pid: u32) -> io::Result<OwnedHandle> {
        open_with(pid, READ_RIGHTS | PROCESS_TERMINATE)
    }

    fn open_with(pid: u32, rights: u32) -> io::Result<OwnedHandle> {
        // SAFETY: no pointer is passed. A failure is a null handle, returned as
        // an error below; any other value is a handle that `OwnedHandle` takes
        // over.
        let handle = unsafe { OpenProcess(rights, 0, pid) };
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
        // INVARIANT: on success `length` is the number of characters written,
        // without the NUL, and the call was told the buffer's size, so it is
        // within `buffer` (the documented contract of the call).
        Ok(String::from_utf16_lossy(&buffer[..length as usize]))
    }

    /// `(pid, parent pid)` of every process, at this moment.
    fn process_list() -> io::Result<Vec<(u32, u32)>> {
        // SAFETY: no pointer is passed. A failure is `INVALID_HANDLE_VALUE`,
        // returned as an error below; any other value is a handle closed at
        // the end of the function (nothing returns in between).
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..PROCESSENTRY32W::default()
        };
        let mut processes = Vec::new();
        // SAFETY: `snapshot` is an open snapshot handle and `entry` is valid
        // for writes, with `dwSize` set as the API requires.
        let mut found = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        while found {
            processes.push((entry.th32ProcessID, entry.th32ParentProcessID));
            // SAFETY: `snapshot` is still open and `entry` is valid for writes,
            // with `dwSize` set above.
            found = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }
        // SAFETY: `snapshot` is owned here and closed once; no use follows. A
        // failure to close leaves nothing to do, so the result is not read.
        unsafe { CloseHandle(snapshot) };
        Ok(processes)
    }

    #[cfg(test)]
    mod tests {
        use std::io::Read;
        use std::process::{Child, ChildStdout, Command, Stdio};

        use super::*;

        /// Ends the process it holds when dropped, so a failing test leaves
        /// nothing running.
        struct Guard(Child);

        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        fn ping() -> Guard {
            Guard(
                Command::new("ping.exe")
                    .args(["-n", "120", "127.0.0.1"])
                    .stdout(Stdio::null())
                    .spawn()
                    .expect("ping starts"),
            )
        }

        /// `cmd.exe`, which starts a `ping` of its own.
        fn cmd_with_a_child() -> Guard {
            Guard(
                Command::new("cmd.exe")
                    .args(["/d", "/c", "ping -n 120 127.0.0.1 >nul"])
                    .stdout(Stdio::null())
                    .spawn()
                    .expect("cmd starts"),
            )
        }

        /// Like `cmd_with_a_child`, once the `ping` has printed: the PID of the
        /// `ping`, and its output, to keep open while it must run. A child
        /// still starting dies with a parent ended under it (exit code
        /// `STATUS_PROCESS_IS_TERMINATING`), which a busy machine makes likely.
        fn cmd_with_a_started_child() -> (Guard, u32, ChildStdout) {
            let mut root = Guard(
                Command::new("cmd.exe")
                    .args(["/d", "/c", "ping -n 120 127.0.0.1"])
                    .stdout(Stdio::piped())
                    .spawn()
                    .expect("cmd starts"),
            );
            let mut output = root.0.stdout.take().expect("the output is piped");
            output.read_exact(&mut [0]).expect("ping prints");
            let child = wait_for_a_child_of(root.0.id());
            (root, child, output)
        }

        fn member(pid: u32) -> Member {
            let process = open(pid).expect("the process opens");
            Member {
                pid,
                created: creation_time(process.as_raw_handle()).unwrap(),
                process,
                endable: true,
            }
        }

        fn wait_for_a_child_of(pid: u32) -> u32 {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                if let Some(&(child, _)) = process_list()
                    .unwrap()
                    .iter()
                    .find(|&&(_, parent)| parent == pid)
                {
                    return child;
                }
                assert!(Instant::now() < deadline, "the process started no child");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn is_gone(pid: u32) -> bool {
            match open_with(pid, READ_RIGHTS) {
                Ok(process) => !is_alive(&process),
                Err(error) => error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32),
            }
        }

        #[test]
        fn a_child_is_only_one_that_began_after_its_parent_and_is_still_named_by_the_os() {
            // Listed under a parent, still named so once open, began after it.
            assert!(is_child_of(7, Some(7), 200, 100));
            // The PID was another program's when it was listed (or is gone).
            assert!(!is_child_of(7, Some(9), 200, 100));
            assert!(!is_child_of(7, None, 200, 100));
            // It began before the parent: the parent's PID was reused.
            assert!(!is_child_of(7, Some(7), 99, 100));
        }

        #[test]
        fn a_whole_tree_ends_and_a_listing_that_fails_first_leaves_the_root_alive() {
            let root = cmd_with_a_child();
            let child = wait_for_a_child_of(root.0.id());

            let mut failing = || Err(io::Error::other("no listing"));
            let failed = end_tree(
                member(root.0.id()),
                Duration::from_secs(10),
                &mut failing,
                &mut open_descendant,
            );

            assert!(failed.is_err());
            assert!(
                !is_gone(root.0.id()),
                "nothing ended before the tree was known"
            );
            assert!(!is_gone(child));

            end_tree(
                member(root.0.id()),
                Duration::from_secs(10),
                &mut process_list,
                &mut open_descendant,
            )
            .unwrap();

            assert!(is_gone(root.0.id()));
            assert!(is_gone(child), "the descendant ended with its root");
        }

        #[test]
        fn a_process_listed_as_a_child_that_another_program_now_owns_is_never_ended() {
            let root = cmd_with_a_child();
            let child = wait_for_a_child_of(root.0.id());
            // Started after the root, so it passes the creation-time check: only
            // the listing taken once it is open tells it is not the root's.
            let stranger = ping();
            let mut listings = 0;
            let mut list = || {
                listings += 1;
                let mut listed = process_list()?;
                if listings == 1 {
                    for entry in &mut listed {
                        if entry.0 == stranger.0.id() {
                            entry.1 = root.0.id();
                        }
                    }
                }
                Ok(listed)
            };

            end_tree(
                member(root.0.id()),
                Duration::from_secs(10),
                &mut list,
                &mut open_descendant,
            )
            .unwrap();

            assert!(is_gone(root.0.id()));
            assert!(is_gone(child));
            assert!(
                !is_gone(stranger.0.id()),
                "a process that is not the root's was left running"
            );
        }

        #[test]
        fn a_descendant_the_os_lets_cortex_read_but_not_end_is_reported_not_skipped() {
            let (root, child, _output) = cmd_with_a_started_child();
            // The OS gives a read-only handle for every descendant, as it does
            // for a process of a higher integrity level.
            let mut read_only = |pid| {
                open_with(pid, READ_RIGHTS)
                    .ok()
                    .map(|process| (process, false))
            };

            let failed = end_tree(
                member(root.0.id()),
                Duration::from_secs(5),
                &mut process_list,
                &mut read_only,
            )
            .unwrap_err();

            assert!(
                failed.to_string().contains(&child.to_string()),
                "the report names the descendant: {failed}"
            );
            assert!(is_gone(root.0.id()), "the root was still ended");
            assert!(!is_gone(child), "the descendant was not touched");
        }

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

    pub(super) fn identity_of_handle(_process: Handle<'_>) -> io::Result<Identity> {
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
