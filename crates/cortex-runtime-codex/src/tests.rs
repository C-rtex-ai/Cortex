use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use cortex_domain::ids::{AgentId, SessionId};
use cortex_domain::process::{OrphanReconciliation, ProcessSnapshot, ProcessState};
use cortex_domain::secret::Secret;
use cortex_domain::terminal::TerminalSize;
use cortex_domain::testing::runtime_contract::{self, RuntimeContractHarness, TurnScript};
use cortex_domain::testing::{FakeExit, FakeProcessPort, FixedLocator, SequentialIds};
use serde_json::json;

use super::*;

const THREAD: &str = "019a1f00-0000-7000-8000-000000000001";

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("corr"))
}

/// The Process Manager as a double. Manual: the test drives each process by
/// hand, through its observer. Scripted: a process behaves like Codex (the
/// login check succeeds, a turn answers once its stdin closes), for the
/// contract suite. Either way an exit is reported to the observer before
/// `stop` returns, like the real one.
struct FakeProcesses {
    launched: Mutex<Vec<Arc<FakeProcess>>>,
    scripted: bool,
    turns: Mutex<TurnScript>,
    logged_in: AtomicBool,
    /// Turn processes launched from now on refuse what is written to them.
    refuse_writes: AtomicBool,
    /// Turn processes launched from now on end at once with this stderr line.
    dies_at_launch: Mutex<Option<&'static str>>,
    /// `spawn` refuses.
    refuse_spawn: AtomicBool,
    /// Where a process launched in a pseudoconsole goes: one that draws, takes
    /// input, resizes and ends like a CLI in a console.
    console: FakeProcessPort,
}

impl FakeProcesses {
    fn new(scripted: bool) -> Self {
        Self {
            launched: Mutex::default(),
            scripted,
            turns: Mutex::new(TurnScript::Complete),
            logged_in: AtomicBool::new(true),
            refuse_writes: AtomicBool::new(false),
            dies_at_launch: Mutex::new(None),
            refuse_spawn: AtomicBool::new(false),
            console: {
                let console = FakeProcessPort::new();
                console.set_exit(FakeExit::Hang);
                console
            },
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
    stops: Mutex<Vec<Duration>>,
    /// How a scripted turn process answers once its stdin closes.
    script: Option<TurnScript>,
    refuse_writes: bool,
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
        self.observer
            .on_output(OutputStream::Stdout, &event.to_string());
    }

    fn stderr(&self, line: &str) {
        self.observer.on_output(OutputStream::Stderr, line);
    }

    fn stops(&self) -> Vec<Duration> {
        lock(&self.stops).clone()
    }

    /// The argument that follows `flag`.
    fn argument_after(&self, flag: &str) -> Option<&str> {
        let at = self.spec.args.iter().position(|arg| arg == flag)?;
        self.spec.args.get(at + 1).map(String::as_str)
    }

    fn run_turn_script(&self) {
        let Some(script) = self.script else {
            return;
        };
        let thread = self.argument_after("resume").unwrap_or(THREAD);
        self.say(&json!({"type": "thread.started", "thread_id": thread}));
        self.say(&json!({"type": "turn.started"}));
        match script {
            TurnScript::Complete => {
                let prompt = lock(&self.stdin).join("");
                self.say(&agent_message(&format!("echo: {prompt}")));
                self.say(&json!({"type": "turn.completed", "usage": {}}));
                self.end(ProcessState::Exited, 0);
            }
            TurnScript::Fail => {
                self.say(&json!({"type": "error", "message": "the fake turn failed"}));
                self.say(
                    &json!({"type": "turn.failed", "error": {"message": "the fake turn failed"}}),
                );
                self.end(ProcessState::Crashed, 1);
            }
            TurnScript::Hold => {}
        }
    }
}

fn agent_message(text: &str) -> Value {
    json!({"type": "item.completed", "item": {"id": "item_0", "type": "agent_message", "text": text}})
}

impl ProcessPort for FakeProcesses {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        if self.refuse_spawn.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "process.spawn_failed",
                ErrorCategory::Integration,
                "The fake Process Manager refuses",
                correlation_id,
            ));
        }
        if matches!(spec.io, ProcessIo::PseudoConsole(_)) {
            return self.console.spawn(spec, observer, correlation_id);
        }
        let probe = spec.args.first().map(String::as_str) == Some("login");
        let process = Arc::new(FakeProcess {
            script: (self.scripted && !probe).then(|| *lock(&self.turns)),
            refuse_writes: !probe && self.refuse_writes.load(Ordering::SeqCst),
            spec,
            observer,
            exit: Mutex::new(None),
            stdin: Mutex::default(),
            stdin_closed: AtomicBool::new(false),
            stops: Mutex::default(),
        });
        let process_id = {
            let mut launched = self.launched();
            launched.push(Arc::clone(&process));
            ProcessId::from_string(format!("process-{}", launched.len()))
        };
        if probe && self.scripted {
            if self.logged_in.load(Ordering::SeqCst) {
                process.end(ProcessState::Exited, 0);
            } else {
                process.stderr("Not logged in");
                process.end(ProcessState::Crashed, 1);
            }
        } else if !probe && let Some(line) = *lock(&self.dies_at_launch) {
            process.stderr(line);
            process.end(ProcessState::Crashed, 2);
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
        if !self.process.is_alive() || self.process.refuse_writes {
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
        grace: Duration,
        _correlation_id: &CorrelationId,
    ) -> Result<ProcessExit, CortexError> {
        lock(&self.process.stops).push(grace);
        Ok(self.process.end(ProcessState::Killed, 1))
    }
}

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RuntimeEvent>>);

impl RecordingSink {
    fn events(&self) -> Vec<RuntimeEvent> {
        lock(&self.0).clone()
    }

