//! The Process Manager against real Windows processes: separate streams,
//! stdin, graceful and forced ends, and no process of a tree left behind.
#![cfg(windows)]

use std::fs;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::error::CortexError;
use cortex_domain::ids::{AgentId, CorrelationId, SessionId};
use cortex_domain::ports::{
    LogPort, LogRecord, LogValue, ProcessHandle, ProcessObserver, ProcessPort, StoragePort,
};
use cortex_domain::process::{
    EnvVar, OrphanReconciliation, OutputStream, ProcessExit, ProcessIo, ProcessOwner, ProcessSpec,
    ProcessState,
};
use cortex_domain::secret::Secret;
use cortex_domain::terminal::TerminalSize;
use cortex_domain::testing::{FakeClock, RecordingEventBus, SequentialIds};
use cortex_infrastructure::filesystem::LocalFilesystem;
use cortex_infrastructure::processes::LocalProcesses;
use cortex_infrastructure::storage::FileStorage;
use serde_json::{Value, json};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE, STILL_ACTIVE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetExitCodeProcess, GetProcessTimes, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

const GRACE: Duration = Duration::from_secs(5);
const WAIT: Duration = Duration::from_secs(20);
/// What a stop with a short grace may take, however much the process prints.
const STOP_BOUND: Duration = Duration::from_secs(8);

struct NoLog;

impl LogPort for NoLog {
    fn log(&self, _record: LogRecord) {}
}

fn field_text(record: &LogRecord, field: &str) -> Option<String> {
    record.fields.iter().find_map(|(name, value)| match value {
        LogValue::Text(text) if *name == field => Some(text.clone()),
        _ => None,
    })
}

/// Keeps the log records, to look for an event.
#[derive(Default)]
struct RecordingLog(Mutex<Vec<LogRecord>>);

impl LogPort for RecordingLog {
    fn log(&self, record: LogRecord) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(record);
    }
}

impl RecordingLog {
    /// The `reason` of the observer panics logged for `callback`.
    fn reasons_of(&self, callback: &str) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|record| record.event == "process.observer_panicked")
            .filter(|record| field_text(record, "callback").as_deref() == Some(callback))
            .filter_map(|record| field_text(record, "reason"))
            .collect()
    }

    /// The text field `field` of every record of `event`, in order.
    fn texts(&self, event: &str, field: &str) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|record| record.event == event)
            .filter_map(|record| {
                record.fields.iter().find_map(|(name, value)| match value {
                    LogValue::Text(text) if *name == field => Some(text.clone()),
                    _ => None,
                })
            })
            .collect()
    }
}

/// Records the lines of each stream and the bytes of the terminal, and
/// announces the exit.
struct Recorder {
    lines: Mutex<Vec<(OutputStream, String)>>,
    terminal: Mutex<Vec<u8>>,
    exited: AtomicBool,
    /// Terminal bytes that arrived after the exit was reported.
    late_bytes: AtomicBool,
    exits: Mutex<Sender<ProcessExit>>,
}

impl Recorder {
    fn new() -> (Arc<Self>, Receiver<ProcessExit>) {
        let (sender, receiver) = mpsc::channel();
        let recorder = Arc::new(Self {
            lines: Mutex::default(),
            terminal: Mutex::default(),
            exited: AtomicBool::new(false),
            late_bytes: AtomicBool::new(false),
            exits: Mutex::new(sender),
        });
        (recorder, receiver)
    }

    fn lines(&self, stream: OutputStream) -> Vec<String> {
        self.lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(from, _)| *from == stream)
            .map(|(_, line)| line.clone())
            .collect()
    }

    /// Everything the terminal printed so far, as text.
    fn terminal_text(&self) -> String {
        let bytes = self.terminal.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl ProcessObserver for Recorder {
    fn on_output(&self, stream: OutputStream, line: &str) {
        self.lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((stream, line.to_owned()));
    }

    fn on_terminal_output(&self, bytes: &[u8]) {
        if self.exited.load(Ordering::SeqCst) {
            self.late_bytes.store(true, Ordering::SeqCst);
        }
        self.terminal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
    }

    fn on_exit(&self, exit: &ProcessExit) {
        self.exited.store(true, Ordering::SeqCst);
        let _ = self
            .exits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(*exit);
    }
}

struct Fixture {
    processes: LocalProcesses,
    bus: Arc<RecordingEventBus>,
    storage: FileStorage,
    /// A working directory whose path has spaces.
    dir: tempfile::TempDir,
    /// Where `processes.json` lives.
    data: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self::with_log(Arc::new(NoLog))
    }

    fn with_log(log: Arc<dyn LogPort>) -> Self {
        let bus = Arc::new(RecordingEventBus::new());
        let data = tempfile::Builder::new()
            .prefix("Cortex data ")
            .tempdir()
            .unwrap();
        let storage = || FileStorage::new(data.path().to_path_buf(), Arc::new(LocalFilesystem));
        Self {
            processes: LocalProcesses::new(
                bus.clone(),
                Arc::new(SequentialIds::new("id")),
                Arc::new(FakeClock::new(1_000)),
                log,
                Arc::new(storage()),
            ),
            bus,
            storage: storage(),
            dir: tempfile::Builder::new()
                .prefix("Cortex process ")
                .tempdir()
                .unwrap(),
            data,
        }
    }

    /// The process records on disk.
    fn records(&self) -> Vec<Value> {
        self.storage
            .read_record("processes", 1, &cid())
            .unwrap()
            .map_or_else(Vec::new, |record| {
                record["processes"].as_array().unwrap().clone()
            })
    }

    /// The records an earlier run of Cortex left on disk.
    fn write_records(&self, records: &[Value]) {
        self.storage
            .write_record("processes", 1, &json!({ "processes": records }), &cid())
            .unwrap();
    }

    fn spawn(
        &self,
        program: &str,
        args: &[&str],
    ) -> (Box<dyn ProcessHandle>, Arc<Recorder>, Receiver<ProcessExit>) {
        let (recorder, exits) = Recorder::new();
        let handle = self
            .processes
            .spawn(self.spec(system32(program), args), recorder.clone(), &cid())
            .expect("the process starts");
        (handle, recorder, exits)
    }

    fn spec(&self, executable: PathBuf, args: &[&str]) -> ProcessSpec {
        ProcessSpec {
            executable,
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            working_dir: self.dir.path().to_path_buf(),
            environment: Vec::new(),
            owner: ProcessOwner {
                session_id: SessionId::from_string("session-1"),
                agent_id: AgentId::from_string("agent-1"),
            },
            options: Default::default(),
            io: ProcessIo::Pipes,
        }
    }

    fn event_types(&self) -> Vec<&'static str> {
        self.bus
            .published()
            .iter()
            .map(|event| event.event_type)
            .collect()
    }

    /// The PID the Process Manager reported for the process it started.
    fn started_pid(&self) -> u32 {
        let started = self
            .bus
            .published()
            .into_iter()
            .find(|event| event.event_type == "process.started")
            .expect("process.started was published");
        u32::try_from(started.payload["pid"].as_u64().unwrap()).unwrap()
    }
}

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("corr"))
}

