use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

use cortex_domain::agent::InteractionMode;
use cortex_domain::ids::{AgentId, SessionId};
use cortex_domain::process::{OrphanReconciliation, ProcessSnapshot, ProcessState};
use cortex_domain::terminal::TerminalSize;
use cortex_domain::testing::SequentialIds;
use cortex_domain::testing::runtime_contract::{self, RuntimeContractHarness};

use super::*;

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("corr"))
}

/// Records what the adapter asks of the Process Manager.
#[derive(Default)]
struct FakeProcesses {
    launched: Mutex<Vec<Launched>>,
    /// The stderr line of a process that ends as soon as it is launched.
    dies_at_launch: Mutex<Option<&'static str>>,
}

struct Launched {
    spec: ProcessSpec,
    observer: Arc<dyn ProcessObserver>,
    process: Arc<FakeProcess>,
}

#[derive(Default)]
struct FakeProcess {
    stdin: Mutex<Vec<String>>,
    sizes: Mutex<Vec<TerminalSize>>,
    stops: Mutex<Vec<Duration>>,
    ended: Mutex<Option<ProcessExit>>,
}

impl FakeProcesses {
    fn launched(&self) -> MutexGuard<'_, Vec<Launched>> {
        lock(&self.launched)
    }

    /// The observer and process of the only launch.
    fn only(&self) -> (Arc<dyn ProcessObserver>, Arc<FakeProcess>) {
        let launched = self.launched();
        assert_eq!(launched.len(), 1);
        (launched[0].observer.clone(), launched[0].process.clone())
    }
}

impl ProcessPort for FakeProcesses {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        _correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        let process = Arc::new(FakeProcess::default());
        if let Some(stderr) = *lock(&self.dies_at_launch) {
            let exit = ProcessExit {
                state: ProcessState::Crashed,
                exit_code: Some(1),
            };
            observer.on_output(OutputStream::Stderr, stderr);
            observer.on_exit(&exit);
            *lock(&process.ended) = Some(exit);
        }
        self.launched().push(Launched {
            spec,
            observer,
            process: process.clone(),
        });
        Ok(Box::new(FakeHandle {
            process_id: ProcessId::from_string("process-1"),
            process,
        }))
    }

    fn processes(&self) -> Vec<ProcessSnapshot> {
        Vec::new()
    }

    fn reconcile_orphans(
        &self,
        _correlation_id: &CorrelationId,
    ) -> Result<OrphanReconciliation, CortexError> {
        Ok(OrphanReconciliation::default())
    }
}

struct FakeHandle {
    process_id: ProcessId,
    process: Arc<FakeProcess>,
}

impl ProcessHandle for FakeHandle {
    fn process_id(&self) -> &ProcessId {
        &self.process_id
    }

    fn write_stdin(&self, data: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if lock(&self.process.ended).is_some() {
            return Err(CortexError::new(
                "process.write_failed",
                ErrorCategory::Integration,
                "The pipe is closed",
                correlation_id,
            ));
        }
        lock(&self.process.stdin).push(String::from_utf8(data.to_vec()).unwrap());
        Ok(())
    }

    fn resize_terminal(
        &self,
        size: TerminalSize,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if lock(&self.process.ended).is_some() {
            return Err(CortexError::new(
                "process.resize_failed",
                ErrorCategory::Integration,
                "The console is closed",
                correlation_id,
            ));
        }
        lock(&self.process.sizes).push(size);
        Ok(())
    }

    fn stop(
        &self,
        grace: Duration,
        _correlation_id: &CorrelationId,
    ) -> Result<ProcessExit, CortexError> {
        lock(&self.process.stops).push(grace);
        Ok(lock(&self.process.ended).unwrap_or(ProcessExit {
            state: ProcessState::Exited,
            exit_code: Some(0),
        }))
    }
}

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RuntimeEvent>>);

impl RecordingSink {
    fn events(&self) -> Vec<RuntimeEvent> {
        lock(&self.0).clone()
    }
}

impl RuntimeEventSink for RecordingSink {
    fn on_event(&self, event: RuntimeEvent) {
        lock(&self.0).push(event);
    }
}