    /// The events so far, once `holds`, for at most five seconds.
    fn wait_until(&self, holds: impl Fn(&[RuntimeEvent]) -> bool) -> Vec<RuntimeEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let events = self.events();
            if holds(&events) || Instant::now() > deadline {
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

fn err(text: &str) -> RuntimeEvent {
    RuntimeEvent::Output {
        stream: OutputStream::Stderr,
        text: text.to_owned(),
    }
}

fn failed(kind: TurnFailureKind, message: &str) -> RuntimeEvent {
    RuntimeEvent::TurnEnded(TurnOutcome::Failed {
        cause: TurnFailure {
            kind,
            message: message.to_owned(),
        },
    })
}

struct Fixture {
    processes: Arc<FakeProcesses>,
    sink: Arc<RecordingSink>,
    runtime: CodexRuntime,
    /// Holds the fake executable and serves as the project directory.
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self::over(FakeProcesses::new(false))
    }

    fn over(processes: FakeProcesses) -> Self {
        let dir = tempfile::Builder::new().prefix("Codex ").tempdir().unwrap();
        let executable = dir.path().join(EXECUTABLE);
        fs::write(&executable, b"").unwrap();
        let processes = Arc::new(processes);
        let mut runtime = CodexRuntime::new(processes.clone(), Some(executable));
        runtime.exit_watchdog = Duration::from_millis(50);
        Self {
            processes,
            sink: Arc::new(RecordingSink::default()),
            runtime,
            dir,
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

    /// A session whose login check succeeded (the first process).
    fn ready(&self, config: &[(&str, &str)]) -> Box<dyn RuntimeSession> {
        let session = self.start(config).unwrap();
        self.processes.last().end(ProcessState::Exited, 0);
        session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
        session
    }

    /// Sends `input` and returns the process of the turn it started.
    fn turn(&self, session: &dyn RuntimeSession, input: &str) -> Arc<FakeProcess> {
        session.send(input, &cid()).unwrap();
        self.processes.last()
    }

    fn project(&self) -> String {
        self.dir.path().to_str().unwrap().to_owned()
    }
}

/// The lines of a normal turn of `thread`, as Codex prints them.
fn answer(process: &FakeProcess, thread: &str, text: &str) {
    process.say(&json!({"type": "thread.started", "thread_id": thread}));
    process.say(&json!({"type": "turn.started"}));
    process.say(&agent_message(text));
    process.say(&json!({"type": "turn.completed", "usage": {"input_tokens": 1}}));
}

#[test]
fn declares_a_per_turn_runtime_with_turns_interrupt_streaming_and_a_terminal() {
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
            "skills",
            "context_handoff",
            "workspace_isolation"
        ]
    );
    let identity = fixture.runtime.identity();
    assert_eq!(identity.runtime_id.as_str(), "codex");
    assert_eq!(identity.display_name, "Codex");
    assert_eq!(identity.cli_version, None);
    assert!(fixture.runtime.models().selectable);
    assert!(fixture.runtime.models().hint.is_some());
    // The list is the models Codex's picker lists, read from its catalog.
    let ModelOptions::Listed(listing) = fixture.runtime.models().options else {
        panic!("Codex lists its models");
    };
    assert_eq!(listing.args, ["debug", "models"]);
}

impl Fixture {
    fn request_in(
        &self,
        config: &[(&str, &str)],
        interaction: InteractionMode,
    ) -> RuntimeStartRequest {
        RuntimeStartRequest {
            interaction,
            ..self.request(config)
        }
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

    /// The only process launched in a console.
    fn console_launch(&self) -> ProcessSpec {
        let mut launches = self.processes.console.launches();
        assert_eq!(launches.len(), 1, "one process for the whole session");
        launches.remove(0)
    }
}

#[test]
fn a_terminal_session_runs_the_tui_in_a_console_with_no_exec_flags_no_login_check_and_no_daemon() {
    let fixture = Fixture::new();

    let session = fixture
        .start_terminal(&[("model", "gpt-5.5-codex")])
        .unwrap();

    let spec = fixture.console_launch();
    assert_eq!(spec.executable, fixture.dir.path().join("codex.exe"));
    assert_eq!(
        spec.args,
        ["--no-daemon", "--model", "gpt-5.5-codex"],
        "the interactive CLI: no exec, no --json, no sandbox override"
    );
    assert_eq!(spec.io, ProcessIo::PseudoConsole(TerminalSize::default()));
    assert_eq!(spec.working_dir, fixture.dir.path());
    assert_eq!(spec.owner.session_id.as_str(), "session-1");
    assert_eq!(spec.owner.agent_id.as_str(), "agent-1");
    assert!(
        fixture.processes.launched().is_empty(),
        "no `codex login status` and no turn process"
    );
    assert!(session.terminal().is_some());
    assert!(session.process_id().is_some());
}

#[test]
fn the_size_of_the_console_is_the_one_the_core_asked_for() {
    let fixture = Fixture::new();
    let mut request = fixture.request_in(&[], InteractionMode::Terminal);
    request.terminal_size = TerminalSize::parse(132, 43, &cid()).unwrap();

    let _session = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    assert_eq!(fixture.console_launch().args, ["--no-daemon"]);
    assert_eq!(
        fixture.processes.console.console_size(),
        Some(TerminalSize::parse(132, 43, &cid()).unwrap())
    );
}

#[test]
fn active_skills_and_the_environment_reach_a_terminal_session_like_a_turn() {
    let fixture = Fixture::new();
    let skills = vec![SkillRef {
        name: "review".to_owned(),
        version: "1.0.0".to_owned(),
        description: "Say \"ok\" first".to_owned(),
        content_path: PathBuf::from(r"C:\skills\review\SKILL.md"),
    }];
    let mut request = fixture.request_in(&[], InteractionMode::Terminal);
    request.skills = skills.clone();
    request.environment = vec![EnvVar {
        name: "CORTEX_PROBE".to_owned(),
        value: Secret::new("1".to_owned()),
    }];

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    let spec = fixture.console_launch();
    assert_eq!(spec.args[0], "--no-daemon");
    assert_eq!(spec.args[1], "-c");
    assert_eq!(
        spec.args[2],
        format!(
            "developer_instructions={}",
            toml_string(&skill_index(&skills).unwrap())
        )
    );
    assert_eq!(spec.environment.len(), 1);
    assert_eq!(spec.environment[0].name, "CORTEX_PROBE");
}

#[test]
fn a_terminal_is_ready_on_the_first_bytes_it_prints_and_they_reach_the_core() {
    let fixture = Fixture::new();
    let session = fixture.start_terminal(&[]).unwrap();

    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();

    assert_eq!(
        fixture.sink.events(),
        [RuntimeEvent::Terminal(b"\x1b[2J> ".to_vec())],
        "raw bytes, and no lines"
    );
}

#[test]
fn a_terminal_that_exits_before_drawing_fails_the_start_with_its_exit_code() {
    let fixture = Fixture::new();
    fixture.processes.console.set_exit(FakeExit::Code(2));
    let session = fixture.start_terminal(&[]).unwrap();

    let error = session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap_err();

    assert_eq!(error.code(), "runtime.start_failed");
    assert_eq!(error.message(), "Codex exited during startup (exit code 2)");
    assert!(error.remediation().unwrap().contains("`codex`"));
    assert_eq!(
        fixture.sink.events(),
        [RuntimeEvent::Exited(Some(ProcessExit {
            state: ProcessState::Crashed,
            exit_code: Some(2),
        }))]
    );
}

#[test]
fn a_terminal_session_types_and_resizes_through_the_process_manager_and_takes_no_structured_input()
{
    let fixture = Fixture::new();
    let session = fixture.start_terminal(&[]).unwrap();
    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
    let terminal = session.terminal().unwrap();
    let resized = TerminalSize::parse(100, 30, &cid()).unwrap();

    terminal.write(b"/status\r", &cid()).unwrap();
    terminal.resize(resized, &cid()).unwrap();
    let sent = session.send("hello", &cid()).unwrap_err();
    let interrupted = session.interrupt(&cid()).unwrap_err();

    assert_eq!(fixture.processes.console.console_size(), Some(resized));
    assert_eq!(sent.code(), "runtime.unsupported_in_terminal_mode");
    assert_eq!(interrupted.code(), "runtime.unsupported_in_terminal_mode");
    assert_eq!(
        fixture.sink.events().last(),
        Some(&RuntimeEvent::Terminal(b"/status\r".to_vec())),
        "what was typed reached the console and nothing else did"
    );
    let exit = session.stop(&cid()).unwrap().unwrap();
    assert_eq!(exit.state, ProcessState::Killed);
    assert_eq!(fixture.processes.console.alive(), 0);
}

#[test]
fn a_structured_session_has_no_terminal() {
    let fixture = Fixture::new();

    let session = fixture.ready(&[]);

    assert!(session.terminal().is_none());
    assert!(fixture.processes.console.launches().is_empty());
}

#[test]
fn a_config_entry_the_runtime_does_not_understand_is_refused_in_terminal_mode_too() {
    let fixture = Fixture::new();

    let error = fixture
        .start_terminal(&[("sandbox", "danger-full-access")])
        .err()
        .unwrap();

    assert_eq!(error.code(), "runtime.invalid_config");
    assert!(fixture.processes.console.launches().is_empty());
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn a_missing_executable_fails_a_terminal_start_before_launching_anything() {
    let fixture = Fixture::new();
    let runtime = CodexRuntime::new(
        fixture.processes.clone(),
        Some(fixture.dir.path().join("missing").join("codex.exe")),
    );

    let error = runtime
        .start(
            fixture.request_in(&[], InteractionMode::Terminal),
            fixture.sink.clone(),
            &cid(),
        )
        .err()
        .unwrap();

    assert_eq!(error.code(), "runtime.not_installed");
    assert!(fixture.processes.console.launches().is_empty());
}

#[test]
fn the_login_check_runs_in_the_project_for_the_owner_with_the_environment_and_no_input() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[("model", "gpt-x")]);
    request.environment = vec![EnvVar {
        name: "CORTEX_PROBE".to_owned(),
        value: Secret::new("v=1"),
    }];
    let environment = request.environment.clone();

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    let launched = fixture.processes.launched();
    assert_eq!(launched.len(), 1, "only the check, no turn");
    let spec = &launched[0].spec;
    assert_eq!(spec.executable, fixture.dir.path().join("codex.exe"));
    assert_eq!(spec.args, ["login", "status"]);
    assert_eq!(spec.io, ProcessIo::Pipes);
    assert_eq!(spec.working_dir, fixture.dir.path());
    assert_eq!(spec.owner.session_id.as_str(), "session-1");
    assert_eq!(spec.owner.agent_id.as_str(), "agent-1");
    assert_eq!(spec.environment, environment);
    assert!(lock(&launched[0].stdin).is_empty());
    assert!(
        launched[0].stdin_closed.load(Ordering::SeqCst),
        "it must not wait for input"
    );
}

#[test]
fn ready_only_once_the_login_check_succeeded_and_its_process_is_gone() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    assert!(session.process_id().is_some(), "the check is the process");