fn system32(program: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set"))
        .join("System32")
        .join(program)
}

fn children_of(pid: u32) -> Vec<u32> {
    // SAFETY: plain call; the snapshot handle is closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    assert_ne!(snapshot, INVALID_HANDLE_VALUE);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..PROCESSENTRY32W::default()
    };
    let mut children = Vec::new();
    // SAFETY: `entry.dwSize` is set as the API requires.
    let mut found = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while found {
        if entry.th32ParentProcessID == pid {
            children.push(entry.th32ProcessID);
        }
        // SAFETY: as above.
        found = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    // SAFETY: the snapshot handle is owned here.
    unsafe { CloseHandle(snapshot) };
    children
}

fn is_alive(pid: u32) -> bool {
    // SAFETY: plain call; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return false;
    }
    let mut code = 0;
    // SAFETY: `process` is a valid handle with query access.
    let queried = unsafe { GetExitCodeProcess(process, &mut code) } != 0;
    // SAFETY: the handle is owned here.
    unsafe { CloseHandle(process) };
    queried && code == STILL_ACTIVE as u32
}

/// The children `pid` has started, once it has at least `count`.
fn wait_for_children(pid: u32, count: usize) -> Vec<u32> {
    let deadline = Instant::now() + WAIT;
    loop {
        let children = children_of(pid);
        if children.len() >= count {
            return children;
        }
        assert!(Instant::now() < deadline, "the process started no child");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn stdout_and_stderr_arrive_separately_and_a_normal_exit_is_exited() {
    let fixture = Fixture::new();

    let (_handle, recorder, exits) =
        fixture.spawn("cmd.exe", &["/d", "/c", "echo to-out&(echo to-err)1>&2"]);

    let exit = exits.recv_timeout(WAIT).unwrap();
    assert_eq!(exit.state, ProcessState::Exited);
    assert_eq!(exit.exit_code, Some(0));
    assert_eq!(recorder.lines(OutputStream::Stdout), ["to-out"]);
    assert_eq!(recorder.lines(OutputStream::Stderr), ["to-err"]);
    assert_eq!(fixture.event_types(), ["process.started", "process.exited"]);
}

#[test]
fn input_reaches_the_process_and_a_graceful_stop_closes_its_stdin() {
    let fixture = Fixture::new();
    let (handle, recorder, _exits) = fixture.spawn("findstr.exe", &["^"]);

    handle.write_stdin(b"first line\r\n", &cid()).unwrap();
    handle.write_stdin("café\r\n".as_bytes(), &cid()).unwrap();
    let exit = handle.stop(GRACE, &cid()).unwrap();

    assert_eq!(
        exit.state,
        ProcessState::Exited,
        "findstr ends at end of input"
    );
    assert_eq!(recorder.lines(OutputStream::Stdout), ["first line", "café"]);
    assert_eq!(
        handle.stop(GRACE, &cid()).unwrap(),
        exit,
        "stop is idempotent"
    );
    let write = handle.write_stdin(b"late\r\n", &cid()).unwrap_err();
    assert_eq!(write.code(), "process.write_failed");
    let events = fixture.bus.published();
    let exited = events.last().unwrap();
    assert_eq!(exited.event_type, "process.exited");
    assert_eq!(exited.payload["session_id"], "session-1");
    assert_eq!(exited.payload["agent_id"], "agent-1");
    assert_eq!(exited.payload["exit_code"], 0);
}

#[test]
fn closing_stdin_makes_the_process_read_end_of_input_and_exit_by_itself() {
    let fixture = Fixture::new();
    let (handle, recorder, exits) = fixture.spawn("findstr.exe", &["^"]);

    handle.write_stdin(b"the whole input\r\n", &cid()).unwrap();
    handle.close_stdin(&cid()).unwrap();

    let exit = exits.recv_timeout(WAIT).unwrap();
    assert_eq!(exit.state, ProcessState::Exited);
    assert_eq!(exit.exit_code, Some(0));
    assert_eq!(recorder.lines(OutputStream::Stdout), ["the whole input"]);
    handle
        .close_stdin(&cid())
        .expect("closing again, even after the exit, is harmless");
    let write = handle.write_stdin(b"late\r\n", &cid()).unwrap_err();
    assert_eq!(write.code(), "process.write_failed");
    assert_eq!(handle.stop(GRACE, &cid()).unwrap(), exit);
    assert_eq!(fixture.event_types(), ["process.started", "process.exited"]);
}

#[test]
fn closing_stdin_does_not_end_a_process_that_keeps_running_and_stop_still_ends_it() {
    let fixture = Fixture::new();
    let (handle, _recorder, exits) =
        fixture.spawn("cmd.exe", &["/d", "/c", "ping -n 60 127.0.0.1 >nul"]);
    let shell = fixture.started_pid();

    handle.close_stdin(&cid()).unwrap();
    handle
        .close_stdin(&cid())
        .expect("closing twice is harmless");

    assert!(
        exits.recv_timeout(Duration::from_millis(500)).is_err(),
        "a closed stdin is not an exit"
    );
    assert!(is_alive(shell));
    let write = handle.write_stdin(b"late\r\n", &cid()).unwrap_err();
    assert_eq!(write.code(), "process.write_failed");
    let exit = handle.stop(Duration::from_millis(200), &cid()).unwrap();
    assert_eq!(exit.state, ProcessState::Killed);
    assert!(!is_alive(shell));
}

#[test]
fn a_process_that_ignores_the_graceful_stop_is_killed_with_its_whole_tree() {
    let fixture = Fixture::new();
    let (handle, _recorder, exits) =
        fixture.spawn("cmd.exe", &["/d", "/c", "ping -n 60 127.0.0.1 >nul"]);
    let shell = fixture.started_pid();
    let children = wait_for_children(shell, 1);

    let exit = handle.stop(Duration::from_millis(200), &cid()).unwrap();

    assert_eq!(exit.state, ProcessState::Killed);
    assert_eq!(
        exits.try_recv().unwrap(),
        exit,
        "the observer got it before stop returned"
    );
    assert!(!is_alive(shell));
    for child in children {
        assert!(!is_alive(child), "child {child} survived its tree");
    }
    assert_eq!(fixture.event_types(), ["process.started", "process.killed"]);
}

#[test]
fn what_an_exited_process_leaves_behind_is_ended_too() {
    let fixture = Fixture::new();

    let (_handle, _recorder, exits) = fixture.spawn(
        "cmd.exe",
        &[
            "/d",
            "/c",
            "start /b ping -n 60 127.0.0.1 >nul & ping -n 2 127.0.0.1 >nul",
        ],
    );
    let shell = fixture.started_pid();
    let children = wait_for_children(shell, 1);

    let exit = exits.recv_timeout(WAIT).unwrap();
    assert_eq!(exit.state, ProcessState::Exited);
    for child in children {
        assert!(!is_alive(child), "child {child} was left behind");
    }
}

#[test]
fn an_unrequested_failing_exit_is_a_crash() {
    let fixture = Fixture::new();

    let (_handle, _recorder, exits) = fixture.spawn("cmd.exe", &["/d", "/c", "exit 3"]);

    let exit = exits.recv_timeout(WAIT).unwrap();
    assert_eq!(exit.state, ProcessState::Crashed);
    assert_eq!(exit.exit_code, Some(3));
    let crashed = fixture.bus.published().pop().unwrap();
    assert_eq!(crashed.event_type, "process.crashed");
    assert_eq!(crashed.payload["exit_code"], 3);
}

#[test]
fn dropping_the_handle_of_a_running_process_ends_its_tree() {
    let fixture = Fixture::new();
    let (handle, _recorder, exits) = fixture.spawn("PING.EXE", &["-n", "60", "127.0.0.1"]);
    let pid = fixture.started_pid();

    drop(handle);

    assert_eq!(
        exits.recv_timeout(WAIT).unwrap().state,
        ProcessState::Killed
    );
    assert!(!is_alive(pid));
}

/// Stops its own process when told of the exit, as an owner reacting to a
/// crash would.
struct StopsOnExit {
    handle: Mutex<Option<Box<dyn ProcessHandle>>>,
    stopped: Mutex<Sender<Result<ProcessExit, CortexError>>>,
}

impl ProcessObserver for StopsOnExit {
    fn on_output(&self, _stream: OutputStream, _line: &str) {}

    fn on_terminal_output(&self, _bytes: &[u8]) {}

    fn on_exit(&self, _exit: &ProcessExit) {
        let handle = self.handle.lock().unwrap_or_else(PoisonError::into_inner);
        let stopped = handle
            .as_ref()
            .expect("the handle was kept before the exit")
            .stop(GRACE, &cid());
        let _ = self
            .stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(stopped);
    }
}

#[test]
fn a_stop_from_the_report_of_the_exit_returns_that_exit_at_once() {
    let fixture = Fixture::new();
    let (stopped, results) = mpsc::channel();
    let observer = Arc::new(StopsOnExit {
        handle: Mutex::new(None),
        stopped: Mutex::new(stopped),
    });
    let spec = fixture.spec(
        system32("cmd.exe"),
        &["/d", "/c", "ping -n 2 127.0.0.1 >nul & exit 3"],
    );
    let handle = fixture
        .processes
        .spawn(spec, observer.clone(), &cid())
        .unwrap();
    *observer.handle.lock().unwrap() = Some(handle);

    // Waiting for itself would take the grace period plus the kill timeout.
    let exit = results
        .recv_timeout(Duration::from_secs(4))
        .unwrap()
        .unwrap();

    assert_eq!(exit.state, ProcessState::Crashed);
    assert_eq!(exit.exit_code, Some(3));
}

/// A recorder whose callbacks panic after recording: on the line `boom`, on
/// every terminal chunk and on the exit.
struct Panicky(Arc<Recorder>);

impl ProcessObserver for Panicky {
    fn on_output(&self, stream: OutputStream, line: &str) {
        self.0.on_output(stream, line);
        assert_ne!(line, "boom", "the observer refuses this line");
    }

    fn on_terminal_output(&self, bytes: &[u8]) {
        self.0.on_terminal_output(bytes);
        panic!("the observer refuses this chunk");
    }

    fn on_exit(&self, exit: &ProcessExit) {
        self.0.on_exit(exit);
        panic!("the observer refuses the exit");
    }
}

/// Polls until the `callback` fields of the `event` records of `log` satisfy
/// `holds`, for at most `WAIT`.
fn wait_for_log(log: &RecordingLog, event: &str, holds: impl Fn(&[String]) -> bool) {
    let deadline = Instant::now() + WAIT;
    while !holds(&log.texts(event, "callback")) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {event}; saw {:?}",
            log.texts(event, "callback")
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn an_observer_that_panics_neither_stops_the_reading_nor_hides_the_exit() {
    let log = Arc::new(RecordingLog::default());
    let fixture = Fixture::with_log(log.clone());
    let (recorder, exits) = Recorder::new();

    let handle = fixture
        .processes
        .spawn(
            fixture.spec(
                system32("cmd.exe"),
                &["/d", "/c", "echo first&echo boom&echo boom&echo last"],
            ),
            Arc::new(Panicky(recorder.clone())),
            &cid(),
        )
        .expect("the process starts");

    let exit = exits.recv_timeout(WAIT).unwrap();
    assert_eq!(exit.state, ProcessState::Exited);
    assert_eq!(
        recorder.lines(OutputStream::Stdout),
        ["first", "boom", "boom", "last"],
        "the lines after the one that panicked are still delivered"
    );
    let asked = Instant::now();
    assert_eq!(
        handle.stop(GRACE, &cid()).unwrap(),
        exit,
        "the exit is recorded although its report panicked"
    );
    assert!(asked.elapsed() < STOP_BOUND);
    wait_for_log(&log, "process.observer_panicked", |callbacks| {
        callbacks.len() >= 2
    });
    let mut callbacks = log.texts("process.observer_panicked", "callback");
    callbacks.sort();
    assert_eq!(
        callbacks,
        ["on_exit", "on_output"],
        "one record per callback, though `boom` panicked twice"
    );
    assert_eq!(
        log.reasons_of("on_exit"),
        ["the observer refuses the exit"],
        "a literal message is logged"
    );
    let line_reason = log.reasons_of("on_output").concat();
    assert!(!line_reason.contains("boom"), "{line_reason}");
    assert!(
        line_reason.contains("not logged"),
        "a message built from the line is not logged: {line_reason}"
    );
}

#[test]
fn a_terminal_observer_that_panics_keeps_receiving_the_output_and_the_exit() {
    let log = Arc::new(RecordingLog::default());
    let fixture = Fixture::with_log(log.clone());
    let (recorder, exits) = Recorder::new();
    let mut spec = fixture.spec(
        system32("cmd.exe"),
        &[
            "/d",
            "/c",
            "echo first& ping -n 2 127.0.0.1 >nul& echo second",
        ],
    );
    spec.io = ProcessIo::PseudoConsole(size(80, 24));

    let _handle = fixture
        .processes
        .spawn(spec, Arc::new(Panicky(recorder.clone())), &cid())
        .expect("the process starts in its console");

    wait_for_text(&recorder, "the second line", |text| text.contains("second"));
    let exit = exits.recv_timeout(WAIT).unwrap();
    assert_eq!(exit.state, ProcessState::Exited);
    wait_for_log(&log, "process.observer_panicked", |callbacks| {
        callbacks.contains(&"on_exit".to_owned())
    });
    let callbacks = log.texts("process.observer_panicked", "callback");
    assert_eq!(
        callbacks
            .iter()
            .filter(|callback| *callback == "on_terminal_output")
            .count(),
        1,
        "every chunk panicked and one record was written: {callbacks:?}"
    );
}

#[test]
fn a_launch_that_fails_is_a_structured_error_and_leaves_nothing() {
    let fixture = Fixture::new();
    let (recorder, _exits) = Recorder::new();

    let missing: CortexError = fixture
        .processes
        .spawn(
            fixture.spec(fixture.dir.path().join("missing.exe"), &[]),
            recorder.clone(),
            &cid(),
        )
        .err()
        .unwrap();
    let mut bad_dir = fixture.spec(system32("cmd.exe"), &["/c", "exit 0"]);
    bad_dir.working_dir = fixture.dir.path().join("does not exist");
    let no_dir: CortexError = fixture
        .processes
        .spawn(bad_dir, recorder, &cid())
        .err()
        .unwrap();

    for error in [missing, no_dir] {
        assert_eq!(error.code(), "process.spawn_failed");
        assert!(error.remediation().is_some());
        assert!(std::error::Error::source(&error).is_some());
    }
    assert!(fixture.bus.published().is_empty(), "nothing was started");
}

/// A program started outside any job, the way a Cortex that crashed left its
/// runtime behind. Ended when dropped, so a failing test leaves nothing.
struct Survivor(Child);

impl Survivor {
    fn start(program: &str, args: &[&str]) -> Self {
        Self(
            Command::new(system32(program))
                .args(args)
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }

    /// Creation time and image path, as the OS reports them.
    fn identity(&self) -> (u64, String) {
        let handle = self.0.as_raw_handle();
        let mut created = FILETIME::default();
        let (mut exited, mut kernel, mut user) = (created, created, created);
        // SAFETY: the handle is the child's own and every pointer is valid.
        let queried =
            unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) };
        assert_ne!(queried, 0);
        let mut buffer = vec![0_u16; 32_768];
        let mut length = buffer.len() as u32;
        // SAFETY: the handle is the child's own; `length` is the buffer's size.
        let queried =
            unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length) };
        assert_ne!(queried, 0);
        (
            (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime),
            String::from_utf16_lossy(&buffer[..length as usize]),
        )
    }
}

