//! The Process Manager against real Windows processes: separate streams,
//! stdin, graceful and forced ends, and no process of a tree left behind.
#![cfg(windows)]

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::error::CortexError;
use cortex_domain::ids::{AgentId, CorrelationId, SessionId};
use cortex_domain::ports::{LogPort, LogRecord, ProcessHandle, ProcessObserver, ProcessPort};
use cortex_domain::process::{OutputStream, ProcessExit, ProcessOwner, ProcessSpec, ProcessState};
use cortex_domain::testing::{FakeClock, RecordingEventBus, SequentialIds};
use cortex_infrastructure::processes::LocalProcesses;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, STILL_ACTIVE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

const GRACE: Duration = Duration::from_secs(5);
const WAIT: Duration = Duration::from_secs(20);

struct NoLog;

impl LogPort for NoLog {
    fn log(&self, _record: LogRecord) {}
}

/// Records the lines of each stream and announces the exit.
struct Recorder {
    lines: Mutex<Vec<(OutputStream, String)>>,
    exits: Mutex<Sender<ProcessExit>>,
}

impl Recorder {
    fn new() -> (Arc<Self>, Receiver<ProcessExit>) {
        let (sender, receiver) = mpsc::channel();
        let recorder = Arc::new(Self {
            lines: Mutex::default(),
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
}

impl ProcessObserver for Recorder {
    fn on_output(&self, stream: OutputStream, line: &str) {
        self.lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((stream, line.to_owned()));
    }

    fn on_exit(&self, exit: &ProcessExit) {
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
    /// A working directory whose path has spaces.
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let bus = Arc::new(RecordingEventBus::new());
        Self {
            processes: LocalProcesses::new(
                bus.clone(),
                Arc::new(SequentialIds::new("id")),
                Arc::new(FakeClock::new(1_000)),
                Arc::new(NoLog),
            ),
            bus,
            dir: tempfile::Builder::new()
                .prefix("Cortex process ")
                .tempdir()
                .unwrap(),
        }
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
            owner: ProcessOwner {
                session_id: SessionId::from_string("session-1"),
                agent_id: AgentId::from_string("agent-1"),
            },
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

/// The children `pid` has started, once it has at least one.
fn wait_for_children(pid: u32) -> Vec<u32> {
    let deadline = Instant::now() + WAIT;
    loop {
        let children = children_of(pid);
        if !children.is_empty() {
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
fn a_process_that_ignores_the_graceful_stop_is_killed_with_its_whole_tree() {
    let fixture = Fixture::new();
    let (handle, _recorder, exits) =
        fixture.spawn("cmd.exe", &["/d", "/c", "ping -n 60 127.0.0.1 >nul"]);
    let shell = fixture.started_pid();
    let children = wait_for_children(shell);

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
    let children = wait_for_children(shell);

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