    let early = session
        .wait_ready(Duration::from_millis(10), &cid())
        .unwrap_err();
    assert_eq!(early.code(), "runtime.start_failed");
    assert!(early.message().contains("did not answer"));
    assert_eq!(early.remediation(), Some(UNRESPONSIVE_REMEDIATION));
    fixture.processes.last().end(ProcessState::Exited, 0);

    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
    assert_eq!(session.process_id(), None);
    assert!(fixture.sink.events().is_empty(), "the check says nothing");
}

#[test]
fn a_failed_login_check_explains_itself_and_its_output_is_not_forwarded() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let check = fixture.processes.last();

    check
        .observer
        .on_output(OutputStream::Stdout, "stdout of the check");
    check.stderr("Not logged in");
    check.stderr("");
    check.end(ProcessState::Crashed, 1);

    let error = session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap_err();
    assert_eq!(error.code(), "runtime.start_failed");
    assert_eq!(error.category(), ErrorCategory::Integration);
    assert_eq!(
        error.message(),
        "Codex is not ready (`codex login status` ended with exit code 1): Not logged in"
    );
    assert_eq!(
        error.remediation(),
        Some("Run `codex login` in a terminal, then start the agent again.")
    );
    assert!(fixture.sink.events().is_empty());
    assert_eq!(
        session.send("hello", &cid()).unwrap_err().code(),
        "runtime.send_failed"
    );
}

#[test]
fn a_config_entry_the_runtime_does_not_understand_is_refused_before_launching() {
    let fixture = Fixture::new();

    for config in [
        &[("sandbox", "danger-full-access")][..],
        &[("model", "  ")][..],
    ] {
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
    let runtime = CodexRuntime::new(
        fixture.processes.clone(),
        Some(fixture.dir.path().join("missing").join("codex.exe")),
    );

    let started = runtime
        .start(fixture.request(&[]), fixture.sink.clone(), &cid())
        .err()
        .unwrap();
    let health = runtime.health(&cid()).unwrap_err();

    for error in [started, health] {
        assert_eq!(error.code(), "runtime.not_installed");
        assert_eq!(error.category(), ErrorCategory::Integration);
        assert!(error.message().contains("missing"));
        assert!(
            error
                .remediation()
                .unwrap()
                .contains("`runtimes.codex.executable`")
        );
    }
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn a_configured_shim_that_is_not_an_exe_is_refused() {
    let fixture = Fixture::new();
    let shim = fixture.dir.path().join("codex.cmd");
    fs::write(&shim, b"").unwrap();
    let runtime = CodexRuntime::new(fixture.processes.clone(), Some(shim));

    let error = runtime.health(&cid()).unwrap_err();

    assert_eq!(error.code(), "runtime.invalid_config");
    assert_eq!(error.category(), ErrorCategory::User);
    assert!(error.remediation().unwrap().contains("codex.exe"));
    assert_eq!(
        runtime
            .start(fixture.request(&[]), fixture.sink.clone(), &cid())
            .err()
            .unwrap()
            .code(),
        "runtime.invalid_config"
    );
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn health_finds_the_executable_without_launching_anything() {
    let fixture = Fixture::new();

    let health = fixture.runtime.health(&cid()).unwrap();

    assert!(health.detail.contains("codex.exe"));
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn the_executable_is_the_first_codex_exe_in_path() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    fs::write(second.path().join("codex.exe"), b"").unwrap();
    fs::write(second.path().join("codex.cmd"), b"").unwrap();

    assert_eq!(
        locate(&FixedLocator::searching([first.path(), second.path()])),
        Some(second.path().join("codex.exe"))
    );
    assert_eq!(locate(&FixedLocator::searching([first.path()])), None);
}

#[test]
fn an_npm_install_is_reported_as_unsupported_never_as_missing() {
    let fixture = Fixture::new();
    let npm = tempfile::tempdir().unwrap();
    fs::write(npm.path().join("codex.cmd"), b"").unwrap();
    let runtime = CodexRuntime::new(fixture.processes.clone(), None)
        .with_locator(Arc::new(FixedLocator::searching([npm.path()])));

    let error = runtime.health(&cid()).unwrap_err();
    assert_eq!(error.code(), "runtime.unsupported_install");
    assert!(error.message().contains("codex.cmd"));
    assert!(
        error
            .remediation()
            .unwrap()
            .contains("`runtimes.codex.executable`")
    );
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn outside_path_the_standalone_install_folder_is_found() {
    let local = tempfile::tempdir().unwrap();
    let locator = FixedLocator::default().with_folder(KnownFolder::LocalAppData, local.path());
    assert_eq!(locate(&locator), None);

    let bin = local
        .path()
        .join("Programs")
        .join("OpenAI")
        .join("Codex")
        .join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("codex.exe"), b"").unwrap();
    assert_eq!(locate(&locator), Some(bin.join("codex.exe")));

    let fixture = Fixture::new();
    let runtime =
        CodexRuntime::new(fixture.processes.clone(), None).with_locator(Arc::new(locator));
    assert_eq!(
        runtime.health(&cid()).unwrap().executable,
        Some(bin.join("codex.exe"))
    );
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn setup_is_the_standalone_installer_and_login_status_is_read_by_exit_code() {
    let fixture = Fixture::new();
    let setup = CodexRuntime::new(fixture.processes.clone(), None)
        .setup()
        .unwrap();
    assert_eq!(
        setup.install,
        InstallMethod::VendorPowerShell {
            url: "https://chatgpt.com/codex/install.ps1",
            environment: &[("CODEX_NON_INTERACTIVE", "1")],
        }
    );
    assert_eq!(setup.sign_in.args, ["login", "status"]);
    assert_eq!(setup.sign_in_command, "codex login");
    assert!(setup.sign_in_required);

    let answer = |exit_code: Option<i32>, stderr: &str| {
        (setup.sign_in.read)(&CommandOutcome {
            exit_code,
            stderr: stderr.to_owned(),
            ..CommandOutcome::default()
        })
    };
    assert_eq!(
        answer(Some(0), "Logged in using ChatGPT\n"),
        SignIn::SignedIn
    );
    assert_eq!(
        answer(
            Some(1),
            "WARNING: proceeding, even though we could not create PATH aliases\nNot logged in\n"
        ),
        SignIn::SignedOut
    );
    assert_eq!(
        answer(Some(1), "Error checking login status: io\n"),
        SignIn::Unknown
    );
    assert_eq!(answer(None, ""), SignIn::Unknown);
}

#[test]
fn a_turn_runs_codex_exec_in_the_project_with_the_prompt_on_stdin() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[("model", " gpt-x ")]);

    let turn = fixture.turn(session.as_ref(), "write a poem\nin two lines");

    assert_eq!(
        turn.spec.args,
        [
            "exec",
            "--json",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--cd",
            &fixture.project(),
            "--model",
            "gpt-x",
            "-",
        ]
    );
    assert_eq!(turn.spec.executable, fixture.dir.path().join("codex.exe"));
    assert_eq!(turn.spec.io, ProcessIo::Pipes);
    assert_eq!(turn.spec.working_dir, fixture.dir.path());
    assert_eq!(turn.spec.owner.session_id.as_str(), "session-1");
    assert_eq!(turn.spec.owner.agent_id.as_str(), "agent-1");
    assert_eq!(*lock(&turn.stdin), ["write a poem\nin two lines"]);
    assert!(
        turn.stdin_closed.load(Ordering::SeqCst),
        "Codex starts only at the end of stdin"
    );
    assert_eq!(
        session.process_id(),
        Some(ProcessId::from_string("process-2"))
    );
}

#[test]
fn an_input_while_a_turn_runs_is_refused_and_launches_nothing() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    fixture.turn(session.as_ref(), "first");

    let error = session.send("second", &cid()).unwrap_err();

    assert_eq!(error.code(), "runtime.turn_in_progress");
    assert_eq!(
        fixture.processes.launched().len(),
        2,
        "the check and the turn"
    );
}

#[test]
fn the_next_turn_resumes_the_thread_with_the_exec_flags_before_resume() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[("model", "gpt-x")]);
    let first = fixture.turn(session.as_ref(), "remember pineapple");
    assert!(!first.spec.args.contains(&"resume".to_owned()));
    answer(&first, THREAD, "ok");
    first.end(ProcessState::Exited, 0);

    let second = fixture.turn(session.as_ref(), "what word?");

    let args = &second.spec.args;
    let at = args.iter().position(|arg| arg == "resume").unwrap();
    assert_eq!(args[at + 1], THREAD);
    assert_eq!(args.last().unwrap(), "-");
    assert_eq!(&args[at + 2..], ["-"]);
    assert!(args[..at].contains(&"--sandbox".to_owned()));
    assert!(
        args[..at]
            .windows(2)
            .any(|pair| pair == ["--model", "gpt-x"]),
        "the model goes before resume too: {args:?}"
    );
}