struct Fixture {
    processes: Arc<FakeProcesses>,
    sink: Arc<RecordingSink>,
    runtime: ClaudeCodeRuntime,
    /// Holds the fake executable and serves as the project directory.
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("Claude Code ")
            .tempdir()
            .unwrap();
        let executable = dir.path().join(EXECUTABLE);
        fs::write(&executable, b"").unwrap();
        let processes = Arc::new(FakeProcesses::default());
        Self {
            runtime: ClaudeCodeRuntime::new(processes.clone(), Some(executable)),
            processes,
            sink: Arc::new(RecordingSink::default()),
            dir,
        }
    }

    fn request(&self, config: &[(&str, &str)]) -> RuntimeStartRequest {
        self.request_in(config, InteractionMode::Structured)
    }

    fn request_in(
        &self,
        config: &[(&str, &str)],
        interaction: InteractionMode,
    ) -> RuntimeStartRequest {
        let entries: BTreeMap<String, String> = config
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        RuntimeStartRequest {
            session_id: SessionId::from_string("session-1"),
            agent_id: AgentId::from_string("agent-1"),
            working_dir: self.dir.path().to_path_buf(),
            config: AgentConfig::parse(entries, &cid()).unwrap(),
            interaction,
            terminal_size: TerminalSize::default(),
            environment: Vec::new(),
        }
    }

    fn start(&self, config: &[(&str, &str)]) -> Result<Box<dyn RuntimeSession>, CortexError> {
        self.runtime
            .start(self.request(config), self.sink.clone(), &cid())
    }

    fn start_terminal(
        &self,
        config: &[(&str, &str)],
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        self.runtime.start(
            self.request_in(config, InteractionMode::Terminal),
            self.sink.clone(),
            &cid(),
        )
    }
}

fn parsed(line: &str) -> Value {
    serde_json::from_str(line.trim_end()).unwrap()
}

#[test]
fn launches_the_documented_command_in_the_project_and_asks_for_readiness_first() {
    let fixture = Fixture::new();

    fixture.start(&[("model", "haiku")]).unwrap();

    let launched = fixture.processes.launched();
    let spec = &launched[0].spec;
    assert_eq!(spec.executable, fixture.dir.path().join("claude.exe"));
    assert_eq!(
        spec.args,
        [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-prompts",
            "none",
            "--model",
            "haiku",
        ]
    );
    assert_eq!(spec.io, ProcessIo::Pipes);
    assert_eq!(spec.working_dir, fixture.dir.path());
    assert_eq!(spec.owner.session_id.as_str(), "session-1");
    assert_eq!(spec.owner.agent_id.as_str(), "agent-1");
    assert!(spec.environment.is_empty(), "the adapter adds no variable");
    let stdin = lock(&launched[0].process.stdin);
    assert_eq!(stdin.len(), 1);
    assert!(stdin[0].ends_with('\n'));
    assert_eq!(
        parsed(&stdin[0]),
        json!({
            "type": "control_request",
            "request_id": "cortex-initialize",
            "request": {"subtype": "initialize"},
        })
    );
}

