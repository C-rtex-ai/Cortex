use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use cortex_domain::ids::{AgentId, SessionId};
use cortex_domain::process::{OrphanReconciliation, ProcessSnapshot, ProcessState};
use cortex_domain::terminal::TerminalSize;
use cortex_domain::testing::runtime_contract::{self, RuntimeContractHarness, TurnScript};
use cortex_domain::testing::{FixedLocator, SequentialIds};
use serde_json::json;

use super::*;
use cortex_domain::testing::{FakeExit, FakeProcessPort};

/// A session id as Cursor Agent 2026.10.22 writes it.
const SESSION: &str = "54b3514b-e6c4-4b5f-ae6a-40d908e145e5";
const VERSION: &str = "2026.10.22-27dcf5f";

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("corr"))
}

/// The Process Manager as a double. Manual: the test drives each process by
/// hand, through its observer. Scripted: a process behaves like Cursor Agent
/// (the version check answers, a turn answers once its stdin closes), for the
/// contract suite. Either way an exit is reported before `stop` returns.
struct FakeProcesses {
    launched: Mutex<Vec<Arc<FakeProcess>>>,
    scripted: bool,
    turns: Mutex<TurnScript>,
    /// The version check succeeds.
    answers: AtomicBool,
    /// Where a process launched in a pseudoconsole goes: one that draws, takes
    /// input, resizes and ends like a CLI in a console.
    console: FakeProcessPort,
}

impl FakeProcesses {
    fn new(scripted: bool) -> Self {
        Self {
            console: {
                let console = FakeProcessPort::new();
                console.set_exit(FakeExit::Hang);
                console
            },
            launched: Mutex::default(),
            scripted,
            turns: Mutex::new(TurnScript::Complete),
            answers: AtomicBool::new(true),
        }
    }

    fn launched(&self) -> MutexGuard<'_, Vec<Arc<FakeProcess>>> {
        lock(&self.launched)
    }

    fn last(&self) -> Arc<FakeProcess> {
        Arc::clone(self.launched().last().expect("a process was launched"))
    }

    fn live(&self) -> usize {
        self.launched()
            .iter()
            .filter(|process| process.is_alive())
            .count()
    }
}

struct FakeProcess {
    spec: ProcessSpec,
    observer: Arc<dyn ProcessObserver>,
    exit: Mutex<Option<ProcessExit>>,
    stdin: Mutex<Vec<String>>,
    stdin_closed: AtomicBool,
    /// How a scripted turn process answers once its stdin closes.
    script: Option<TurnScript>,
}

impl FakeProcess {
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

    fn say(&self, event: &Value) {
        self.line(&event.to_string());
    }

    fn line(&self, line: &str) {
        self.observer.on_output(OutputStream::Stdout, line);
    }

    fn stderr(&self, line: &str) {
        self.observer.on_output(OutputStream::Stderr, line);
    }

    fn argument_after(&self, flag: &str) -> Option<&str> {
        let at = self.spec.args.iter().position(|arg| arg == flag)?;
        self.spec.args.get(at + 1).map(String::as_str)
    }

    fn run_turn_script(&self) {
        let Some(script) = self.script else {
            return;
        };
        let session = self
            .argument_after("--resume")
            .unwrap_or(SESSION)
            .to_owned();
        self.say(&init_of(&session));
        match script {
            TurnScript::Complete => {
                let prompt = lock(&self.stdin).join("");
                let answer = format!("echo: {prompt}");
                self.say(&assistant(&answer));
                self.say(&result(&answer, 1, 1));
                self.end(ProcessState::Exited, 0);
            }
            TurnScript::Fail => {
                self.say(&json!({"type": "result", "subtype": "error", "is_error": true, "result": "the fake turn failed", "session_id": session}));
                self.end(ProcessState::Crashed, 1);
            }
            TurnScript::Hold => {}
        }
    }
}

fn init_of(session: &str) -> Value {
    json!({"type": "system", "subtype": "init", "session_id": session, "model": "Auto", "permissionMode": "default"})
}

fn assistant(text: &str) -> Value {
    json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": text}]}, "session_id": SESSION})
}

fn result(text: &str, input: u64, output: u64) -> Value {
    json!({
        "type": "result", "subtype": "success", "is_error": false, "result": text, "session_id": SESSION,
        "usage": {"inputTokens": input, "outputTokens": output, "cacheReadTokens": 100, "cacheWriteTokens": 10},
    })
}