#[test]
fn active_skills_reach_every_turn_as_developer_instructions_before_resume_and_nothing_else() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[]);
    request.skills = vec![SkillRef {
        name: "review".to_owned(),
        version: "1.0.0".to_owned(),
        description: "Say \"ok\" first".to_owned(),
        content_path: PathBuf::from(r"C:\skills\review\SKILL.md"),
    }];
    let session = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();
    fixture.processes.last().end(ProcessState::Exited, 0);
    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
    let first = fixture.turn(session.as_ref(), "hello");
    answer(&first, THREAD, "ok");
    first.end(ProcessState::Exited, 0);

    let second = fixture.turn(session.as_ref(), "again");

    let expected = format!(
        "developer_instructions=\"{}\"",
        skill_index(&[SkillRef {
            name: "review".to_owned(),
            version: "1.0.0".to_owned(),
            description: "Say \"ok\" first".to_owned(),
            content_path: PathBuf::from(r"C:\skills\review\SKILL.md"),
        }])
        .unwrap()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
    );
    for turn in [&first, &second] {
        let args = &turn.spec.args;
        let at = args.iter().position(|arg| arg == "-c").unwrap();
        assert_eq!(args[at + 1], expected);
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--sandbox", "read-only"]),
            "the sandbox stays: {args:?}"
        );
        if let Some(resume) = args.iter().position(|arg| arg == "resume") {
            assert!(at < resume, "the skills go before resume: {args:?}");
        }
        assert!(turn.spec.environment.is_empty());
    }
    assert!(second.spec.args.contains(&"resume".to_owned()));
    assert_eq!(toml_string("a\tb\u{1}"), "\"a\\tb\\u0001\"");
}

#[test]
fn a_turn_in_a_worktree_runs_there_on_a_thread_of_its_own_and_leaves_the_sessions_thread() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let first = fixture.turn(session.as_ref(), "remember pineapple");
    answer(&first, THREAD, "ok");
    first.end(ProcessState::Exited, 0);
    let worktree = fixture.dir.path().join("worktrees").join("task-1");

    session.send_in("isolated work", &worktree, &cid()).unwrap();
    let isolated = fixture.processes.last();
    let args = &isolated.spec.args;
    assert_eq!(
        isolated.spec.working_dir, worktree,
        "its process starts there"
    );
    let at = args.iter().position(|arg| arg == "--cd").unwrap();
    assert_eq!(args[at + 1], worktree.to_str().unwrap());
    assert!(
        !args.contains(&"resume".to_owned()),
        "a thread of its own: {args:?}"
    );
    assert_eq!(*lock(&isolated.stdin), ["isolated work"]);
    answer(
        &isolated,
        "019a0000-0000-7000-8000-0000000000aa",
        "done there",
    );
    isolated.end(ProcessState::Exited, 0);

    let next = fixture.turn(session.as_ref(), "what word?");
    assert_eq!(
        next.argument_after("resume"),
        Some(THREAD),
        "the session's conversation goes on where it was"
    );
    assert_eq!(
        next.spec.working_dir,
        fixture.dir.path(),
        "back in the project folder"
    );
    let at = next.spec.args.iter().position(|arg| arg == "--cd").unwrap();
    assert_eq!(next.spec.args[at + 1], fixture.dir.path().to_str().unwrap());
}

#[test]
fn a_thread_id_that_is_not_plain_is_never_an_argument() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let first = fixture.turn(session.as_ref(), "hello");
    for id in ["", "a b", "x;calc", "--last", "../x", &"a".repeat(129)] {
        first.say(&json!({"type": "thread.started", "thread_id": id}));
    }
    first.end(ProcessState::Exited, 0);

    let second = fixture.turn(session.as_ref(), "again");

    assert!(
        !second.spec.args.contains(&"resume".to_owned()),
        "{:?}",
        second.spec.args
    );
}

