//! Process Manager (Plan §12, §47): the `ProcessPort` over local OS processes.
//!
//! On Windows every process is created suspended, put in a Job Object of its
//! own and only then resumed, so its whole tree belongs to the job from its
//! first instruction. Ending the job ends the tree; the job is created with
//! kill-on-close, so if Cortex dies the OS ends the tree too (Plan §47.1).
//! Each process has three threads: one reader per output stream, read
//! continuously so a full pipe never blocks the child (§47.7), and a waiter
//! that observes the exit, ends what is left of the tree, and reports.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::{Event, event_types};
use cortex_domain::ids::{CorrelationId, EventId, ProcessId};
use cortex_domain::ports::{
    ClockPort, EventBusPort, IdPort, LogLevel, LogPort, LogRecord, ProcessHandle, ProcessObserver,
    ProcessPort,
};
use cortex_domain::process::{OutputStream, ProcessExit, ProcessOwner, ProcessSpec, ProcessState};
use serde_json::json;

const MODULE: &str = "infrastructure.processes";
const SOURCE: &str = "ProcessManager";
/// Bytes kept of one output line; the rest of the line is discarded.
const MAX_LINE_BYTES: usize = 1024 * 1024;
/// Exit code given to the processes of a tree ended by Cortex.
const KILLED_EXIT_CODE: u32 = 1;
/// How long ending a tree may take before it is reported as failed.
const KILL_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the remains of a tree may take to vanish once ended.
const TREE_EMPTY_TIMEOUT: Duration = Duration::from_secs(2);
/// How often `stop` tries again to close a stdin that a writer is using.
const STDIN_RETRY_INTERVAL: Duration = Duration::from_millis(10);

pub struct LocalProcesses {
    events: Arc<dyn EventBusPort>,
    ids: Arc<dyn IdPort>,
    clock: Arc<dyn ClockPort>,
    log: Arc<dyn LogPort>,
}

impl LocalProcesses {
    pub fn new(
        events: Arc<dyn EventBusPort>,
        ids: Arc<dyn IdPort>,
        clock: Arc<dyn ClockPort>,
        log: Arc<dyn LogPort>,
    ) -> Self {
        Self {
            events,
            ids,
            clock,
            log,
        }
    }

    fn publish(
        &self,
        event_type: &'static str,
        process: &Shared,
        exit: Option<&ProcessExit>,
        correlation_id: &CorrelationId,
    ) {
        let mut payload = json!({
            "process_id": process.process_id.as_str(),
            "session_id": process.owner.session_id.as_str(),
            "agent_id": process.owner.agent_id.as_str(),
            "pid": process.pid,
        });
        if let Some(code) = exit.and_then(|exit| exit.exit_code) {
            payload["exit_code"] = json!(code);
        }
        self.events.publish(Event {
            event_id: EventId::generate(self.ids.as_ref()),
            event_type,
            timestamp: self.clock.now(),
            source: SOURCE,
            correlation_id: correlation_id.clone(),
            payload,
        });
    }
}