#[test]
fn a_config_entry_the_runtime_does_not_understand_is_refused_before_launching() {
    let fixture = Fixture::new();

    for config in [&[("permission_mode", "bypass")][..], &[("model", "  ")][..]] {
        let error = fixture.start(config).err().unwrap();
        assert_eq!(error.code(), "runtime.invalid_config");
        assert_eq!(error.category(), ErrorCategory::User);
        assert!(error.remediation().unwrap().contains("`model`"));
    }
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn a_missing_executable_is_reported_with_how_to_fix_it_and_nothing_is_launched() {
    let fixture = Fixture::new();
    let runtime = ClaudeCodeRuntime::new(
        fixture.processes.clone(),
        Some(fixture.dir.path().join("missing").join("claude.exe")),
    );

    let error = runtime
        .start(fixture.request(&[]), fixture.sink.clone(), &cid())
        .err()
        .unwrap();

    assert_eq!(error.code(), "runtime.not_installed");
    assert_eq!(error.category(), ErrorCategory::Integration);
    assert!(error.message().contains("missing"));
    assert!(
        error
            .remediation()
            .unwrap()
            .contains("`runtimes.claude-code.executable`")
    );
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn the_executable_is_the_first_claude_exe_in_path() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    fs::write(second.path().join("claude.exe"), b"").unwrap();
    fs::write(second.path().join("claude.cmd"), b"").unwrap();
    let path: OsString = env::join_paths([first.path(), second.path()]).unwrap();

    assert_eq!(find_in_path(&path), Some(second.path().join("claude.exe")));
    assert_eq!(
        find_in_path(&env::join_paths([first.path()]).unwrap()),
        None
    );
}

#[test]
fn ready_only_once_the_initialize_request_is_answered() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    let early = session
        .wait_ready(Duration::from_millis(10), &cid())
        .unwrap_err();
    assert_eq!(early.code(), "runtime.start_failed");
    assert!(early.message().contains("did not answer"));

    observer.on_output(
        OutputStream::Stdout,
        r#"{"type":"control_response","response":{"subtype":"success","request_id":"other"}}"#,
    );
    assert!(
        session
            .wait_ready(Duration::from_millis(10), &cid())
            .is_err()
    );
    observer.on_output(
        OutputStream::Stdout,
        r#"{"type":"control_response","response":{"subtype":"success","request_id":"cortex-initialize","response":{"commands":[]}}}"#,
    );
    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
}

#[test]
fn a_refused_initialization_is_a_start_failure_with_its_reason() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    observer.on_output(
        OutputStream::Stdout,
        r#"{"type":"control_response","response":{"subtype":"error","request_id":"cortex-initialize","error":"not logged in"}}"#,
    );

    let error = session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap_err();
    assert_eq!(error.code(), "runtime.start_failed");
    assert!(error.message().contains("not logged in"));
}

#[test]
fn an_exit_during_startup_explains_itself_with_the_code_and_the_last_stderr_line() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();
    let exit = ProcessExit {
        state: ProcessState::Crashed,
        exit_code: Some(1),
    };

    observer.on_output(OutputStream::Stderr, "error: unknown option '--x'");
    observer.on_output(OutputStream::Stderr, "");
    observer.on_exit(&exit);

    let error = session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap_err();
    assert_eq!(
        error.message(),
        "Claude Code exited during startup (exit code 1): error: unknown option '--x'"
    );
    assert_eq!(
        fixture.sink.events().last(),
        Some(&RuntimeEvent::Exited(exit))
    );
}

/// The process may end before it reads the initialize request: the start
/// fails the same way as an exit during the handshake, never as a write error.
#[test]
fn a_process_that_ends_at_launch_fails_the_start_with_its_reason_and_is_stopped() {
    let fixture = Fixture::new();
    *lock(&fixture.processes.dies_at_launch) = Some("error: unknown option '--x'");

    let error = fixture.start(&[]).err().unwrap();

    assert_eq!(error.code(), "runtime.start_failed");
    assert_eq!(
        error.message(),
        "Claude Code exited during startup (exit code 1): error: unknown option '--x'"
    );
    let (_, process) = fixture.processes.only();
    assert_eq!(*lock(&process.stops), [STOP_GRACE]);
}

#[test]
fn input_is_sent_as_one_user_message_line() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let (_, process) = fixture.processes.only();

    session.send("Say \"hi\"\nthen stop", &cid()).unwrap();

    let stdin = lock(&process.stdin);
    assert_eq!(stdin.len(), 2);
    assert_eq!(stdin[1].matches('\n').count(), 1, "one JSON line");
    assert_eq!(
        parsed(&stdin[1]),
        json!({"type": "user", "message": {"role": "user", "content": "Say \"hi\"\nthen stop"}})
    );
}

#[test]
fn only_text_for_the_user_reaches_the_core() {
    let fixture = Fixture::new();
    fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    for line in [
        r#"{"type":"system","subtype":"init","session_id":"s"}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":""},{"type":"text","text":"Hello\nWorld"}]}}"#,
        r#"{"type":"rate_limit_event"}"#,
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Hello"}"#,
        r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#,
        "",
        "plain text",
    ] {
        observer.on_output(OutputStream::Stdout, line);
    }
    observer.on_output(OutputStream::Stderr, "a warning");

    let texts: Vec<_> = fixture
        .sink
        .events()
        .into_iter()
        .map(|event| match event {
            RuntimeEvent::Output { stream, text } => (stream, text),
            RuntimeEvent::Exited(_) | RuntimeEvent::Terminal(_) => panic!("no exit or terminal"),
        })
        .collect();
    let expected = [
        (OutputStream::Stdout, "Hello"),
        (OutputStream::Stdout, "World"),
        (OutputStream::Stdout, "Turn failed: error_during_execution"),
        (OutputStream::Stdout, "plain text"),
        (OutputStream::Stderr, "a warning"),
    ]
    .map(|(stream, text)| (stream, text.to_owned()));
    assert_eq!(texts, expected);
}