#[test]
fn agent_messages_notices_and_unparsed_lines_become_output_and_the_rest_does_not() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.say(&json!({"type": "thread.started", "thread_id": THREAD}));
    turn.say(&json!({"type": "turn.started"}));
    turn.say(&json!({"type": "item.completed", "item": {"type": "reasoning", "text": "thinking"}}));
    turn.say(
        &json!({"type": "item.completed", "item": {"type": "command_execution", "command": "dir"}}),
    );
    turn.say(&agent_message("line one\nline two"));
    turn.say(&json!({"type": "item.completed", "item": {"type": "error", "message": "Model metadata not found"}}));
    turn.observer.on_output(OutputStream::Stdout, "plain text");
    turn.observer.on_output(OutputStream::Stdout, "42");
    turn.observer.on_output(OutputStream::Stdout, "   ");
    turn.stderr("a warning");

    assert_eq!(
        fixture.sink.events(),
        [
            RuntimeEvent::Activity(RuntimeActivity::Reasoning {
                text: "thinking".to_owned()
            }),
            out("line one"),
            out("line two"),
            out("Error: Model metadata not found"),
            out("plain text"),
            out("42"),
            err("a warning"),
        ]
    );
}

fn tool_started(call_id: &str, tool: ToolKind) -> RuntimeEvent {
    tool_called(call_id, tool, ToolDetail::default())
}

fn tool_called(call_id: &str, tool: ToolKind, detail: ToolDetail) -> RuntimeEvent {
    RuntimeEvent::Activity(RuntimeActivity::ToolStarted {
        call_id: call_id.to_owned(),
        tool,
        detail,
    })
}

fn tool_finished(call_id: &str, succeeded: bool) -> RuntimeEvent {
    RuntimeEvent::Activity(RuntimeActivity::ToolFinished {
        call_id: call_id.to_owned(),
        succeeded,
        output: None,
    })
}

fn execute(command: &str) -> ToolKind {
    ToolKind::Execute {
        command: Some(command.to_owned()),
    }
}

fn plan_updated(steps: &[PlanStepStatus]) -> RuntimeEvent {
    RuntimeEvent::Activity(RuntimeActivity::PlanUpdated {
        steps: steps.to_vec(),
    })
}

/// A command item as `codex exec --json` prints it.
fn command_item(id: &str, command: &str, status: &str, exit_code: Option<i32>) -> Value {
    json!({
        "id": id, "type": "command_execution", "command": command,
        "aggregated_output": "", "exit_code": exit_code, "status": status,
    })
}

fn item_event(event: &str, item: Value) -> Value {
    json!({"type": event, "item": item})
}

#[test]
fn a_command_is_started_once_and_ended_with_its_exit_code_among_the_output() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");
    let test = r#"powershell.exe -Command "cargo test""#;
    let running = command_item("item_1", test, "in_progress", None);

    turn.say(&json!({"type": "thread.started", "thread_id": THREAD}));
    turn.say(&json!({"type": "turn.started"}));
    turn.say(&item_event("item.started", running.clone()));
    turn.say(&item_event("item.updated", running));
    turn.say(&item_event(
        "item.completed",
        command_item("item_1", test, "completed", Some(101)),
    ));
    turn.say(&agent_message("two tests failed"));
    turn.say(&item_event(
        "item.started",
        command_item("item_2", "dir", "in_progress", None),
    ));
    turn.say(&item_event(
        "item.completed",
        command_item("item_2", "dir", "completed", Some(0)),
    ));
    turn.say(&json!({"type": "turn.completed", "usage": {}}));
    turn.end(ProcessState::Exited, 0);

    assert_eq!(
        fixture.sink.events(),
        [
            tool_started("item_1", execute(test)),
            tool_finished("item_1", false),
            out("two tests failed"),
            tool_started("item_2", execute("dir")),
            tool_finished("item_2", true),
            RuntimeEvent::TurnEnded(TurnOutcome::Completed {
                result: Some("two tests failed".to_owned())
            }),
        ]
    );
}

#[test]
fn a_call_seen_only_when_it_completed_is_started_and_ended_together() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.say(&item_event(
        "item.completed",
        command_item("item_1", "ls", "completed", Some(0)),
    ));

    assert_eq!(
        fixture.sink.events(),
        [
            tool_started("item_1", execute("ls")),
            tool_finished("item_1", true),
        ]
    );
}

#[test]
fn a_command_ends_well_only_when_completed_with_exit_code_zero() {
    let outcome = |status: &str, exit_code: Option<i32>| {
        let line = item_event("item.completed", command_item("c", "x", status, exit_code));
        match translate(&line.to_string()) {
            Translated::Tool { finished, .. } => finished,
            other => panic!("a tool call: {other:?}"),
        }
    };
    assert_eq!(outcome("completed", Some(0)), Some(true));
    assert_eq!(outcome("completed", Some(1)), Some(false));
    assert_eq!(outcome("failed", Some(1)), Some(false));
    assert_eq!(outcome("failed", None), Some(false));
    // A declined command never ran: its end is not a result.
    assert_eq!(outcome("declined", None), None);
    // What Codex did not say is not guessed.
    assert_eq!(outcome("completed", None), None);
    assert_eq!(outcome("in_progress", None), None);
    let no_status = item_event(
        "item.completed",
        json!({"id": "c", "type": "command_execution", "exit_code": 0}),
    );
    assert_eq!(
        translate(&no_status.to_string()),
        Translated::Tool {
            call_id: "c".to_owned(),
            tool: ToolKind::Execute { command: None },
            detail: ToolDetail::default(),
            finished: None,
            output: None,
        }
    );
}

#[test]
fn a_finished_command_reports_what_it_printed_and_a_reasoning_item_its_text() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");
    let mut done = command_item("item_1", "cargo test", "completed", Some(101));
    done["aggregated_output"] = json!("2 failed");

    turn.say(&item_event("item.completed", done));
    turn.say(&item_event(
        "item.completed",
        json!({"id": "item_2", "type": "reasoning", "text": "  Look at the failing test  "}),
    ));
    turn.say(&item_event(
        "item.completed",
        json!({"id": "item_3", "type": "reasoning", "text": "  "}),
    ));

    assert_eq!(
        fixture.sink.events(),
        [
            tool_started("item_1", execute("cargo test")),
            RuntimeEvent::Activity(RuntimeActivity::ToolFinished {
                call_id: "item_1".to_owned(),
                succeeded: false,
                output: Some("2 failed".to_owned()),
            }),
            RuntimeEvent::Activity(RuntimeActivity::Reasoning {
                text: "Look at the failing test".to_owned()
            }),
        ]
    );
}