fn tool_call(subtype: &str, call_id: &str, kind: &str, call: Value) -> Value {
    json!({"type": "tool_call", "subtype": subtype, "call_id": call_id, "tool_call": {kind: call}, "session_id": SESSION})
}

impl ProcessPort for FakeProcesses {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        if matches!(spec.io, ProcessIo::PseudoConsole(_)) {
            return self.console.spawn(spec, observer, correlation_id);
        }
        let probe = spec.args.get(1).map(String::as_str) == Some("--version");
        let process = Arc::new(FakeProcess {
            script: (self.scripted && !probe).then(|| *lock(&self.turns)),
            spec,
            observer,
            exit: Mutex::new(None),
            stdin: Mutex::default(),
            stdin_closed: AtomicBool::new(false),
        });
        let process_id = {
            let mut launched = self.launched();
            launched.push(Arc::clone(&process));
            ProcessId::from_string(format!("process-{}", launched.len()))
        };
        if probe && self.scripted {
            if self.answers.load(Ordering::SeqCst) {
                process.line(VERSION);
                process.end(ProcessState::Exited, 0);
            } else {
                process.stderr("cursor: broken install");
                process.end(ProcessState::Crashed, 1);
            }
        }
        Ok(Box::new(FakeHandle {
            process_id,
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
        if !self.process.is_alive() {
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

    fn close_stdin(&self, _correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if !self.process.stdin_closed.swap(true, Ordering::SeqCst) && self.process.is_alive() {
            self.process.run_turn_script();
        }
        Ok(())
    }

    fn resize_terminal(
        &self,
        _size: TerminalSize,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        Err(CortexError::new(
            "process.not_a_terminal",
            ErrorCategory::Internal,
            "Not a terminal",
            correlation_id,
        ))
    }

    fn stop(
        &self,
        _grace: Duration,
        _correlation_id: &CorrelationId,
    ) -> Result<ProcessExit, CortexError> {
        Ok(self.process.end(ProcessState::Killed, 1))
    }
}

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RuntimeEvent>>);

impl RecordingSink {
    fn events(&self) -> Vec<RuntimeEvent> {
        lock(&self.0).clone()
    }

    fn wait_for_turn_ends(&self, count: usize) -> Vec<RuntimeEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let events = self.events();
            let ends = events
                .iter()
                .filter(|event| matches!(event, RuntimeEvent::TurnEnded(_)))
                .count();
            if ends >= count || Instant::now() > deadline {
                return events;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl RuntimeEventSink for RecordingSink {
    fn on_event(&self, event: RuntimeEvent) {
        lock(&self.0).push(event);
    }
}

fn out(text: &str) -> RuntimeEvent {
    RuntimeEvent::Output {
        stream: OutputStream::Stdout,
        text: text.to_owned(),
    }
}

/// A Cursor Agent install in `root`: `versions/<version>/node.exe` and its
/// `index.js`. Returns the `node.exe`.
fn install(root: &Path, version: &str) -> PathBuf {
    let dir = root.join("versions").join(version);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(SCRIPT), b"").unwrap();
    let node = dir.join(NODE);
    fs::write(&node, b"").unwrap();
    node
}

struct Fixture {
    processes: Arc<FakeProcesses>,
    sink: Arc<RecordingSink>,
    runtime: CursorRuntime,
    /// Holds the fake install and serves as the project directory.
    dir: tempfile::TempDir,
    script: String,
}

impl Fixture {
    fn new() -> Self {
        Self::over(FakeProcesses::new(false))
    }

    fn over(processes: FakeProcesses) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("Cursor ")
            .tempdir()
            .unwrap();
        let node = install(&dir.path().join("cursor-agent"), VERSION);
        let script = node.with_file_name(SCRIPT).to_str().unwrap().to_owned();
        let processes = Arc::new(processes);
        let mut runtime = CursorRuntime::new(processes.clone(), Some(node));
        runtime.exit_watchdog = Duration::from_millis(50);
        Self {
            processes,
            sink: Arc::new(RecordingSink::default()),
            runtime,
            dir,
            script,
        }
    }

    fn request(&self, config: &[(&str, &str)]) -> RuntimeStartRequest {
        let entries: BTreeMap<String, String> = config
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        RuntimeStartRequest {
            session_id: SessionId::from_string("session-1"),
            agent_id: AgentId::from_string("agent-1"),
            working_dir: self.dir.path().to_path_buf(),
            config: AgentConfig::parse(entries, &cid()).unwrap(),
            interaction: InteractionMode::Structured,
            terminal_size: TerminalSize::default(),
            environment: Vec::new(),
            skills: Vec::new(),
            role: Default::default(),
        }
    }

    fn start(&self, config: &[(&str, &str)]) -> Result<Box<dyn RuntimeSession>, CortexError> {
        self.runtime
            .start(self.request(config), self.sink.clone(), &cid())
    }

    /// A session whose version check answered (the first process).
    fn ready(&self, config: &[(&str, &str)]) -> Box<dyn RuntimeSession> {
        let session = self.start(config).unwrap();
        let probe = self.processes.last();
        probe.line(VERSION);
        probe.end(ProcessState::Exited, 0);
        session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
        session
    }

    fn turn(&self, session: &dyn RuntimeSession, input: &str) -> Arc<FakeProcess> {
        session.send(input, &cid()).unwrap();
        self.processes.last()
    }

    /// The arguments of a turn: the script, then the flags.
    fn turn_args(&self, extra: &[&str]) -> Vec<String> {
        let mut args = vec![
            self.script.clone(),
            "-p".to_owned(),
            "--trust".to_owned(),
            "--mode".to_owned(),
            "ask".to_owned(),
            "--output-format".to_owned(),
            "stream-json".to_owned(),
        ];
        args.extend(extra.iter().map(|arg| (*arg).to_owned()));
        args
    }
}

#[test]
fn declares_a_per_turn_runtime_with_turns_interrupt_and_streaming_and_no_setup() {
    let fixture = Fixture::new();
    let capabilities = fixture.runtime.capabilities();

    assert_eq!(fixture.runtime.contract_version(), RUNTIME_CONTRACT_VERSION);
    assert_eq!(capabilities.process_strategy, ProcessStrategy::PerTurn);
    assert_eq!(
        capabilities.declared(),
        [
            "interactive_terminal",
            "interrupt",
            "streaming",
            "turn_completion",
            "orchestrator_role"
        ]
    );
    let identity = fixture.runtime.identity();
    assert_eq!(identity.runtime_id.as_str(), "cursor");
    assert_eq!(identity.display_name, "Cursor");
    assert_eq!(identity.cli_version, None, "nothing ran yet");
    let models = fixture.runtime.models();
    assert!(models.selectable && models.hint.is_some());
    assert!(matches!(models.options, ModelOptions::None));
    assert!(
        fixture.runtime.setup().is_none(),
        "the setup checks would run node.exe, not the CLI"
    );
}

#[test]
fn a_session_is_ready_once_the_cli_tells_its_version_which_the_identity_keeps() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let probe = fixture.processes.last();

    assert!(probe.spec.executable.ends_with(NODE));
    assert_eq!(probe.spec.args, [fixture.script.as_str(), "--version"]);
    assert_eq!(probe.spec.working_dir, fixture.dir.path());
    assert!(
        probe.stdin_closed.load(Ordering::SeqCst),
        "it reads no input"
    );
    probe.line(VERSION);
    probe.end(ProcessState::Exited, 0);

    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
    assert_eq!(
        fixture.runtime.identity().cli_version.as_deref(),
        Some(VERSION)
    );
}

#[test]
fn a_turn_runs_read_only_with_the_prompt_on_stdin_and_the_next_one_resumes_its_session() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[("model", "auto")]);