impl Drop for Survivor {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn record(name: &str, pid: u32, os_created: u64, executable: &str) -> Value {
    json!({
        "process_id": name,
        "session_id": "session-1",
        "agent_id": "agent-1",
        "pid": pid,
        "os_created": os_created,
        "executable": executable,
        "started_at": 1_000,
    })
}

#[test]
fn a_running_process_is_recorded_with_its_identity_and_listed_until_it_ends() {
    let fixture = Fixture::new();
    let (handle, _recorder, _exits) = fixture.spawn("PING.EXE", &["-n", "60", "127.0.0.1"]);
    let pid = fixture.started_pid();

    let records = fixture.records();
    assert_eq!(records.len(), 1, "the record exists while the process runs");
    let record = &records[0];
    assert_eq!(record["pid"], pid);
    assert_eq!(record["agent_id"], "agent-1");
    assert_eq!(record["session_id"], "session-1");
    assert!(record["os_created"].as_u64().unwrap() > 0);
    assert!(
        record["executable"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .ends_with("\\system32\\ping.exe")
    );
    let listed = fixture.processes.processes();
    assert_eq!(listed.len(), 1);
    let snapshot = &listed[0];
    assert_eq!(
        snapshot.process_id.as_str(),
        record["process_id"].as_str().unwrap()
    );
    assert_eq!(snapshot.pid, pid);
    assert_eq!(snapshot.parent_pid, std::process::id());
    assert_eq!(snapshot.command, "PING.EXE -n 60 127.0.0.1");
    assert_eq!(snapshot.state, ProcessState::Running);
    assert_eq!(snapshot.owner.agent_id.as_str(), "agent-1");
    // QUAL-007: the working set of a live process is reported.
    assert!(
        snapshot.memory_bytes.is_some_and(|bytes| bytes > 0),
        "{:?}",
        snapshot.memory_bytes
    );

    handle.stop(Duration::from_millis(200), &cid()).unwrap();

    assert!(
        fixture.records().is_empty(),
        "the record is gone with the tree"
    );
    assert!(fixture.processes.processes().is_empty());
}

#[test]
fn the_record_of_a_process_that_exited_is_gone_when_its_exit_is_reported() {
    let fixture = Fixture::new();

    let (_handle, _recorder, exits) = fixture.spawn("cmd.exe", &["/d", "/c", "exit 0"]);

    exits.recv_timeout(WAIT).unwrap();
    assert!(fixture.records().is_empty());
}

#[test]
fn a_process_whose_record_cannot_be_written_never_runs() {
    let fixture = Fixture::new();
    // A directory where the record file belongs: reading it fails.
    fs::create_dir(fixture.data.path().join("processes.json")).unwrap();
    let (recorder, _exits) = Recorder::new();

    let error = fixture
        .processes
        .spawn(
            fixture.spec(system32("PING.EXE"), &["-n", "60", "127.0.0.1"]),
            recorder,
            &cid(),
        )
        .err()
        .unwrap();

    assert_eq!(error.code(), "process.record_failed");
    assert!(error.remediation().is_some());
    assert!(std::error::Error::source(&error).is_some());
    assert!(fixture.bus.published().is_empty(), "nothing was started");
    assert!(fixture.processes.processes().is_empty());
    fs::remove_dir(fixture.dir.path())
        .expect("a process left behind would hold its working directory");
}

/// The same failure in a pseudoconsole: the spawn fails at once (closing the
/// undrained console must not wait) and nothing of it is left.
#[test]
fn a_console_process_whose_record_cannot_be_written_never_runs() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.data.path().join("processes.json")).unwrap();
    let (recorder, _exits) = Recorder::new();
    let mut spec = fixture.spec(system32("cmd.exe"), &["/d"]);
    spec.io = ProcessIo::PseudoConsole(size(80, 24));