#[test]
fn file_changes_searches_and_mcp_calls_are_tool_calls_of_their_kind() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");
    let mcp = |status: &str| {
        json!({"id": "item_2", "type": "mcp_tool_call", "server": "docs",
            "tool": "search", "arguments": {}, "status": status})
    };
    let change = |id: &str, status: &str| {
        json!({"id": id, "type": "file_change", "status": status,
            "changes": [{"path": "src/lib.rs", "kind": "update"}]})
    };

    turn.say(&item_event(
        "item.completed",
        json!({"id": "item_1", "type": "web_search", "query": "serde json"}),
    ));
    turn.say(&item_event("item.started", mcp("in_progress")));
    turn.say(&item_event("item.completed", mcp("failed")));
    turn.say(&item_event("item.completed", change("item_3", "completed")));
    turn.say(&item_event("item.completed", change("item_4", "failed")));
    turn.say(&item_event("item.started", change("item_5", "in_progress")));

    assert_eq!(
        fixture.sink.events(),
        [
            // A search says nothing about how it ended.
            tool_called("item_1", ToolKind::Fetch, target("serde json")),
            tool_called(
                "item_2",
                ToolKind::Other,
                ToolDetail {
                    name: Some("docs/search".to_owned()),
                    target: None
                }
            ),
            tool_finished("item_2", false),
            tool_called("item_3", ToolKind::Edit, target("src/lib.rs")),
            tool_finished("item_3", true),
            tool_called("item_4", ToolKind::Edit, target("src/lib.rs")),
            tool_finished("item_4", false),
            tool_called("item_5", ToolKind::Edit, target("src/lib.rs")),
        ]
    );
}

fn target(target: &str) -> ToolDetail {
    ToolDetail {
        name: None,
        target: Some(target.to_owned()),
    }
}

#[test]
fn a_todo_list_is_the_plan_each_time_it_is_written() {
    use PlanStepStatus::{Completed, Pending};

    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");
    let list = |completed: &[bool]| {
        let steps: Vec<Value> = completed
            .iter()
            .map(|done| json!({"text": "Step", "completed": done}))
            .collect();
        json!({"id": "item_9", "type": "todo_list", "items": steps})
    };

    turn.say(&item_event("item.started", list(&[false, false])));
    turn.say(&item_event("item.updated", list(&[true, false])));
    turn.say(&item_event("item.completed", list(&[true, true])));
    turn.say(&item_event("item.completed", list(&[])));
    // A step is done only when Codex says `completed: true`.
    turn.say(&item_event(
        "item.updated",
        json!({"id": "item_9", "type": "todo_list", "items": [
            {"text": "Step"}, {"text": "Step", "completed": "yes"}, {"text": "Step", "completed": true}
        ]}),
    ));
    // Not a list: nothing.
    turn.say(&item_event(
        "item.updated",
        json!({"id": "item_9", "type": "todo_list", "items": "none"}),
    ));

    assert_eq!(
        fixture.sink.events(),
        [
            plan_updated(&[Pending, Pending]),
            plan_updated(&[Completed, Pending]),
            plan_updated(&[Completed, Completed]),
            plan_updated(&[]),
            plan_updated(&[Pending, Pending, Completed]),
        ]
    );
}

#[test]
fn what_is_not_a_tool_call_or_cannot_be_read_reports_no_activity() {
    for line in [
        r#"{"type":"item.started","item":{"id":"item_1","type":"reasoning","text":"thinking"}}"#,
        r#"{"type":"item.started","item":{"id":"item_1","type":"agent_message","text":"partial"}}"#,
        r#"{"type":"item.updated","item":{"id":"item_1","type":"error","message":"careful"}}"#,
        r#"{"type":"item.started","item":{"id":"item_1","type":"collab_tool_call","status":"in_progress"}}"#,
        // No id: the call could not be matched with its end.
        r#"{"type":"item.started","item":{"type":"command_execution","command":"dir"}}"#,
        r#"{"type":"item.started","item":{"id":4,"type":"file_change"}}"#,
        r#"{"type":"item.started","item":"command_execution"}"#,
        r#"{"type":"item.started"}"#,
        r#"{"type":"turn.started","item":{"id":"item_1","type":"command_execution"}}"#,
    ] {
        assert_eq!(translate(line), Translated::Nothing, "{line}");
    }
}

#[test]
fn only_the_first_calls_of_a_turn_are_tracked_so_a_runaway_turn_stays_bounded() {
    let mut run = Run::new(1, RunKind::Turn, &cid());
    for number in 0..MAX_TRACKED_CALLS {
        let started = run.tool_activity(
            format!("item_{number}"),
            ToolKind::Read,
            ToolDetail::default(),
            None,
            None,
        );
        assert_eq!(started.len(), 1);
    }
    // Past the bound a new call is not reported, but a known one still ends.
    assert!(
        run.tool_activity(
            "late".to_owned(),
            ToolKind::Read,
            ToolDetail::default(),
            Some(true),
            None
        )
        .is_empty()
    );
    assert_eq!(
        run.tool_activity(
            "item_0".to_owned(),
            ToolKind::Read,
            ToolDetail::default(),
            Some(true),
            None
        ),
        [RuntimeActivity::ToolFinished {
            call_id: "item_0".to_owned(),
            succeeded: true,
            output: None
        }]
    );
    assert_eq!(run.started_calls.len(), MAX_TRACKED_CALLS);
}

#[test]
fn a_completed_turn_ends_after_its_output_and_its_process_with_the_last_message() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    answer(&turn, THREAD, "first");
    turn.say(&agent_message("the final answer"));
    assert!(
        !fixture
            .sink
            .events()
            .iter()
            .any(|event| matches!(event, RuntimeEvent::TurnEnded(_))),
        "the turn is over only when its process is gone"
    );
    assert!(session.process_id().is_some());
    turn.end(ProcessState::Exited, 0);

    assert_eq!(
        fixture.sink.events(),
        [
            out("first"),
            out("the final answer"),
            RuntimeEvent::TurnEnded(TurnOutcome::Completed {
                result: Some("the final answer".to_owned())
            }),
        ]
    );
    assert_eq!(session.process_id(), None);
    session.send("next", &cid()).unwrap();
}

#[test]
fn a_failed_turn_reports_the_readable_message_of_the_error_body() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");
    let body = r#"{"type":"error","status":400,"error":{"type":"invalid_request_error","message":"The 'x' model is not supported."}}"#;

    turn.say(&json!({"type": "thread.started", "thread_id": THREAD}));
    turn.say(&json!({"type": "error", "message": body}));
    turn.say(&json!({"type": "turn.failed", "error": {"message": body}}));
    turn.end(ProcessState::Crashed, 1);

    assert_eq!(
        fixture.sink.events(),
        [
            out("Turn failed: The 'x' model is not supported."),
            failed(
                TurnFailureKind::RuntimeError,
                "The 'x' model is not supported."
            ),
        ]
    );
    session
        .send("the session takes the next input", &cid())
        .unwrap();
}

#[test]
fn an_error_event_alone_fails_the_turn_but_a_completion_after_it_wins() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let transient = fixture.turn(session.as_ref(), "one");
    transient.say(&json!({"type": "error", "message": "Reconnecting... 1/5"}));
    answer(&transient, THREAD, "recovered");
    transient.end(ProcessState::Exited, 0);
    let fatal = fixture.turn(session.as_ref(), "two");
    fatal.say(&json!({"type": "error", "message": "stream closed"}));
    fatal.end(ProcessState::Crashed, 1);

    let ended: Vec<RuntimeEvent> = fixture
        .sink
        .events()
        .into_iter()
        .filter(|event| matches!(event, RuntimeEvent::TurnEnded(_)))
        .collect();
    assert_eq!(
        ended,
        [
            RuntimeEvent::TurnEnded(TurnOutcome::Completed {
                result: Some("recovered".to_owned())
            }),
            failed(TurnFailureKind::RuntimeError, "stream closed"),
        ]
    );
}