impl ProcessPort for LocalProcesses {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        let mut state = ProcessState::Created;
        let job = job::Job::new().map_err(|error| job_failed(&spec, error, correlation_id))?;
        let mut command = Command::new(&spec.executable);
        command
            .args(&spec.args)
            .current_dir(&spec.working_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        job::create_suspended(&mut command);
        state = advance(state, ProcessState::Starting);
        let mut child = command
            .spawn()
            .map_err(|error| spawn_failed(&spec, error, correlation_id))?;
        if let Err(error) = job.adopt(&child) {
            discard(&mut child);
            return Err(job_failed(&spec, error, correlation_id));
        }
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            discard(&mut child);
            return Err(job_failed(
                &spec,
                io::Error::other("stdio was not piped"),
                correlation_id,
            ));
        };
        let process = Arc::new(Shared {
            process_id: ProcessId::generate(self.ids.as_ref()),
            pid: child.id(),
            owner: spec.owner.clone(),
            job,
            stdin: Mutex::new(Some(stdin)),
            tracking: Mutex::new(Tracking {
                state: advance(state, ProcessState::Running),
                stop: None,
                forced: false,
                main_exited: false,
                ended: None,
                exit: None,
            }),
            exited: Condvar::new(),
            waiter: OnceLock::new(),
        });
        let readers = [
            spawn_reader(&process, stdout, OutputStream::Stdout, &observer),
            spawn_reader(&process, stderr, OutputStream::Stderr, &observer),
        ];
        let waiter = Waiter {
            manager: self.clone_parts(),
            process: Arc::clone(&process),
            observer,
            spawned_by: correlation_id.clone(),
        };
        // The waiter reports the exit only after `process.started` is out.
        let (announced, started) = mpsc::channel();
        let waiter_started = match readers {
            [Ok(stdout_reader), Ok(stderr_reader)] => thread::Builder::new()
                .name(format!("process-wait-{}", process.pid))
                .spawn(move || waiter.run(child, [stdout_reader, stderr_reader], &started))
                .map(drop),
            [stdout_reader, stderr_reader] => {
                // Without its readers the process could block on a full pipe.
                discard(&mut child);
                drop((stdout_reader, stderr_reader));
                Err(io::Error::other("an output reader thread could not start"))
            }
        };
        if let Err(error) = waiter_started {
            let _ = process.job.terminate(KILLED_EXIT_CODE);
            return Err(job_failed(&spec, error, correlation_id));
        }
        self.publish(event_types::PROCESS_STARTED, &process, None, correlation_id);
        let _ = announced.send(());
        Ok(Box::new(LocalProcess(process)))
    }
}

impl LocalProcesses {
    fn clone_parts(&self) -> Self {
        Self {
            events: Arc::clone(&self.events),
            ids: Arc::clone(&self.ids),
            clock: Arc::clone(&self.clock),
            log: Arc::clone(&self.log),
        }
    }
}

/// State shared by the owner's handle and the process threads.
struct Shared {
    process_id: ProcessId,
    pid: u32,
    owner: ProcessOwner,
    job: job::Job,
    /// Taken (closed) by `stop`.
    stdin: Mutex<Option<ChildStdin>>,
    tracking: Mutex<Tracking>,
    /// Notified once `tracking.exit` is set.
    exited: Condvar,
    /// The thread that reports the exit.
    waiter: OnceLock<ThreadId>,
}

struct Tracking {
    state: ProcessState,
    /// Correlation id of the stop that was requested, if any.
    stop: Option<CorrelationId>,
    /// Whether Cortex ended the tree itself.
    forced: bool,
    /// Set when the main process is gone; the waiter ends what is left.
    main_exited: bool,
    /// The exit while it is being reported.
    ended: Option<ProcessExit>,
    /// Set after the exit was reported to the observer.
    exit: Option<ProcessExit>,
}