    let first = fixture.turn(session.as_ref(), "hello");
    assert_eq!(first.spec.args, fixture.turn_args(&["--model", "auto"]));
    assert_eq!(first.spec.working_dir, fixture.dir.path());
    assert_eq!(*lock(&first.stdin), ["hello"]);
    assert!(first.stdin_closed.load(Ordering::SeqCst));
    first.say(&init_of(SESSION));
    first.say(&result("hi", 1, 1));
    first.end(ProcessState::Exited, 0);
    fixture.sink.wait_for_turn_ends(1);

    let second = fixture.turn(session.as_ref(), "again");
    assert_eq!(
        second.spec.args,
        fixture.turn_args(&["--model", "auto", "--resume", SESSION])
    );
}

#[test]
fn a_session_id_that_could_be_read_as_a_flag_is_never_passed() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let first = fixture.turn(session.as_ref(), "hello");
    first.say(&init_of("--force"));
    first.end(ProcessState::Exited, 0);
    fixture.sink.wait_for_turn_ends(1);

    let second = fixture.turn(session.as_ref(), "again");

    assert_eq!(second.spec.args, fixture.turn_args(&[]));
}

#[test]
fn messages_are_the_output_the_result_ends_the_turn_and_its_usage_has_tokens_but_no_cost() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.say(&init_of(SESSION));
    turn.say(
        &json!({"type": "thinking", "subtype": "delta", "text": "The", "session_id": SESSION}),
    );
    turn.say(&assistant("Working"));
    turn.say(&assistant("Done.\nBye"));
    turn.say(&result("WorkingDone.\nBye", 205, 35));
    turn.end(ProcessState::Exited, 0);

    assert_eq!(
        fixture.sink.wait_for_turn_ends(1),
        [
            out("Working"),
            out("Done."),
            out("Bye"),
            RuntimeEvent::Usage(TurnUsage {
                input_tokens: 205 + 100 + 10,
                output_tokens: 35,
                cost_usd: None,
            }),
            RuntimeEvent::TurnEnded(TurnOutcome::Completed {
                result: Some("WorkingDone.\nBye".to_owned())
            }),
        ]
    );
}