#[test]
fn a_process_that_ends_without_a_result_fails_the_turn_with_its_exit_code_and_stderr() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.stderr("fatal: could not start");
    turn.end(ProcessState::Crashed, 3);

    let message = "Codex exited before finishing the turn (exit code 3): fatal: could not start";
    assert_eq!(
        fixture.sink.events(),
        [
            err("fatal: could not start"),
            out(&format!("Turn failed: {message}")),
            failed(TurnFailureKind::ProcessExited, message),
        ]
    );
}

#[test]
fn a_process_that_ended_during_launch_fails_the_turn_once_and_the_send_is_accepted() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    *lock(&fixture.processes.dies_at_launch) = Some("error: unexpected argument");

    session.send("hello", &cid()).unwrap();

    let events = fixture.sink.events();
    assert_eq!(events.len(), 3, "{events:?}");
    assert!(matches!(
        &events[2],
        RuntimeEvent::TurnEnded(TurnOutcome::Failed { cause })
            if cause.kind == TurnFailureKind::ProcessExited
                && cause.message.contains("error: unexpected argument")
    ));
    assert_eq!(session.process_id(), None);
}

#[test]
fn an_input_that_cannot_be_written_ends_the_process_and_the_turn_never_was() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    fixture
        .processes
        .refuse_writes
        .store(true, Ordering::SeqCst);

    let error = session.send("hello", &cid()).unwrap_err();

    assert_eq!(error.code(), "runtime.send_failed");
    assert_eq!(fixture.processes.last().stops(), [END_GRACE]);
    assert_eq!(fixture.processes.live(), 0);
    assert!(
        fixture.sink.events().is_empty(),
        "no turn began, so none ended: {:?}",
        fixture.sink.events()
    );
    fixture
        .processes
        .refuse_writes
        .store(false, Ordering::SeqCst);
    session.send("again", &cid()).unwrap();
}

#[test]
fn a_spawn_that_fails_is_the_error_of_the_send_and_the_session_goes_on() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    fixture.processes.refuse_spawn.store(true, Ordering::SeqCst);

    let error = session.send("hello", &cid()).unwrap_err();

    assert_eq!(error.code(), "process.spawn_failed");
    assert_eq!(session.process_id(), None);
    fixture
        .processes
        .refuse_spawn
        .store(false, Ordering::SeqCst);
    session.send("again", &cid()).unwrap();
}

#[test]
fn a_turn_whose_process_lingers_after_its_end_is_ended_by_the_watchdog() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    answer(&turn, THREAD, "done");

    let events = fixture.sink.wait_until(|events| {
        events
            .iter()
            .any(|e| matches!(e, RuntimeEvent::TurnEnded(_)))
    });
    assert_eq!(
        events.last(),
        Some(&RuntimeEvent::TurnEnded(TurnOutcome::Completed {
            result: Some("done".to_owned())
        })),
        "the forced end does not make a completed turn a failed one"
    );
    assert_eq!(turn.stops(), [END_GRACE]);
    assert_eq!(fixture.processes.live(), 0);
}

#[test]
fn a_process_that_exits_by_itself_is_left_alone_by_the_watchdog() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    answer(&turn, THREAD, "done");
    turn.end(ProcessState::Exited, 0);
    thread::sleep(Duration::from_millis(200));

    assert!(turn.stops().is_empty());
}

#[test]
fn interrupt_ends_the_turn_process_and_the_turn_as_interrupted() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "long work");
    turn.say(&json!({"type": "thread.started", "thread_id": THREAD}));

    session.interrupt(&cid()).unwrap();

    assert_eq!(turn.stops(), [END_GRACE]);
    assert_eq!(
        fixture.sink.events(),
        [
            out("Turn interrupted."),
            failed(TurnFailureKind::Interrupted, "Turn interrupted."),
        ]
    );
    assert_eq!(session.process_id(), None);
    session.interrupt(&cid()).unwrap();
    assert_eq!(
        turn.stops().len(),
        1,
        "an idle session has nothing to interrupt"
    );
    let next = fixture.turn(session.as_ref(), "again");
    assert_eq!(
        next.argument_after("resume"),
        Some(THREAD),
        "the interrupted turn's conversation goes on"
    );
}

#[test]
fn interrupt_does_nothing_while_the_check_runs_or_once_codex_said_the_turn_is_over() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    session.interrupt(&cid()).unwrap();
    assert!(
        fixture.processes.last().stops().is_empty(),
        "the check is not a turn"
    );
    fixture.processes.last().end(ProcessState::Exited, 0);
    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
    let turn = fixture.turn(session.as_ref(), "hello");
    answer(&turn, THREAD, "done");

    session.interrupt(&cid()).unwrap();
    turn.end(ProcessState::Exited, 0);

    assert!(turn.stops().is_empty());
    assert_eq!(
        fixture.sink.events().last(),
        Some(&RuntimeEvent::TurnEnded(TurnOutcome::Completed {
            result: Some("done".to_owned())
        }))
    );
}

#[test]
fn stop_during_a_turn_ends_its_process_then_reports_the_turn_and_the_session_once_last() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "long work");

    let exit = session.stop(&cid()).unwrap();

    let exit = exit.expect("the turn's process was ended");
    assert_eq!(exit.state, ProcessState::Killed);
    assert_eq!(turn.stops(), [END_GRACE]);
    let expected = [
        failed(TurnFailureKind::ProcessExited, TURN_STOPPED),
        RuntimeEvent::Exited(Some(exit)),
    ];
    assert_eq!(fixture.sink.events(), expected);
    assert_eq!(session.stop(&cid()).unwrap(), Some(exit), "idempotent");
    assert_eq!(fixture.sink.events(), expected, "nothing more is reported");
    assert_eq!(
        session.send("late", &cid()).unwrap_err().code(),
        "runtime.send_failed"
    );
    assert_eq!(
        session.interrupt(&cid()).unwrap_err().code(),
        "runtime.interrupt_failed"
    );
    assert_eq!(fixture.processes.live(), 0);
}

#[test]
fn stop_between_turns_ends_nothing_and_reports_the_session_alone() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);

    assert_eq!(session.stop(&cid()).unwrap(), None);

    assert_eq!(fixture.sink.events(), [RuntimeEvent::Exited(None)]);
}

#[test]
fn stop_while_the_login_check_runs_ends_it_and_the_start_fails() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();

    let exit = session.stop(&cid()).unwrap();

    assert_eq!(exit.unwrap().state, ProcessState::Killed);
    let error = session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap_err();
    assert_eq!(error.message(), "Codex was stopped before it was ready");
    assert_eq!(fixture.sink.events(), [RuntimeEvent::Exited(exit)]);
    assert_eq!(fixture.processes.live(), 0);
}

#[test]
fn a_session_let_go_while_a_turn_runs_forgets_it_without_reporting() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    drop(session);
    turn.end(ProcessState::Killed, 1);

    assert!(fixture.sink.events().is_empty());
}