#[test]
fn stopping_closes_stdin_with_a_grace_period_through_the_process_manager() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let (_, process) = fixture.processes.only();

    let exit = session.stop(&cid()).unwrap();

    assert_eq!(exit.state, ProcessState::Exited);
    assert_eq!(*lock(&process.stops), [STOP_GRACE]);
}

/// A Process Manager double that behaves like the real one where the contract
/// looks: it answers the `initialize` request, ends its process when stdin
/// closes, and reports every exit to the observer before `stop` returns.
#[derive(Default)]
struct ScriptedProcesses {
    launched: Mutex<Vec<Arc<ScriptedProcess>>>,
    /// Processes launched from now on end at once, like a bad flag.
    dies_at_launch: AtomicBool,
}

struct ScriptedProcess {
    observer: Arc<dyn ProcessObserver>,
    exit: Mutex<Option<ProcessExit>>,
    /// The console size of a process launched in a pseudoconsole.
    console: Option<Mutex<TerminalSize>>,
    /// The `(name, value)` variables it was launched with.
    environment: Vec<(String, String)>,
}

impl ScriptedProcess {
    /// Ends the process once and reports it; later calls return that exit.
    fn end(&self, state: ProcessState, exit_code: i32) -> ProcessExit {
        let exit = {
            let mut exit = lock(&self.exit);
            if let Some(exit) = *exit {
                return exit;
            }
            let ended = ProcessExit {
                state,
                exit_code: Some(exit_code),
            };
            *exit = Some(ended);
            ended
        };
        self.observer.on_exit(&exit);
        exit
    }

    fn is_alive(&self) -> bool {
        lock(&self.exit).is_none()
    }
}

impl ProcessPort for ScriptedProcesses {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        _correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        let console = match spec.io {
            ProcessIo::Pipes => None,
            ProcessIo::PseudoConsole(size) => Some(Mutex::new(size)),
        };
        let environment = spec
            .environment
            .iter()
            .map(|var| (var.name.clone(), var.value.expose().to_owned()))
            .collect();
        let process = Arc::new(ScriptedProcess {
            observer,
            exit: Mutex::new(None),
            console,
            environment,
        });
        if self.dies_at_launch.load(Ordering::SeqCst) {
            process
                .observer
                .on_output(OutputStream::Stderr, "error: unknown option");
            process.end(ProcessState::Crashed, 1);
        } else if process.console.is_some() {
            // A CLI in a console draws its interface as soon as it is up.
            process.observer.on_terminal_output(b"[2J> ");
        }
        lock(&self.launched).push(process.clone());
        Ok(Box::new(ScriptedHandle {
            process_id: ProcessId::from_string("scripted-process"),
            process,
        }))
    }

    fn processes(&self) -> Vec<ProcessSnapshot> {
        Vec::new()
    }

    fn reconcile_orphans(
        &self,
        _correlation_id: &CorrelationId,
    ) -> Result<OrphanReconciliation, CortexError> {
        Ok(OrphanReconciliation::default())
    }
}

struct ScriptedHandle {
    process_id: ProcessId,
    process: Arc<ScriptedProcess>,
}

impl ProcessHandle for ScriptedHandle {
    fn process_id(&self) -> &ProcessId {
        &self.process_id
    }