#[test]
fn a_tool_call_is_reported_when_it_starts_and_when_it_ends() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");
    let path = "C:\\p\\probe.txt";

    turn.say(&tool_call(
        "started",
        "call-1",
        "shellToolCall",
        json!({"args": {"command": "ls"}}),
    ));
    turn.say(&tool_call(
        "completed",
        "call-1",
        "shellToolCall",
        json!({"args": {"command": "ls"}, "result": {"success": {"stdout": "a"}}}),
    ));
    turn.say(&tool_call(
        "completed",
        "call-2",
        "editToolCall",
        json!({"args": {"path": path}, "result": {"rejected": {"path": path, "reason": "Ask mode"}}}),
    ));
    turn.end(ProcessState::Exited, 0);

    let activities: Vec<RuntimeActivity> = fixture
        .sink
        .wait_for_turn_ends(1)
        .into_iter()
        .filter_map(|event| match event {
            RuntimeEvent::Activity(activity) => Some(activity),
            _ => None,
        })
        .collect();
    assert_eq!(
        activities,
        [
            RuntimeActivity::ToolStarted {
                call_id: "call-1".to_owned(),
                tool: ToolKind::Execute {
                    command: Some("ls".to_owned())
                },
                detail: ToolDetail::default(),
            },
            RuntimeActivity::ToolFinished {
                call_id: "call-1".to_owned(),
                succeeded: true,
                output: None,
            },
            RuntimeActivity::ToolStarted {
                call_id: "call-2".to_owned(),
                tool: ToolKind::Edit,
                detail: ToolDetail {
                    name: None,
                    target: Some(path.to_owned()),
                },
            },
            RuntimeActivity::ToolFinished {
                call_id: "call-2".to_owned(),
                succeeded: false,
                output: None,
            },
        ]
    );
}

#[test]
fn an_error_result_fails_the_turn_with_what_cursor_said_and_stderr_passes_without_colours() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.stderr("\u{1b}[33m⚠ Usage limit reached\u{1b}[0m");
    turn.say(&json!({"type": "result", "subtype": "error", "is_error": true, "result": "Usage limit reached", "session_id": SESSION}));
    turn.end(ProcessState::Crashed, 1);

    assert_eq!(
        fixture.sink.wait_for_turn_ends(1),
        [
            RuntimeEvent::Output {
                stream: OutputStream::Stderr,
                text: "⚠ Usage limit reached".to_owned()
            },
            out("Turn failed: Usage limit reached"),
            RuntimeEvent::TurnEnded(TurnOutcome::Failed {
                cause: TurnFailure {
                    kind: TurnFailureKind::RuntimeError,
                    message: "Usage limit reached".to_owned()
                }
            }),
        ]
    );
}

/// An Orchestrator's request: its own session id (its folder is named after
/// it, and tests run at once) and the MCP variables the Core gives it.
fn orchestrator_request(fixture: &Fixture, session: &str) -> RuntimeStartRequest {
    let mut request = fixture.request(&[]);
    request.session_id = SessionId::from_string(session);
    request.role = AgentRole::Orchestrator;
    for (name, value) in [
        ("CORTEX_MCP_URL", "http://127.0.0.1:4555/mcp"),
        ("CORTEX_MCP_TOKEN", "session-secret"),
    ] {
        request.environment.push(EnvVar {
            name: name.to_owned(),
            value: cortex_domain::secret::Secret::new(value.to_owned()),
        });
    }
    request
}