    let started = Instant::now();
    let error = fixture
        .processes
        .spawn(spec, recorder, &cid())
        .err()
        .unwrap();

    assert_eq!(error.code(), "process.record_failed");
    assert!(started.elapsed() < WAIT, "the failed spawn returned");
    assert!(fixture.bus.published().is_empty(), "nothing was started");
    assert!(fixture.processes.processes().is_empty());
    fs::remove_dir(fixture.dir.path())
        .expect("a process left behind would hold its working directory");
}

#[test]
fn recovery_ends_a_live_orphan_and_what_it_started_and_a_second_run_finds_nothing() {
    let fixture = Fixture::new();
    let shell = Survivor::start(
        "cmd.exe",
        &[
            "/d",
            "/c",
            "start /b ping -n 60 127.0.0.1 >nul & ping -n 60 127.0.0.1 >nul",
        ],
    );
    let children = wait_for_children(shell.pid(), 2);
    let (created, executable) = shell.identity();
    fixture.write_records(&[record("orphan-1", shell.pid(), created, &executable)]);

    let outcome = fixture.processes.reconcile_orphans(&cid()).unwrap();

    assert_eq!(
        outcome,
        OrphanReconciliation {
            terminated: 1,
            dropped: 0
        }
    );
    assert!(!is_alive(shell.pid()));
    for child in children {
        assert!(!is_alive(child), "child {child} of the orphan survived");
    }
    let detected: Vec<_> = fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type == "process.orphan_detected")
        .collect();
    assert_eq!(detected.len(), 1);
    assert_eq!(detected[0].source, "ProcessManager");
    assert_eq!(
        detected[0].payload,
        json!({
            "process_id": "orphan-1",
            "pid": shell.pid(),
            "agent_id": "agent-1",
            "session_id": "session-1",
        })
    );
    assert!(fixture.records().is_empty());
    assert_eq!(
        fixture.processes.reconcile_orphans(&cid()).unwrap(),
        OrphanReconciliation::default(),
        "recovery is idempotent"
    );
}