    fn write_stdin(&self, data: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if !self.process.is_alive() {
            return Err(CortexError::new(
                "process.write_failed",
                ErrorCategory::Integration,
                "The pipe is closed",
                correlation_id,
            ));
        }
        if self.process.console.is_some() {
            // The console shows what is typed.
            self.process.observer.on_terminal_output(data);
            return Ok(());
        }
        let message: Value = serde_json::from_slice(data).expect("the adapter writes JSON lines");
        if message["request"]["subtype"] == "initialize" {
            self.process.observer.on_output(
                OutputStream::Stdout,
                &json!({
                    "type": "control_response",
                    "response": {"subtype": "success", "request_id": READY_REQUEST_ID},
                })
                .to_string(),
            );
        }
        Ok(())
    }

    fn resize_terminal(
        &self,
        size: TerminalSize,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let console = self.process.console.as_ref().expect("a terminal process");
        if !self.process.is_alive() {
            return Err(CortexError::new(
                "process.resize_failed",
                ErrorCategory::Integration,
                "The console is closed",
                correlation_id,
            ));
        }
        *lock(console) = size;
        Ok(())
    }

    fn stop(
        &self,
        _grace: Duration,
        _correlation_id: &CorrelationId,
    ) -> Result<ProcessExit, CortexError> {
        Ok(self.process.end(ProcessState::Exited, 0))
    }
}

/// The adapter over the scripted Process Manager, for the contract suite.
struct ClaudeCodeHarness {
    runtime: ClaudeCodeRuntime,
    processes: Arc<ScriptedProcesses>,
    /// Holds the fake executable and serves as the project directory.
    dir: tempfile::TempDir,
}

impl ClaudeCodeHarness {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("Claude Code ")
            .tempdir()
            .unwrap();
        let executable = dir.path().join(EXECUTABLE);
        fs::write(&executable, b"").unwrap();
        let processes = Arc::new(ScriptedProcesses::default());
        Self {
            runtime: ClaudeCodeRuntime::new(processes.clone(), Some(executable)),
            processes,
            dir,
        }
    }
}

impl RuntimeContractHarness for ClaudeCodeHarness {
    fn runtime(&self) -> &dyn AgentRuntime {
        &self.runtime
    }

    fn start_request(
        &self,
        session_id: SessionId,
        interaction: InteractionMode,
    ) -> RuntimeStartRequest {
        RuntimeStartRequest {
            session_id,
            agent_id: AgentId::from_string("agent-1"),
            working_dir: self.dir.path().to_path_buf(),
            config: AgentConfig::default(),
            interaction,
            terminal_size: TerminalSize::default(),
            environment: Vec::new(),
        }
    }

    fn launched_environment(&self) -> Option<Vec<(String, String)>> {
        let launched = lock(&self.processes.launched);
        Some(launched.last()?.environment.clone())
    }

    fn console_size(&self) -> TerminalSize {
        let launched = lock(&self.processes.launched);
        let process = launched.last().expect("a session was started");
        *lock(process.console.as_ref().expect("a terminal session"))
    }

    fn live_processes(&self) -> usize {
        lock(&self.processes.launched)
            .iter()
            .filter(|process| process.is_alive())
            .count()
    }

    fn fail_next_start(&self) {
        self.processes.dies_at_launch.store(true, Ordering::SeqCst);
    }

    fn crash_latest_session(&self) {
        let launched = lock(&self.processes.launched);
        launched
            .last()
            .expect("a session was started")
            .end(ProcessState::Crashed, 1);
    }
}

/// The adapter implements contract version 1 without any change to the Core.
#[test]
fn the_adapter_satisfies_the_runtime_contract() {
    runtime_contract::run(ClaudeCodeHarness::new);
}

#[test]
fn the_adapter_declares_the_interactive_terminal_and_still_the_contract_version_1() {
    let fixture = Fixture::new();

    assert!(fixture.runtime.capabilities().interactive_terminal);
    assert_eq!(fixture.runtime.contract_version(), RUNTIME_CONTRACT_VERSION);
}

#[test]
fn a_terminal_session_runs_the_cli_without_print_mode_in_a_console_and_sends_no_handshake() {
    let fixture = Fixture::new();

    let session = fixture.start_terminal(&[("model", "haiku")]).unwrap();

    let launched = fixture.processes.launched();
    let spec = &launched[0].spec;
    assert_eq!(spec.executable, fixture.dir.path().join("claude.exe"));
    assert_eq!(spec.args, ["--model", "haiku"], "no -p and no stream-json");
    assert_eq!(spec.io, ProcessIo::PseudoConsole(TerminalSize::default()));
    assert_eq!(spec.working_dir, fixture.dir.path());
    assert_eq!(spec.owner.session_id.as_str(), "session-1");
    assert_eq!(spec.owner.agent_id.as_str(), "agent-1");
    assert!(
        lock(&launched[0].process.stdin).is_empty(),
        "nothing is typed for the user"
    );
    assert!(session.terminal().is_some());
}