#[test]
fn an_orchestrator_runs_in_a_folder_of_its_own_with_only_the_cortex_server() {
    let fixture = Fixture::new();
    let session = fixture
        .runtime
        .start(
            orchestrator_request(&fixture, "cursor-orchestrator-test"),
            fixture.sink.clone(),
            &cid(),
        )
        .unwrap();
    let probe = fixture.processes.last();
    probe.line(VERSION);
    probe.end(ProcessState::Exited, 0);
    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();

    let turn = fixture.turn(session.as_ref(), "plan it");

    let folder = std::env::temp_dir()
        .join("cortex-orchestrators")
        .join("cursor-orchestrator-test");
    assert_eq!(turn.spec.working_dir, folder, "not the Project's folder");
    assert!(turn.spec.args.contains(&"--approve-mcps".to_owned()));
    assert!(
        !turn.spec.args.contains(&"--mode".to_owned()),
        "ask mode would keep it from the Cortex tools that change something"
    );
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
    let servers: Value = serde_json::from_str(&read(".cursor/mcp.json")).unwrap();
    assert_eq!(
        servers,
        json!({"mcpServers": {"cortex": {
            "url": "${env:CORTEX_MCP_URL}",
            "headers": {"Authorization": "Bearer ${env:CORTEX_MCP_TOKEN}"},
        }}})
    );
    let permissions: Value = serde_json::from_str(&read(".cursor/cli.json")).unwrap();
    assert_eq!(
        permissions["permissions"]["allow"],
        json!(["Mcp(cortex:*)"])
    );
    for denied in ["Read(**)", "Write(**)", "Shell(*)", "WebFetch(*)"] {
        assert!(
            permissions["permissions"]["deny"]
                .as_array()
                .unwrap()
                .contains(&json!(denied)),
            "{denied}"
        );
    }
    assert_eq!(read("AGENTS.md"), ORCHESTRATOR_CHARTER);
    for name in [".cursor/mcp.json", ".cursor/cli.json", "AGENTS.md"] {
        assert!(
            !read(name).contains("session-secret"),
            "no credential on disk"
        );
    }
    assert!(
        !turn
            .spec
            .args
            .iter()
            .any(|arg| arg.contains("session-secret"))
    );

    turn.end(ProcessState::Exited, 0);
    session.stop(&cid()).unwrap();
    drop(session);
    assert!(!folder.exists(), "the folder goes with the session");
}

#[test]
fn an_orchestrator_without_the_cortex_server_is_refused() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[]);
    request.session_id = SessionId::from_string("cursor-orchestrator-no-mcp");
    request.role = AgentRole::Orchestrator;

    let error = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .err()
        .expect("no MCP variables");

    assert_eq!(error.code(), "runtime.start_failed");
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn an_orchestrator_has_no_terminal() {
    let fixture = Fixture::new();
    let mut request = orchestrator_request(&fixture, "cursor-orchestrator-terminal");
    request.interaction = InteractionMode::Terminal;

    let error = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .err()
        .expect("structured only");

    assert_eq!(error.code(), "runtime.invalid_config");
    assert!(fixture.processes.console.launches().is_empty());
}

#[test]
fn a_terminal_session_runs_the_tui_in_a_console_in_the_trusted_project() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[("model", "auto")]);
    request.interaction = InteractionMode::Terminal;

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    let spec = fixture
        .processes
        .console
        .launches()
        .pop()
        .expect("a console process");
    assert!(fixture.processes.launched().is_empty(), "no version check");
    assert_eq!(spec.io, ProcessIo::PseudoConsole(TerminalSize::default()));
    assert_eq!(
        spec.args,
        [fixture.script.as_str(), "--trust", "--model", "auto"]
    );
    assert_eq!(spec.working_dir, fixture.dir.path());
}

#[test]
fn yolo_starts_the_terminal_with_force() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[]);
    request.interaction = InteractionMode::Terminal;
    request.environment.push(EnvVar {
        name: cortex_domain::runtime::YOLO_ENV.to_owned(),
        value: cortex_domain::secret::Secret::new("1".to_owned()),
    });

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    assert_eq!(
        fixture.processes.console.launches().pop().unwrap().args,
        [fixture.script.as_str(), "--trust", "--force"]
    );
}