#[test]
fn recovery_drops_a_record_of_a_gone_process_and_never_touches_a_reused_pid() {
    let fixture = Fixture::new();
    let mut gone = Survivor::start("cmd.exe", &["/d", "/c", "exit 0"]);
    gone.0.wait().unwrap();
    let gone_pid = gone.pid();
    drop(gone);
    let stranger = Survivor::start("PING.EXE", &["-n", "60", "127.0.0.1"]);
    let (created, executable) = stranger.identity();
    fixture.write_records(&[
        record("gone", gone_pid, 1, "C:\\Gone\\cmd.exe"),
        // The PID of a live program that is not the recorded process: another
        // creation time, then another executable.
        record("other-time", stranger.pid(), created - 1, &executable),
        record(
            "other-image",
            stranger.pid(),
            created,
            "C:\\Other\\ping.exe",
        ),
    ]);

    let outcome = fixture.processes.reconcile_orphans(&cid()).unwrap();

    assert_eq!(
        outcome,
        OrphanReconciliation {
            terminated: 0,
            dropped: 3
        }
    );
    assert!(
        is_alive(stranger.pid()),
        "a process that is not the recorded one is never touched"
    );
    assert!(fixture.records().is_empty());
    assert!(
        fixture
            .bus
            .published()
            .iter()
            .all(|event| event.event_type != "process.orphan_detected")
    );
}