#[test]
fn the_size_of_the_console_is_the_one_the_core_asked_for() {
    let fixture = Fixture::new();
    let mut request = fixture.request_in(&[], InteractionMode::Terminal);
    request.terminal_size = TerminalSize::parse(132, 43, &cid()).unwrap();

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    let launched = fixture.processes.launched();
    let ProcessIo::PseudoConsole(size) = launched[0].spec.io else {
        panic!("a terminal session runs in a console");
    };
    assert_eq!((size.cols(), size.rows()), (132, 43));
}

#[test]
fn a_terminal_is_ready_on_the_first_bytes_it_prints_and_they_reach_the_core() {
    let fixture = Fixture::new();
    let session = fixture.start_terminal(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    let early = session
        .wait_ready(Duration::from_millis(10), &cid())
        .unwrap_err();
    assert_eq!(early.code(), "runtime.start_failed");
    assert!(early.message().contains("did not draw its terminal"));

    observer.on_terminal_output(b"\x1b[2J\x1b[Hwelcome");
    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
    observer.on_terminal_output(b" back");

    assert_eq!(
        fixture.sink.events(),
        [
            RuntimeEvent::Terminal(b"\x1b[2J\x1b[Hwelcome".to_vec()),
            RuntimeEvent::Terminal(b" back".to_vec()),
        ],
        "raw bytes, in order, and no lines"
    );
}

#[test]
fn a_terminal_that_exits_before_drawing_fails_the_start_with_its_exit_code() {
    let fixture = Fixture::new();
    let session = fixture.start_terminal(&[]).unwrap();
    let (observer, _) = fixture.processes.only();
    let exit = ProcessExit {
        state: ProcessState::Crashed,
        exit_code: Some(2),
    };

    observer.on_exit(&exit);

    let error = session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap_err();
    assert_eq!(error.code(), "runtime.start_failed");
    assert_eq!(
        error.message(),
        "Claude Code exited during startup (exit code 2)"
    );
    assert_eq!(
        fixture.sink.events().last(),
        Some(&RuntimeEvent::Exited(exit))
    );
}

#[test]
fn a_terminal_session_types_and_resizes_through_the_process_manager_and_takes_no_structured_input()
{
    let fixture = Fixture::new();
    let session = fixture.start_terminal(&[]).unwrap();
    let (_, process) = fixture.processes.only();
    let terminal = session.terminal().unwrap();
    let resized = TerminalSize::parse(100, 30, &cid()).unwrap();

    terminal.write(b"/help\r", &cid()).unwrap();
    terminal.resize(resized, &cid()).unwrap();
    let refused = session.send("hello", &cid()).unwrap_err();

    assert_eq!(*lock(&process.stdin), ["/help\r"]);
    assert_eq!(*lock(&process.sizes), [resized]);
    assert_eq!(refused.code(), "runtime.unsupported_in_terminal_mode");
    assert_eq!(*lock(&process.stdin), ["/help\r"], "nothing else was typed");
    let exit = session.stop(&cid()).unwrap();
    assert_eq!(exit.state, ProcessState::Exited);
    assert_eq!(*lock(&process.stops), [STOP_GRACE]);
}

#[test]
fn a_structured_session_has_no_terminal() {
    let fixture = Fixture::new();

    let session = fixture.start(&[]).unwrap();

    assert!(session.terminal().is_none());
}

#[test]
fn a_config_entry_the_runtime_does_not_understand_is_refused_in_terminal_mode_too() {
    let fixture = Fixture::new();

    let error = fixture
        .start_terminal(&[("permission_mode", "bypass")])
        .err()
        .unwrap();

    assert_eq!(error.code(), "runtime.invalid_config");
    assert!(fixture.processes.launched().is_empty());
}