impl Shared {
    fn tracking(&self) -> MutexGuard<'_, Tracking> {
        lock(&self.tracking)
    }

    fn wait_exit(&self, timeout: Duration) -> Option<ProcessExit> {
        let tracking = self.tracking();
        let (tracking, _) = self
            .exited
            .wait_timeout_while(tracking, timeout, |tracking| tracking.exit.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        tracking.exit
    }

    /// Ends the whole tree, marking the end as Cortex's, unless the main
    /// process already ended by itself: the waiter ends what is left.
    fn force_end(&self) -> io::Result<()> {
        {
            let mut tracking = self.tracking();
            if tracking.main_exited {
                return Ok(());
            }
            tracking.forced = true;
        }
        self.job.terminate(KILLED_EXIT_CODE)
    }

    /// Closing stdin is the cooperative stop request. A writer may hold the
    /// pipe for a moment, or for good if the process stopped reading; then
    /// only the forced end applies.
    fn close_stdin(&self, deadline: Instant) {
        loop {
            if let Ok(mut stdin) = self.stdin.try_lock() {
                stdin.take();
                return;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || self.wait_exit(left.min(STDIN_RETRY_INTERVAL)).is_some() {
                return;
            }
        }
    }
}

/// The owner's handle.
struct LocalProcess(Arc<Shared>);

impl ProcessHandle for LocalProcess {
    fn process_id(&self) -> &ProcessId {
        &self.0.process_id
    }

    fn write_stdin(&self, data: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let mut stdin = lock(&self.0.stdin);
        let written = match stdin.as_mut() {
            Some(pipe) => pipe.write_all(data).and_then(|()| pipe.flush()),
            None => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "stdin was closed",
            )),
        };
        written.map_err(|error| {
            CortexError::new(
                "process.write_failed",
                ErrorCategory::Integration,
                format!(
                    "Could not write to process {} (pid {})",
                    self.0.process_id, self.0.pid
                ),
                correlation_id,
            )
            .with_remediation("The process has probably ended; check the agent's state.")
            .with_cause(error)
        })
    }

    fn stop(
        &self,
        grace: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<ProcessExit, CortexError> {
        let process = &self.0;
        {
            let mut tracking = process.tracking();
            if let Some(exit) = tracking.exit {
                return Ok(exit);
            }
            // Called from the report of this very exit (its observer or a
            // subscriber of its event): waiting would wait for the caller.
            if process.waiter.get() == Some(&thread::current().id())
                && let Some(exit) = tracking.ended
            {
                return Ok(exit);
            }
            if tracking.state == ProcessState::Running {
                tracking.state = advance(tracking.state, ProcessState::Stopping);
                tracking.stop = Some(correlation_id.clone());
            }
        }
        let deadline = Instant::now() + grace;
        process.close_stdin(deadline);
        if let Some(exit) = process.wait_exit(deadline.saturating_duration_since(Instant::now())) {
            return Ok(exit);
        }
        process
            .force_end()
            .map_err(|error| kill_failed(process, correlation_id).with_cause(error))?;
        process
            .wait_exit(KILL_TIMEOUT)
            .ok_or_else(|| kill_failed(process, correlation_id))
    }
}

impl Drop for LocalProcess {
    /// An owner that lets go of a running process ends its tree.
    fn drop(&mut self) {
        if self.0.tracking().exit.is_none() {
            let _ = self.0.force_end();
        }
    }
}

struct Waiter {
    manager: LocalProcesses,
    process: Arc<Shared>,
    observer: Arc<dyn ProcessObserver>,
    spawned_by: CorrelationId,
}

impl Waiter {
    fn run(self, mut child: Child, readers: [JoinHandle<()>; 2], started: &Receiver<()>) {
        let process = &self.process;
        let _ = process.waiter.set(thread::current().id());
        let status = child.wait();
        let forced = {
            let mut tracking = process.tracking();
            tracking.main_exited = true;
            tracking.forced
        };
        // The main process is gone: whatever it left behind is ended, so the
        // readers see the end of their pipes and no orphan remains (I-L2).
        if let Err(error) = process.job.terminate(KILLED_EXIT_CODE) {
            self.warn("process.tree_end_failed", error.to_string());
        }
        for reader in readers {
            let _ = reader.join();
        }
        if !process.job.wait_empty(TREE_EMPTY_TIMEOUT) {
            self.warn(
                "process.tree_not_empty",
                "processes of the tree are still alive".to_owned(),
            );
        }
        let exit_code = status.ok().and_then(|status| status.code());
        let (exit, correlation_id) = {
            let mut tracking = process.tracking();
            let state = if forced {
                ProcessState::Killed
            } else if tracking.stop.is_some() || exit_code == Some(0) {
                ProcessState::Exited
            } else {
                ProcessState::Crashed
            };
            tracking.state = advance(tracking.state, state);
            let exit = ProcessExit { state, exit_code };
            tracking.ended = Some(exit);
            let correlation_id = tracking
                .stop
                .clone()
                .unwrap_or_else(|| self.spawned_by.clone());
            (exit, correlation_id)
        };
        // An error means `spawn` failed after this thread started: no
        // `process.started` will come.
        let _ = started.recv();
        let event_type = match exit.state {
            ProcessState::Killed => event_types::PROCESS_KILLED,
            ProcessState::Crashed => event_types::PROCESS_CRASHED,
            _ => event_types::PROCESS_EXITED,
        };
        self.manager
            .publish(event_type, process, Some(&exit), &correlation_id);
        self.observer.on_exit(&exit);
        process.tracking().exit = Some(exit);
        process.exited.notify_all();
    }