#[test]
fn a_record_that_cannot_be_read_stops_the_recovery_and_is_not_rewritten() {
    let fixture = Fixture::new();
    let file = fixture.data.path().join("processes.json");
    fs::write(&file, "{ not json").unwrap();

    let error = fixture.processes.reconcile_orphans(&cid()).unwrap_err();

    assert_eq!(error.code(), "storage.corrupt_record");
    assert!(error.remediation().unwrap().contains("Task Manager"));
    assert!(std::error::Error::source(&error).is_some());
    assert_eq!(fs::read_to_string(file).unwrap(), "{ not json");
}

// ---- Pseudoconsole (ConPTY), ADR 0006 ------------------------------------

fn size(cols: u16, rows: u16) -> TerminalSize {
    TerminalSize::parse(cols, rows, &cid()).unwrap()
}

impl Fixture {
    /// A process of `program` in a pseudoconsole of `size`.
    fn spawn_in_console(
        &self,
        program: &str,
        args: &[&str],
        size: TerminalSize,
    ) -> (Box<dyn ProcessHandle>, Arc<Recorder>, Receiver<ProcessExit>) {
        let (recorder, exits) = Recorder::new();
        let mut spec = self.spec(system32(program), args);
        spec.io = ProcessIo::PseudoConsole(size);
        let handle = self
            .processes
            .spawn(spec, recorder.clone(), &cid())
            .expect("the process starts in its console");
        (handle, recorder, exits)
    }
}