#[test]
fn translate_reads_the_events_cortex_uses() {
    assert_eq!(
        translate(&json!({"type": "thread.started", "thread_id": THREAD}).to_string()),
        Translated::Thread(THREAD.to_owned())
    );
    assert_eq!(
        translate(&agent_message("hi\nthere").to_string()),
        Translated::Message("hi\nthere".to_owned())
    );
    assert_eq!(
        translate(
            r#"{"type":"item.completed","item":{"id":"item_1","type":"error","message":"careful"}}"#
        ),
        Translated::Notice("careful".to_owned())
    );
    assert_eq!(
        translate(r#"{"type":"turn.completed","usage":{"input_tokens":3}}"#),
        Translated::TurnCompleted
    );
    assert_eq!(
        translate(r#"{"type":"turn.failed","error":{"message":"plain reason"}}"#),
        Translated::TurnFailed("plain reason".to_owned())
    );
    assert_eq!(
        translate(r#"{"type":"error","message":"{\"error\":{\"message\":\"nested\"}}"}"#),
        Translated::Error("nested".to_owned())
    );
    assert_eq!(
        translate(r#"{"type":"turn.failed"}"#),
        Translated::TurnFailed("unknown error".to_owned())
    );
}

#[test]
fn translate_ignores_what_cortex_does_not_use_and_keeps_what_it_cannot_read() {
    for line in [
        r#"{"type":"turn.started"}"#,
        r#"{"type":"item.started","item":{"type":"command_execution"}}"#,
        r#"{"type":"item.completed","item":{"type":"todo_list"}}"#,
        r#"{"type":"item.completed","item":{"type":"agent_message"}}"#,
        r#"{"type":"thread.started"}"#,
        r#"{"unexpected":true}"#,
        "",
        "   ",
    ] {
        assert_eq!(translate(line), Translated::Nothing, "{line}");
    }
    for line in ["plain text", "{broken", "42", "\"quoted\"", "[1,2]"] {
        assert_eq!(translate(line), Translated::Unparsed, "{line}");
    }
}

#[test]
fn a_failure_message_is_the_readable_part_of_an_error_body_or_the_text_itself() {
    assert_eq!(failure_message(None), "unknown error");
    assert_eq!(failure_message(Some("  ")), "unknown error");
    assert_eq!(failure_message(Some(" boom ")), "boom");
    assert_eq!(
        failure_message(Some(r#"{"message":"top level"}"#)),
        "top level"
    );
    assert_eq!(
        failure_message(Some(r#"{"status":500}"#)),
        r#"{"status":500}"#
    );
}

#[test]
fn notices_are_prefixed_on_their_first_line_only() {
    assert_eq!(prefixed_lines("Error: ", "one"), ["Error: one"]);
    assert_eq!(prefixed_lines("Error: ", "one\ntwo"), ["Error: one", "two"]);
    assert_eq!(prefixed_lines("Error: ", ""), ["Error:"]);
}

/// The adapter over the scripted Process Manager, for the contract suite.
struct CodexHarness {
    fixture: Fixture,
}

impl CodexHarness {
    fn new() -> Self {
        Self {
            fixture: Fixture::over(FakeProcesses::new(true)),
        }
    }
}

impl RuntimeContractHarness for CodexHarness {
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
            agent_id: AgentId::from_string("agent-1"),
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
            .logged_in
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
        Some(Box::new(CodexRuntime::new(
            self.fixture.processes.clone(),
            Some(self.fixture.dir.path().join("missing").join("codex.exe")),
        )))
    }
}

#[test]
fn the_adapter_satisfies_the_runtime_contract() {
    runtime_contract::run(CodexHarness::new);
}

/// Records events, and holds a `TurnEnded` back while its gate is closed, to
/// widen the window between a turn's process exiting and its end reported.
#[derive(Default)]
struct GatedSink {
    events: Mutex<Vec<RuntimeEvent>>,
    /// (gate closed, a `TurnEnded` is waiting at it)
    gate: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl GatedSink {
    fn close_gate(&self) {
        lock(&self.gate).0 = true;
    }

    fn open_gate(&self) {
        lock(&self.gate).0 = false;
        self.changed.notify_all();
    }

    fn wait_until_held(&self) {
        let gate = lock(&self.gate);
        let (gate, _) = self
            .changed
            .wait_timeout_while(gate, Duration::from_secs(5), |gate| !gate.1)
            .unwrap_or_else(PoisonError::into_inner);
        assert!(gate.1, "a TurnEnded reached the gate");
    }

    fn events(&self) -> Vec<RuntimeEvent> {
        lock(&self.events).clone()
    }
}

impl RuntimeEventSink for GatedSink {
    fn on_event(&self, event: RuntimeEvent) {
        if matches!(event, RuntimeEvent::TurnEnded(_)) {
            let mut gate = lock(&self.gate);
            gate.1 = true;
            self.changed.notify_all();
            let _gate = self
                .changed
                .wait_while(gate, |gate| gate.0)
                .unwrap_or_else(PoisonError::into_inner);
        }
        lock(&self.events).push(event);
    }
}

/// A turn whose process exits by itself just before `stop`: `stop` waits for
/// that turn's end to be reported, so `Exited` still comes last.
#[test]
fn stop_waits_for_the_end_of_a_turn_whose_process_just_exited() {
    let fixture = Fixture::new();
    let sink = Arc::new(GatedSink::default());
    let session = fixture
        .runtime
        .start(fixture.request(&[]), sink.clone(), &cid())
        .unwrap();
    fixture.processes.last().end(ProcessState::Exited, 0);
    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
    let turn = fixture.turn(session.as_ref(), "hello");
    answer(&turn, THREAD, "hi");
    sink.close_gate();

    let exiting = thread::spawn(move || turn.end(ProcessState::Exited, 0));
    sink.wait_until_held();
    let stopping = thread::spawn(move || session.stop(&cid()));
    thread::sleep(Duration::from_millis(100));
    let before_release = sink.events();
    sink.open_gate();
    exiting.join().unwrap();
    let exit = stopping.join().unwrap().unwrap();

    assert!(
        !before_release
            .iter()
            .any(|event| matches!(event, RuntimeEvent::Exited(_))),
        "stop waited for the turn's end: {before_release:?}"
    );
    assert_eq!(exit, None, "the turn's process had already ended");
    let events = sink.events();
    assert_eq!(events.last(), Some(&RuntimeEvent::Exited(None)));
    assert!(
        events.contains(&RuntimeEvent::TurnEnded(TurnOutcome::Completed {
            result: Some("hi".to_owned())
        }))
    );
}

#[test]
fn the_model_list_keeps_the_models_codexs_picker_lists() {
    let outcome = CommandOutcome {
        exit_code: Some(0),
        stdout: r#"{"models":[{"slug":"gpt-reserve","visibility":"hide"},{"slug":"gpt-5.6-terra","visibility":"list"},{"slug":"gpt-6-luna","visibility":"list"}]}"#.to_owned(),
        ..CommandOutcome::default()
    };

    assert_eq!(read_models(&outcome), ["gpt-5.6-terra", "gpt-6-luna"]);
    let broken = CommandOutcome {
        stdout: "{\"models\":[".to_owned(),
        ..outcome
    };
    assert!(read_models(&broken).is_empty());
}

#[test]
fn yolo_starts_a_terminal_with_the_clis_bypass_flag() {
    let fixture = Fixture::new();
    let mut request = fixture.request_in(&[], InteractionMode::Terminal);
    request.environment = vec![EnvVar {
        name: cortex_domain::runtime::YOLO_ENV.to_owned(),
        value: Secret::new("1".to_owned()),
    }];

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    assert_eq!(
        fixture.console_launch().args,
        ["--no-daemon", "--dangerously-bypass-approvals-and-sandbox"]
    );
}