#[test]
fn a_configured_executable_must_be_a_node_exe_with_its_script_beside_it() {
    let fixture = Fixture::new();
    let lone = fixture.dir.path().join("lone");
    fs::create_dir_all(&lone).unwrap();
    fs::write(lone.join(NODE), b"").unwrap();
    let launcher = fixture.dir.path().join("agent.cmd");
    fs::write(&launcher, b"").unwrap();

    let health = |executable: PathBuf| {
        CursorRuntime::new(fixture.processes.clone(), Some(executable)).health(&cid())
    };
    assert_eq!(
        health(lone.join(NODE)).unwrap_err().code(),
        "runtime.invalid_config"
    );
    assert_eq!(
        health(launcher).unwrap_err().code(),
        "runtime.invalid_config"
    );
    let missing = health(fixture.dir.path().join("none").join(NODE)).unwrap_err();
    assert_eq!(missing.code(), "runtime.not_installed");
    assert!(missing.remediation().is_some());
    let found = health(fixture.runtime.executable.clone().unwrap()).unwrap();
    assert!(found.detail.contains(VERSION), "{}", found.detail);
}

#[test]
fn the_newest_version_is_found_behind_a_launcher_in_path_or_in_the_install_folder() {
    let in_path = tempfile::tempdir().unwrap();
    fs::write(in_path.path().join("agent.cmd"), b"").unwrap();
    install(in_path.path(), "2026.9.30-aaaaaaa");
    let newest = install(in_path.path(), "2026.10.22-bbbbbbb");
    // What the updater left of the version it replaced.
    install(in_path.path(), "2026.10.22-bbbbbbb.previous");
    fs::write(
        in_path.path().join("versions").join("promote-staged.cmd"),
        b"",
    )
    .unwrap();
    assert_eq!(
        locate(&FixedLocator::searching([in_path.path()])).map(|found| found.node),
        Some(newest),
        "by the date of the name, not its text"
    );

    let local = tempfile::tempdir().unwrap();
    let node = install(&local.path().join("cursor-agent"), VERSION);
    assert_eq!(
        locate(
            &FixedLocator::searching(Vec::<PathBuf>::new())
                .with_folder(KnownFolder::LocalAppData, local.path())
        )
        .map(|found| found.node),
        Some(node)
    );
    assert!(locate(&FixedLocator::searching(Vec::<PathBuf>::new())).is_none());
}

/// The adapter over the scripted Process Manager, for the contract suite.
struct CursorHarness {
    fixture: Fixture,
}

impl CursorHarness {
    fn new() -> Self {
        Self {
            fixture: Fixture::over(FakeProcesses::new(true)),
        }
    }
}

impl RuntimeContractHarness for CursorHarness {
    fn runtime(&self) -> &dyn AgentRuntime {
        &self.fixture.runtime
    }

    fn start_request(
        &self,
        session_id: SessionId,
        interaction: InteractionMode,
    ) -> RuntimeStartRequest {
        RuntimeStartRequest {
            session_id,
            interaction,
            ..self.fixture.request(&[])
        }
    }

    fn launched_environment(&self) -> Option<Vec<(String, String)>> {
        let launched = self.fixture.processes.launched();
        let spec = &launched.last()?.spec;
        Some(
            spec.environment
                .iter()
                .map(|var| (var.name.clone(), var.value.expose().to_owned()))
                .collect(),
        )
    }

    fn launched_owners(&self) -> Option<Vec<ProcessOwner>> {
        Some(
            self.fixture
                .processes
                .launched()
                .iter()
                .map(|process| process.spec.owner.clone())
                .collect(),
        )
    }

    fn launched_working_dir(&self) -> Option<PathBuf> {
        let launched = self.fixture.processes.launched();
        Some(launched.last()?.spec.working_dir.clone())
    }

    fn live_processes(&self) -> usize {
        self.fixture.processes.live() + self.fixture.processes.console.alive()
    }

    fn console_size(&self) -> TerminalSize {
        self.fixture
            .processes
            .console
            .console_size()
            .expect("a terminal session was started")
    }

    fn fail_next_start(&self) {
        self.fixture
            .processes
            .answers
            .store(false, Ordering::SeqCst);
    }

    fn crash_latest_session(&self) {
        let processes = &self.fixture.processes;
        if processes.console.alive() > 0 {
            processes.console.crash_latest(1);
        } else {
            processes.last().end(ProcessState::Crashed, 1);
        }
    }

    fn set_turns(&self, script: TurnScript) {
        *lock(&self.fixture.processes.turns) = script;
    }

    fn without_executable(&self) -> Option<Box<dyn AgentRuntime>> {
        Some(Box::new(CursorRuntime::new(
            self.fixture.processes.clone(),
            Some(self.fixture.dir.path().join("missing").join(NODE)),
        )))
    }
}

#[test]
fn the_adapter_satisfies_the_runtime_contract() {
    runtime_contract::run(CursorHarness::new);
}