    fn warn(&self, event: &'static str, reason: String) {
        self.manager.log.log(
            LogRecord::new(LogLevel::Warn, MODULE, event, &self.spawned_by)
                .field("process_id", self.process.process_id.as_str())
                .field("pid", self.process.pid)
                .field("reason", reason),
        );
    }
}

fn spawn_reader(
    process: &Shared,
    source: impl Read + Send + 'static,
    stream: OutputStream,
    observer: &Arc<dyn ProcessObserver>,
) -> io::Result<JoinHandle<()>> {
    let observer = Arc::clone(observer);
    thread::Builder::new()
        .name(format!("process-{}-{}", stream.as_str(), process.pid))
        .spawn(move || {
            let mut reader = BufReader::new(source);
            let mut line = Vec::new();
            while let Ok(true) = read_line(&mut reader, &mut line) {
                let text = String::from_utf8_lossy(&line);
                observer.on_output(stream, text.trim_end_matches(['\r', '\n']));
            }
        })
}

/// Reads the next line into `line`, keeping at most `MAX_LINE_BYTES` of it.
/// `Ok(false)` at the end of the stream.
fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    let mut read_any = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            return Ok(read_any);
        }
        read_any = true;
        let (chunk, used, complete) = match available.iter().position(|&byte| byte == b'\n') {
            Some(end) => (&available[..end], end + 1, true),
            None => (available, available.len(), false),
        };
        let room = MAX_LINE_BYTES.saturating_sub(line.len());
        line.extend_from_slice(&chunk[..chunk.len().min(room)]);
        reader.consume(used);
        if complete {
            return Ok(true);
        }
    }
}

/// The transitions here follow from the order of the code; a refusal is a
/// defect.
fn advance(from: ProcessState, to: ProcessState) -> ProcessState {
    from.transition_to(to)
        .expect("the Process Manager only makes valid process transitions")
}

/// Ends a child that never became a managed process.
fn discard(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn spawn_failed(
    spec: &ProcessSpec,
    error: io::Error,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "process.spawn_failed",
        ErrorCategory::Integration,
        format!(
            "Could not launch {} in {}",
            spec.executable.display(),
            spec.working_dir.display()
        ),
        correlation_id,
    )
    .with_remediation(
        "Check that the executable and the working directory exist and that you may access them.",
    )
    .with_cause(error)
}

fn job_failed(spec: &ProcessSpec, error: io::Error, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "process.job_failed",
        ErrorCategory::Integration,
        format!(
            "Could not put {} under Cortex's process control",
            spec.executable.display()
        ),
        correlation_id,
    )
    .with_cause(error)
}

fn kill_failed(process: &Shared, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "process.kill_failed",
        ErrorCategory::Integration,
        format!(
            "Process {} (pid {}) did not end when its tree was terminated",
            process.process_id, process.pid
        ),
        correlation_id,
    )
    .with_remediation("End the process in the Task Manager and report the problem.")
}

#[cfg(windows)]
mod job {
    //! Job Object of one process tree.