/// Polls the terminal text until `holds`, for at most `WAIT`; a timeout shows
/// what the terminal printed.
fn wait_for_text(recorder: &Recorder, what: &str, holds: impl Fn(&str) -> bool) {
    let deadline = Instant::now() + WAIT;
    while !holds(&recorder.terminal_text()) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; the terminal printed {:?}",
            recorder.terminal_text()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// What a terminal shows of `raw`: its text without the VT control sequences.
fn plain(raw: &str) -> String {
    let mut shown = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            shown.push(c);
            continue;
        }
        match chars.next() {
            // CSI: up to its final byte.
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // OSC: up to BEL.
            Some(']') => {
                for c in chars.by_ref() {
                    if c == '\u{7}' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    shown
}

/// `(lines, columns)` as `mode con` reports them, in any language: the first
/// two numbers after its `CON:` header, once the third (the keyboard rate)
/// shows that the second is complete.
fn console_geometry(raw: &str) -> Option<(u32, u32)> {
    let text = plain(raw);
    let report = &text[text.rfind("CON:")?..];
    let mut numbers = report
        .split(|c: char| !c.is_ascii_digit())
        .filter(|token| !token.is_empty())
        .map(|token| token.parse::<u32>().unwrap());
    let (lines, columns, _rate) = (numbers.next()?, numbers.next()?, numbers.next()?);
    Some((lines, columns))
}

#[test]
fn an_interactive_process_in_a_pseudoconsole_streams_its_terminal_takes_input_and_is_resized() {
    let fixture = Fixture::new();
    let (handle, recorder, _exits) = fixture.spawn_in_console("cmd.exe", &["/d"], size(80, 24));
    let shell = fixture.started_pid();

    // The output arrives through the console, not through the test's own
    // (redirected) standard handles, which the child never gets.
    wait_for_text(&recorder, "the banner", |text| {
        text.contains("Microsoft Windows")
    });
    assert!(
        recorder.lines(OutputStream::Stdout).is_empty()
            && recorder.lines(OutputStream::Stderr).is_empty(),
        "a terminal has no lines"
    );
    handle.write_stdin(b"echo hello-pty\r", &cid()).unwrap();
    wait_for_text(&recorder, "the echo and the output", |text| {
        text.matches("hello-pty").count() >= 2
    });
    handle.resize_terminal(size(100, 30), &cid()).unwrap();
    handle.write_stdin(b"mode con\r", &cid()).unwrap();
    wait_for_text(&recorder, "mode con", |text| {
        console_geometry(text).is_some()
    });
    assert_eq!(
        console_geometry(&recorder.terminal_text()),
        Some((30, 100)),
        "the console took the new size"
    );
    assert_eq!(fixture.event_types(), ["process.started"]);
    let records = fixture.records();
    assert_eq!(records.len(), 1, "the record exists while the process runs");
    assert_eq!(records[0]["pid"], shell);
    assert!(
        records[0]["executable"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .ends_with("\\system32\\cmd.exe")
    );

    let exit = handle.stop(GRACE, &cid()).unwrap();

    assert!(
        matches!(exit.state, ProcessState::Exited | ProcessState::Killed),
        "{exit:?}"
    );
    assert!(!is_alive(shell));
    assert!(
        fixture.records().is_empty(),
        "the record went with the tree"
    );
    assert!(fixture.processes.processes().is_empty());
    assert_eq!(handle.stop(GRACE, &cid()).unwrap(), exit, "idempotent");
    assert!(!recorder.late_bytes.load(Ordering::SeqCst));
    let written = handle.write_stdin(b"late\r", &cid());
    assert!(written.is_err(), "a closed console takes nothing");
    assert!(handle.resize_terminal(size(80, 24), &cid()).is_err());
}

#[test]
fn a_terminal_process_that_ends_by_itself_reports_its_last_bytes_and_then_its_exit() {
    let fixture = Fixture::new();

    let (_handle, recorder, exits) = fixture.spawn_in_console(
        "cmd.exe",
        &["/d", "/c", "echo last-words&exit 3"],
        size(80, 24),
    );

    let exit = exits.recv_timeout(WAIT).unwrap();
    assert_eq!(exit.state, ProcessState::Crashed);
    assert_eq!(exit.exit_code, Some(3));
    assert!(recorder.terminal_text().contains("last-words"));
    thread::sleep(Duration::from_millis(200));
    assert!(
        !recorder.late_bytes.load(Ordering::SeqCst),
        "nothing follows the exit"
    );
    assert_eq!(
        fixture.event_types(),
        ["process.started", "process.crashed"]
    );
    assert!(fixture.records().is_empty());
}

// ---- Environment, ADR 0008 -----------------------------------------------

const PROBE_VALUE: &str = "probe value 42";

fn probe() -> Vec<EnvVar> {
    vec![EnvVar {
        name: "CORTEX_PROBE".to_owned(),
        value: Secret::new(PROBE_VALUE),
    }]
}

/// The added variable reaches the process next to what it inherits, and is
/// neither recorded nor listed.
#[test]
fn a_pipes_process_gets_the_added_variables_on_top_of_the_inherited_ones() {
    let fixture = Fixture::new();
    let (recorder, exits) = Recorder::new();
    let mut spec = fixture.spec(
        system32("cmd.exe"),
        &[
            "/d",
            "/c",
            "echo [%CORTEX_PROBE%]&echo [%SystemRoot%]&ping -n 3 127.0.0.1 >nul",
        ],
    );
    spec.environment = probe();

    let _handle = fixture
        .processes
        .spawn(spec, recorder.clone(), &cid())
        .unwrap();

    let listed = fixture.processes.processes();
    assert_eq!(listed.len(), 1);
    assert!(
        !listed[0].command.contains(PROBE_VALUE),
        "{}",
        listed[0].command
    );
    assert!(
        !fixture
            .records()
            .iter()
            .any(|record| record.to_string().contains(PROBE_VALUE))
    );
    assert_eq!(exits.recv_timeout(WAIT).unwrap().exit_code, Some(0));
    let system_root = std::env::var("SystemRoot").unwrap();
    assert_eq!(
        recorder.lines(OutputStream::Stdout),
        [format!("[{PROBE_VALUE}]"), format!("[{system_root}]")]
    );
}

#[test]
fn a_terminal_process_gets_the_added_variables_on_top_of_the_inherited_ones() {
    let fixture = Fixture::new();
    let (recorder, exits) = Recorder::new();
    let mut spec = fixture.spec(
        system32("cmd.exe"),
        &["/d", "/c", "echo [%CORTEX_PROBE%]&echo [%SystemRoot%]"],
    );
    spec.io = ProcessIo::PseudoConsole(size(80, 24));
    spec.environment = probe();

    let _handle = fixture
        .processes
        .spawn(spec, recorder.clone(), &cid())
        .unwrap();

    assert_eq!(exits.recv_timeout(WAIT).unwrap().exit_code, Some(0));
    let system_root = std::env::var("SystemRoot").unwrap();
    wait_for_text(&recorder, "both variables", |text| {
        let shown = plain(text);
        shown.contains(&format!("[{PROBE_VALUE}]")) && shown.contains(&format!("[{system_root}]"))
    });
}

#[test]
fn a_variable_the_os_cannot_represent_is_refused_before_anything_starts() {
    for (name, value) in [
        ("", "x"),
        ("A=B", "x"),
        ("A\0B", "x"),
        ("CORTEX_PROBE", "a\0b"),
    ] {
        let fixture = Fixture::new();
        let (recorder, _exits) = Recorder::new();
        let mut spec = fixture.spec(system32("cmd.exe"), &["/d", "/c", "exit 0"]);
        spec.environment = vec![EnvVar {
            name: name.to_owned(),
            value: Secret::new(value),
        }];

        let error = fixture
            .processes
            .spawn(spec, recorder, &cid())
            .err()
            .unwrap();

        assert_eq!(error.code(), "process.invalid_environment", "{name:?}");
        assert!(fixture.bus.published().is_empty(), "nothing was started");
        assert!(fixture.records().is_empty());
    }
}

#[test]
fn a_terminal_process_that_exits_normally_is_exited() {
    let fixture = Fixture::new();

    let (_handle, _recorder, exits) =
        fixture.spawn_in_console("cmd.exe", &["/d", "/c", "exit 0"], size(80, 24));

    let exit = exits.recv_timeout(WAIT).unwrap();
    assert_eq!(exit.state, ProcessState::Exited);
    assert_eq!(exit.exit_code, Some(0));
}

#[test]
fn stopping_a_terminal_ends_its_whole_tree_gracefully_or_by_force_and_leaves_no_record() {
    for grace in [GRACE, Duration::ZERO] {
        let fixture = Fixture::new();
        let (handle, _recorder, exits) = fixture.spawn_in_console(
            "cmd.exe",
            &["/d", "/c", "ping -n 60 127.0.0.1 >nul"],
            size(80, 24),
        );
        let shell = fixture.started_pid();
        let children = wait_for_children(shell, 1);

        let exit = handle.stop(grace, &cid()).unwrap();

        if grace.is_zero() {
            assert_eq!(exit.state, ProcessState::Killed, "no time to ask nicely");
        } else {
            assert!(
                matches!(exit.state, ProcessState::Exited | ProcessState::Killed),
                "{exit:?}"
            );
        }
        assert_eq!(
            exits.try_recv().unwrap(),
            exit,
            "reported before stop returns"
        );
        assert!(!is_alive(shell));
        for child in children {
            assert!(!is_alive(child), "child {child} survived its tree");
        }
        assert!(fixture.records().is_empty());
        assert!(fixture.processes.processes().is_empty());
    }
}

/// A terminal that floods its output, stopped with a short grace or none: the
/// stop returns, the tree is gone, and the exit is reported once, after the
/// last byte.
#[test]
fn stopping_a_terminal_that_floods_its_output_returns_and_reports_one_exit_after_the_last_byte() {
    for grace in [Duration::from_millis(300), Duration::ZERO] {
        let fixture = Fixture::new();
        let (handle, recorder, exits) = fixture.spawn_in_console(
            "cmd.exe",
            &["/d", "/c", "for /l %i in (1,1,1000000) do @echo %i"],
            size(80, 24),
        );
        let shell = fixture.started_pid();
        wait_for_text(&recorder, "the flood", |text| text.len() >= 16 * 1024);
        assert!(
            is_alive(shell),
            "the flood is still going when it is stopped"
        );

        let started = Instant::now();
        let exit = handle.stop(grace, &cid()).unwrap();
        let took = started.elapsed();

        assert!(took < STOP_BOUND, "{grace:?}: the stop took {took:?}");
        if grace.is_zero() {
            assert_eq!(exit.state, ProcessState::Killed, "no time to ask nicely");
        } else {
            assert!(
                matches!(exit.state, ProcessState::Exited | ProcessState::Killed),
                "{exit:?}"
            );
        }
        assert!(!is_alive(shell));
        assert!(fixture.records().is_empty());
        assert!(fixture.processes.processes().is_empty());
        assert_eq!(
            exits.try_recv().unwrap(),
            exit,
            "reported before stop returns"
        );
        assert!(exits.try_recv().is_err(), "the exit is reported once");
        let ended = if exit.state == ProcessState::Killed {
            "process.killed"
        } else {
            "process.exited"
        };
        assert_eq!(fixture.event_types(), ["process.started", ended]);
        assert!(
            !recorder.late_bytes.load(Ordering::SeqCst),
            "nothing follows the exit"
        );
        assert_eq!(handle.stop(GRACE, &cid()).unwrap(), exit, "idempotent");
    }
}

#[test]
fn dropping_the_handle_of_a_running_terminal_ends_its_tree() {
    let fixture = Fixture::new();
    let (handle, _recorder, exits) = fixture.spawn_in_console("cmd.exe", &["/d"], size(80, 24));
    let shell = fixture.started_pid();

    drop(handle);

    assert_eq!(
        exits.recv_timeout(WAIT).unwrap().state,
        ProcessState::Killed
    );
    assert!(!is_alive(shell));
    assert!(fixture.records().is_empty());
}

#[test]
fn a_pipes_process_is_not_a_terminal_and_cannot_be_resized() {
    let fixture = Fixture::new();
    let (handle, _recorder, _exits) = fixture.spawn("findstr.exe", &["^"]);

    let error = handle.resize_terminal(size(100, 30), &cid()).unwrap_err();
    handle.stop(GRACE, &cid()).unwrap();

    assert_eq!(error.code(), "process.not_a_terminal");
}

#[test]
fn the_input_of_a_pseudoconsole_cannot_be_closed_and_the_terminal_keeps_working() {
    let fixture = Fixture::new();
    let (handle, _recorder, _exits) = fixture.spawn_in_console("cmd.exe", &["/d"], size(80, 24));

    let error = handle.close_stdin(&cid()).unwrap_err();

    assert_eq!(error.code(), "process.stdin_not_closable");
    handle.write_stdin(b"\r", &cid()).unwrap();
    handle.stop(Duration::from_millis(300), &cid()).unwrap();
}

#[test]
fn a_terminal_launch_that_fails_is_a_structured_error_and_leaves_nothing() {
    let fixture = Fixture::new();
    let (recorder, _exits) = Recorder::new();
    let mut missing = fixture.spec(fixture.dir.path().join("missing.exe"), &[]);
    missing.io = ProcessIo::PseudoConsole(size(80, 24));
    let mut bad_dir = fixture.spec(system32("cmd.exe"), &["/c", "exit 0"]);
    bad_dir.working_dir = fixture.dir.path().join("does not exist");
    bad_dir.io = ProcessIo::PseudoConsole(size(80, 24));

    for spec in [missing, bad_dir] {
        let error = fixture
            .processes
            .spawn(spec, recorder.clone(), &cid())
            .err()
            .unwrap();

        assert_eq!(error.code(), "process.spawn_failed");
        assert!(error.remediation().is_some());
        assert!(std::error::Error::source(&error).is_some());
    }
    assert!(fixture.bus.published().is_empty(), "nothing was started");
    assert!(fixture.records().is_empty());
    assert!(fixture.processes.processes().is_empty());
}

#[test]
fn a_terminal_process_is_launched_from_a_path_with_spaces_with_an_argument_with_spaces() {
    let fixture = Fixture::new();
    // The directory's name has a space, so the executable's path needs quoting.
    let shell = fixture.dir.path().join("my shell.exe");
    fs::copy(system32("cmd.exe"), &shell).unwrap();
    let (recorder, exits) = Recorder::new();
    let mut spec = fixture.spec(shell, &["/d", "/c", "echo one two&exit 4"]);
    spec.io = ProcessIo::PseudoConsole(size(120, 24));

    let _handle = fixture
        .processes
        .spawn(spec, recorder.clone(), &cid())
        .unwrap();

    let exit = exits.recv_timeout(WAIT).unwrap();
    assert_eq!(exit.exit_code, Some(4));
    assert!(recorder.terminal_text().contains("one two"));
}