    use std::io;
    use std::mem::size_of;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use std::ptr;
    use std::thread;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
    };

    /// How often `wait_empty` looks again; it only runs while a tree ends.
    const EMPTY_CHECK_INTERVAL: Duration = Duration::from_millis(10);

    pub(super) struct Job(OwnedHandle);

    impl Job {
        pub(super) fn new() -> io::Result<Self> {
            // SAFETY: no security attributes and no name are valid arguments;
            // the returned handle is owned here and closed on drop.
            let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `handle` is a valid handle nobody else owns.
            let job = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the buffer is the structure this information class
            // expects, with its exact size.
            let set = unsafe {
                SetInformationJobObject(
                    job.raw(),
                    JobObjectExtendedLimitInformation,
                    ptr::from_ref(&limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if set == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }

        /// Puts the suspended `child` in the job, then lets it run.
        pub(super) fn adopt(&self, child: &Child) -> io::Result<()> {
            // SAFETY: both handles are valid for the duration of the call.
            if unsafe { AssignProcessToJobObject(self.raw(), child.as_raw_handle()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            resume_threads(child.id())
        }

        /// Ends every process of the job. Ending an empty job succeeds.
        pub(super) fn terminate(&self, exit_code: u32) -> io::Result<()> {
            // SAFETY: the job handle is valid.
            if unsafe { TerminateJobObject(self.raw(), exit_code) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// Whether the job became empty within `timeout`.
        pub(super) fn wait_empty(&self, timeout: Duration) -> bool {
            let deadline = Instant::now() + timeout;
            loop {
                match self.active_processes() {
                    Ok(0) => return true,
                    Ok(_) if Instant::now() < deadline => thread::sleep(EMPTY_CHECK_INTERVAL),
                    _ => return false,
                }
            }
        }

        fn active_processes(&self) -> io::Result<u32> {
            let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: the buffer is the structure this information class
            // expects, with its exact size.
            let queried = unsafe {
                QueryInformationJobObject(
                    self.raw(),
                    JobObjectBasicAccountingInformation,
                    ptr::from_mut(&mut accounting).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    ptr::null_mut(),
                )
            };
            if queried == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(accounting.ActiveProcesses)
        }

        fn raw(&self) -> HANDLE {
            self.0.as_raw_handle()
        }
    }

    /// No console window for console programs; created suspended so that
    /// `adopt` puts the process in its job before it runs.
    pub(super) fn create_suspended(command: &mut Command) {
        command.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
    }

    /// Resumes the threads of a process created suspended (it has one).
    fn resume_threads(pid: u32) -> io::Result<()> {
        // SAFETY: plain call; the snapshot handle is owned below.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `snapshot` is a valid handle nobody else owns.
        let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..THREADENTRY32::default()
        };
        let mut resumed = 0;
        // SAFETY: `entry.dwSize` is set as the API requires.
        let mut found = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
        while found {
            if entry.th32OwnerProcessID == pid {
                // SAFETY: plain call; the thread handle is owned below.
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if thread.is_null() {
                    return Err(io::Error::last_os_error());
                }
                // SAFETY: `thread` is a valid handle nobody else owns.
                let thread = unsafe { OwnedHandle::from_raw_handle(thread) };
                // SAFETY: the handle has THREAD_SUSPEND_RESUME access.
                if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                resumed += 1;
            }
            // SAFETY: as for `Thread32First`.
            found = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
        }
        if resumed == 0 {
            return Err(io::Error::other(
                "the suspended process has no thread to resume",
            ));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod job {
    //! Process trees are only controlled on Windows for now (Plan §47).

    use std::io;
    use std::process::{Child, Command};
    use std::time::Duration;

    pub(super) struct Job;

    impl Job {
        pub(super) fn new() -> io::Result<Self> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "process trees are only controlled on Windows",
            ))
        }

        pub(super) fn adopt(&self, _child: &Child) -> io::Result<()> {
            unreachable!("no job exists outside Windows")
        }

        pub(super) fn terminate(&self, _exit_code: u32) -> io::Result<()> {
            unreachable!("no job exists outside Windows")
        }

        pub(super) fn wait_empty(&self, _timeout: Duration) -> bool {
            unreachable!("no job exists outside Windows")
        }
    }

    pub(super) fn create_suspended(_command: &mut Command) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_is_cut_and_the_next_one_is_read_whole() {
        let long = vec![b'x'; MAX_LINE_BYTES + 10];
        let mut input = long.clone();
        input.extend_from_slice(b"\r\nnext\nlast");
        let mut reader = BufReader::with_capacity(4096, input.as_slice());
        let mut line = Vec::new();

        assert!(read_line(&mut reader, &mut line).unwrap());
        assert_eq!(line.len(), MAX_LINE_BYTES);
        assert!(read_line(&mut reader, &mut line).unwrap());
        assert_eq!(line, b"next");
        assert!(read_line(&mut reader, &mut line).unwrap());
        assert_eq!(line, b"last");
        assert!(!read_line(&mut reader, &mut line).unwrap());
    }
}
