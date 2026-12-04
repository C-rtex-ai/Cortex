use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use cortex_domain::agent::{AgentRole, InteractionMode};
use cortex_domain::ids::{AgentId, SessionId};
use cortex_domain::process::{EnvVar, OrphanReconciliation, ProcessSnapshot, ProcessState};
use cortex_domain::runtime::ProcessStrategy;
use cortex_domain::secret::Secret;
use cortex_domain::skill::SkillRef;
use cortex_domain::terminal::TerminalSize;
use cortex_domain::testing::runtime_contract::{self, RuntimeContractHarness, TurnScript};
use cortex_domain::testing::{FixedLocator, SequentialIds};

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
            skills: Vec::new(),
            role: Default::default(),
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

/// The turn ends among `events`, in order.
fn turn_ends(events: &[RuntimeEvent]) -> Vec<TurnOutcome> {
    events
        .iter()
        .filter_map(|event| match event {
            RuntimeEvent::TurnEnded(outcome) => Some(outcome.clone()),
            _ => None,
        })
        .collect()
}

fn completed(result: Option<&str>) -> TurnOutcome {
    TurnOutcome::Completed {
        result: result.map(str::to_owned),
    }
}

fn failed(kind: TurnFailureKind, message: &str) -> TurnOutcome {
    TurnOutcome::Failed {
        cause: TurnFailure {
            kind,
            message: message.to_owned(),
        },
    }
}

/// The CLI's answer to the control request `request_id`.
fn control_response(request_id: &str, error: Option<&str>) -> String {
    match error {
        None => json!({
            "type": "control_response",
            "response": {"subtype": "success", "request_id": request_id, "response": {"still_queued": []}},
        }),
        Some(error) => json!({
            "type": "control_response",
            "response": {"subtype": "error", "request_id": request_id, "error": error},
        }),
    }
    .to_string()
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
            "host",
            "--permission-prompt-tool",
            "stdio",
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

    assert_eq!(
        locate(&FixedLocator::searching([first.path(), second.path()])),
        Some(second.path().join("claude.exe"))
    );
    assert_eq!(locate(&FixedLocator::searching([first.path()])), None);
}

#[test]
fn outside_path_the_native_and_winget_install_folders_are_found() {
    let profile = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    let links = local.path().join("Microsoft").join("WinGet").join("Links");
    fs::create_dir_all(&links).unwrap();
    fs::write(links.join("claude.exe"), b"").unwrap();
    let locator = FixedLocator::default()
        .with_folder(KnownFolder::UserProfile, profile.path())
        .with_folder(KnownFolder::LocalAppData, local.path());
    assert_eq!(locate(&locator), Some(links.join("claude.exe")));

    // The native installer's folder, which it never adds to PATH, comes first.
    let native = profile.path().join(".local").join("bin");
    fs::create_dir_all(&native).unwrap();
    fs::write(native.join("claude.exe"), b"").unwrap();
    assert_eq!(locate(&locator), Some(native.join("claude.exe")));

    // A claude.exe in PATH still wins over both.
    let in_path = tempfile::tempdir().unwrap();
    fs::write(in_path.path().join("claude.exe"), b"").unwrap();
    let mut first = locator.clone();
    first.dirs.push(in_path.path().to_path_buf());
    assert_eq!(locate(&first), Some(in_path.path().join("claude.exe")));
}

#[test]
fn an_npm_install_is_reported_as_unsupported_never_as_missing() {
    let fixture = Fixture::new();
    let npm = tempfile::tempdir().unwrap();
    fs::write(npm.path().join("claude.cmd"), b"").unwrap();
    let runtime = ClaudeCodeRuntime::new(fixture.processes.clone(), None)
        .with_locator(Arc::new(FixedLocator::searching([npm.path()])));

    let error = runtime.health(&cid()).unwrap_err();
    assert_eq!(error.code(), "runtime.unsupported_install");
    assert!(error.message().contains("claude.cmd"));
    assert!(
        error
            .remediation()
            .unwrap()
            .contains("does not install a second copy")
    );

    // A native claude.exe anywhere Cortex looks still wins.
    fs::write(npm.path().join("claude.exe"), b"").unwrap();
    assert!(runtime.health(&cid()).is_ok());
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn health_names_the_executable_the_locator_finds() {
    let fixture = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("claude.exe"), b"").unwrap();
    let runtime = ClaudeCodeRuntime::new(fixture.processes.clone(), None)
        .with_locator(Arc::new(FixedLocator::searching([dir.path()])));

    let report = runtime.health(&cid()).unwrap();
    assert_eq!(report.executable, Some(dir.path().join("claude.exe")));

    let missing = ClaudeCodeRuntime::new(fixture.processes.clone(), None)
        .with_locator(Arc::new(FixedLocator::default()));
    let error = missing.health(&cid()).unwrap_err();
    assert_eq!(error.code(), "runtime.not_installed");
    assert!(error.message().contains("usual install folders"));
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn setup_is_the_winget_package_and_auth_status_reads_only_logged_in() {
    let fixture = Fixture::new();
    let runtime = ClaudeCodeRuntime::new(fixture.processes.clone(), None);
    let setup = runtime.setup().unwrap();
    assert_eq!(
        setup.install,
        InstallMethod::Winget {
            package_id: "Anthropic.ClaudeCode"
        }
    );
    assert_eq!(setup.version_args, ["--version"]);
    assert_eq!(setup.probe_environment, [("DISABLE_AUTOUPDATER", "1")]);
    assert_eq!(setup.sign_in.args, ["auth", "status", "--json"]);
    assert_eq!(setup.sign_in_command, "claude auth login");
    assert!(setup.sign_in_required);

    let answer = |exit_code: Option<i32>, stdout: &str| {
        (setup.sign_in.read)(&CommandOutcome {
            exit_code,
            stdout: stdout.to_owned(),
            ..CommandOutcome::default()
        })
    };
    let signed_in =
        r#"{"loggedIn":true,"authMethod":"claude.ai","email":"someone@example.invalid"}"#;
    assert_eq!(answer(Some(0), signed_in), SignIn::SignedIn);
    assert_eq!(
        answer(Some(1), r#"{"loggedIn":false,"authMethod":"none"}"#),
        SignIn::SignedOut
    );
    assert_eq!(answer(Some(1), "not json"), SignIn::SignedOut);
    assert_eq!(answer(Some(0), r#"{"loggedIn":false}"#), SignIn::SignedOut);
    assert_eq!(answer(Some(0), ""), SignIn::SignedIn);
    assert_eq!(answer(Some(2), signed_in), SignIn::Unknown);
    assert_eq!(answer(None, ""), SignIn::Unknown);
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
        Some(&RuntimeEvent::Exited(Some(exit)))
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

    let events = fixture.sink.events();
    let texts: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            RuntimeEvent::Output { stream, text } => Some((*stream, text.clone())),
            RuntimeEvent::TurnEnded(_) => None,
            other => panic!("only output and turn ends: {other:?}"),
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
    assert_eq!(
        turn_ends(&events),
        [
            completed(Some("Hello")),
            failed(TurnFailureKind::RuntimeError, "error_during_execution"),
        ]
    );
}

#[test]
fn stopping_closes_stdin_with_a_grace_period_through_the_process_manager() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let (_, process) = fixture.processes.only();

    let exit = session.stop(&cid()).unwrap();

    assert_eq!(exit.unwrap().state, ProcessState::Exited);
    assert_eq!(*lock(&process.stops), [STOP_GRACE]);
}

/// QA-005: a start cut short does not wait the whole grace for a CLI that
/// is still initializing.
#[test]
fn aborting_a_start_ends_the_process_after_the_short_grace() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let (_, process) = fixture.processes.only();

    let exit = session.abort(&cid()).unwrap();

    assert_eq!(exit.unwrap().state, ProcessState::Exited);
    assert_eq!(*lock(&process.stops), [ABORT_GRACE]);
}

/// The version the scripted CLI reports in its `system`/`init` message.
const SCRIPTED_CLI_VERSION: &str = "9.9.9";

/// A Process Manager double that behaves like the real one where the contract
/// looks: it answers the `initialize` request, plays the CLI's turns and
/// interrupts, ends its process when stdin closes, and reports every exit to
/// the observer before `stop` returns.
struct ScriptedProcesses {
    launched: Mutex<Vec<Arc<ScriptedProcess>>>,
    /// Who each process was launched for.
    owners: Mutex<Vec<ProcessOwner>>,
    /// Processes launched from now on end at once, like a bad flag.
    dies_at_launch: AtomicBool,
    /// How the turns of every process end; shared with them.
    script: Arc<Mutex<TurnScript>>,
}

impl Default for ScriptedProcesses {
    fn default() -> Self {
        Self {
            launched: Mutex::default(),
            owners: Mutex::default(),
            dies_at_launch: AtomicBool::default(),
            script: Arc::new(Mutex::new(TurnScript::Complete)),
        }
    }
}

struct ScriptedProcess {
    observer: Arc<dyn ProcessObserver>,
    exit: Mutex<Option<ProcessExit>>,
    /// The console size of a process launched in a pseudoconsole.
    console: Option<Mutex<TerminalSize>>,
    /// The `(name, value)` variables it was launched with.
    environment: Vec<(String, String)>,
    script: Arc<Mutex<TurnScript>>,
    /// Turns that keep running until an interrupt ends one of them.
    held: Mutex<usize>,
    /// `system`/`init` comes once, with the first input.
    announced: AtomicBool,
}

impl ScriptedProcess {
    fn say(&self, message: &Value) {
        self.observer
            .on_output(OutputStream::Stdout, &message.to_string());
    }

    /// What Claude Code does with one line of its stdin.
    fn hear(&self, message: &Value) {
        match (
            message["type"].as_str(),
            message["request"]["subtype"].as_str(),
        ) {
            (Some("control_request"), Some("initialize")) => {
                self.say(&json!({
                    "type": "control_response",
                    "response": {"subtype": "success", "request_id": READY_REQUEST_ID},
                }));
            }
            (Some("control_request"), Some("interrupt")) => {
                self.observer.on_output(
                    OutputStream::Stdout,
                    &control_response(message["request_id"].as_str().unwrap(), None),
                );
                let mut held = lock(&self.held);
                if *held > 0 {
                    *held -= 1;
                    self.say(&json!({
                        "type": "result",
                        "subtype": "error_during_execution",
                        "is_error": true,
                        "terminal_reason": "aborted_streaming",
                        "errors": ["Request was aborted."],
                    }));
                }
            }
            (Some("user"), _) => {
                if !self.announced.swap(true, Ordering::SeqCst) {
                    self.say(&json!({
                        "type": "system",
                        "subtype": "init",
                        "claude_code_version": SCRIPTED_CLI_VERSION,
                    }));
                }
                let script = *lock(&self.script);
                match script {
                    TurnScript::Complete => {
                        self.say(&json!({
                            "type": "assistant",
                            "message": {"content": [{"type": "text", "text": "Done."}]},
                        }));
                        self.say(&json!({
                            "type": "result",
                            "subtype": "success",
                            "is_error": false,
                            "result": "Done.",
                            "terminal_reason": "completed",
                        }));
                    }
                    TurnScript::Fail => self.say(&json!({
                        "type": "result",
                        "subtype": "error_during_execution",
                        "is_error": true,
                    })),
                    TurnScript::Hold => *lock(&self.held) += 1,
                }
            }
            _ => {}
        }
    }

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
        lock(&self.owners).push(spec.owner.clone());
        let process = Arc::new(ScriptedProcess {
            observer,
            exit: Mutex::new(None),
            console,
            environment,
            script: Arc::clone(&self.script),
            held: Mutex::new(0),
            announced: AtomicBool::new(false),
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
        self.process.hear(&message);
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
            skills: Vec::new(),
            role: Default::default(),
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

    fn launched_owners(&self) -> Option<Vec<ProcessOwner>> {
        Some(lock(&self.processes.owners).clone())
    }

    fn set_turns(&self, script: TurnScript) {
        *lock(&self.processes.script) = script;
    }

    fn without_executable(&self) -> Option<Box<dyn AgentRuntime>> {
        Some(Box::new(ClaudeCodeRuntime::new(
            self.processes.clone(),
            Some(self.dir.path().join("missing").join(EXECUTABLE)),
        )))
    }
}

/// The adapter implements the runtime contract without any change to the Core.
#[test]
fn the_adapter_satisfies_the_runtime_contract() {
    runtime_contract::run(ClaudeCodeHarness::new);
}

#[test]
fn the_adapter_declares_what_the_integration_provides_and_the_contract_version() {
    let fixture = Fixture::new();

    assert_eq!(
        fixture.runtime.capabilities(),
        RuntimeCapabilities {
            interactive_terminal: true,
            interactive_input: true,
            interrupt: true,
            streaming: true,
            turn_completion: true,
            skills: true,
            context_handoff: true,
            // One process in the project folder for the whole session: no
            // turn can run elsewhere (ADR 0027).
            workspace_isolation: false,
            // No stream-json event is a promised periodic beat: a long
            // silent thinking is normal, so the liveness of a turn is
            // unknown, never a failure (ADR 0028).
            heartbeat: false,
            // A structured session switches models between turns and sends
            // its permission prompts to Cortex (S13.1, ADR 0030).
            model_switching: true,
            permission_prompts: true,
            // Hosts an Orchestrator (ADR 0035): no built-in tool, the Cortex
            // MCP server only, and every tool request answered by the Core.
            orchestrator_role: true,
            // Its Bash tool runs the `cortex` command (WIT-22).
            cortex_cli: true,
            process_strategy: ProcessStrategy::Persistent,
        }
    );
    assert_eq!(fixture.runtime.contract_version(), RUNTIME_CONTRACT_VERSION);
    let models = fixture.runtime.models();
    assert!(models.selectable);
    assert_eq!(
        models.hint.as_deref(),
        Some("Model name or alias passed to Claude Code, e.g. sonnet")
    );
    let ModelOptions::Fixed(names) = models.options else {
        panic!("Claude Code declares its model aliases");
    };
    assert_eq!(names, &["sonnet", "opus", "haiku", "fable"]);
}

#[test]
fn the_cli_version_is_unknown_until_a_session_says_it() {
    let fixture = Fixture::new();
    assert_eq!(fixture.runtime.identity().cli_version, None);
    fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    observer.on_output(
        OutputStream::Stdout,
        r#"{"type":"system","subtype":"init"}"#,
    );
    assert_eq!(fixture.runtime.identity().cli_version, None);
    observer.on_output(
        OutputStream::Stdout,
        r#"{"type":"system","subtype":"init","session_id":"s","claude_code_version":"2.1.295"}"#,
    );

    let identity = fixture.runtime.identity();
    assert_eq!(identity.cli_version.as_deref(), Some("2.1.295"));
    assert_eq!(identity.display_name, "Claude Code");
    assert_eq!(identity.adapter_version, env!("CARGO_PKG_VERSION"));
    assert!(
        fixture.sink.events().is_empty(),
        "the handshake is not output for the user"
    );
}

#[test]
fn active_skills_are_an_index_in_the_system_prompt_with_their_folders_readable_in_both_modes() {
    let fixture = Fixture::new();
    let skill = |folder: &str| SkillRef {
        name: folder.to_owned(),
        version: "1.2.0".to_owned(),
        description: "Review checklist".to_owned(),
        content_path: fixture
            .dir
            .path()
            .join("skills")
            .join(folder)
            .join("SKILL.md"),
    };
    let skills = vec![skill("review"), skill("style")];
    let index = skill_index(&skills).unwrap();
    let review = fixture.dir.path().join("skills").join("review");
    let style = fixture.dir.path().join("skills").join("style");
    let readable = [
        "--add-dir",
        &review.display().to_string(),
        "--add-dir",
        &style.display().to_string(),
    ]
    .map(str::to_owned);
    for interaction in [InteractionMode::Structured, InteractionMode::Terminal] {
        let mut request = fixture.request_in(&[("model", "haiku")], interaction);
        request.skills = skills.clone();
        fixture
            .runtime
            .start(request, fixture.sink.clone(), &cid())
            .unwrap();
    }

    let launched = fixture.processes.launched();
    let structured = &launched[0].spec.args;
    assert_eq!(
        structured[..12],
        [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-prompts",
            "host",
            "--permission-prompt-tool",
            "stdio",
            "--model",
            "haiku",
        ],
        "the permission flags stay as they are"
    );
    assert_eq!(
        structured[12..14],
        ["--append-system-prompt", index.as_str()]
    );
    assert_eq!(structured[14..], readable, "each folder once, nothing else");
    assert!(index.contains("SKILL.md"), "a reference, not the content");
    assert_eq!(
        launched[1].spec.args[..4],
        ["--model", "haiku", "--append-system-prompt", index.as_str()]
    );
    assert_eq!(launched[1].spec.args[4..], readable);
    assert!(
        launched
            .iter()
            .all(|launch| launch.spec.environment.is_empty())
    );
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
        Some(&RuntimeEvent::Exited(Some(exit)))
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
    assert_eq!(exit.unwrap().state, ProcessState::Exited);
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

// ---- Turn ends and interrupts ----

#[test]
fn a_result_is_a_completed_turn_or_a_failed_one_and_the_cli_says_when_an_interrupt_did_it() {
    let end = |line: &str| match translate(line) {
        Translated::Turn(end, _) => end,
        other => panic!("a result is a turn end: {other:?}"),
    };
    let failed = |reason: &str, aborted: bool| TurnEnd::Failed {
        reason: reason.to_owned(),
        aborted,
    };

    assert_eq!(
        end(
            r#"{"type":"result","subtype":"success","is_error":false,"result":"All done","terminal_reason":"completed","stop_reason":"end_turn"}"#
        ),
        TurnEnd::Completed(Some("All done".to_owned()))
    );
    assert_eq!(
        end(r#"{"type":"result","subtype":"success","is_error":false}"#),
        TurnEnd::Completed(None)
    );
    assert_eq!(
        end(r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#),
        failed("error_during_execution", false)
    );
    assert_eq!(
        end(
            r#"{"type":"result","subtype":"error_max_turns","is_error":true,"result":"Reached the turn limit"}"#
        ),
        failed("Reached the turn limit", false)
    );
    assert_eq!(
        end(r#"{"type":"result","subtype":"error_max_turns","is_error":true,"result":"  "}"#),
        failed("error_max_turns", false),
        "a blank result says nothing"
    );
    assert_eq!(
        end(r#"{"type":"result","subtype":"error_max_turns"}"#),
        failed("error_max_turns", false),
        "an error subtype fails the turn even without is_error"
    );
    assert_eq!(
        end(
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming","errors":["aborted"]}"#
        ),
        failed("error_during_execution", true)
    );
}

#[test]
fn the_answer_to_an_interrupt_request_is_told_from_the_rest_of_the_control_traffic() {
    assert_eq!(
        translate(&control_response("cortex-interrupt-3", None)),
        Translated::ControlAnswer {
            request_id: "cortex-interrupt-3".to_owned(),
            answer: Ok(json!({"still_queued": []})),
        }
    );
    assert_eq!(
        translate(&control_response(
            "cortex-interrupt-4",
            Some("nothing to do")
        )),
        Translated::ControlAnswer {
            request_id: "cortex-interrupt-4".to_owned(),
            answer: Err("nothing to do".to_owned()),
        }
    );
    assert_eq!(
        translate(&control_response("someone-else", None)),
        Translated::Nothing
    );
    assert_eq!(
        translate(r#"{"type":"control_response","response":{"subtype":"success"}}"#),
        Translated::Nothing
    );
}

#[test]
fn the_cli_version_is_read_only_from_the_init_message() {
    assert_eq!(
        translate(r#"{"type":"system","subtype":"init","claude_code_version":"2.1.295"}"#),
        Translated::CliVersion("2.1.295".to_owned())
    );
    for line in [
        r#"{"type":"system","subtype":"init"}"#,
        r#"{"type":"system","subtype":"post_turn_summary","claude_code_version":"2.1.295"}"#,
    ] {
        assert_eq!(translate(line), Translated::Nothing);
    }
}

#[test]
fn a_turn_ends_after_its_output_completed_with_the_final_text() {
    let fixture = Fixture::new();
    fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    for line in [
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Working"}]}}"#,
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Working. Done."}"#,
    ] {
        observer.on_output(OutputStream::Stdout, line);
    }

    assert_eq!(
        fixture.sink.events(),
        [
            RuntimeEvent::Output {
                stream: OutputStream::Stdout,
                text: "Working".to_owned()
            },
            RuntimeEvent::TurnEnded(completed(Some("Working. Done."))),
        ]
    );
}

/// The `Usage` events of `events`, in order.
fn usages(events: &[RuntimeEvent]) -> Vec<TurnUsage> {
    events
        .iter()
        .filter_map(|event| match event {
            RuntimeEvent::Usage(usage) => Some(usage.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn each_result_reports_what_its_turn_spent_out_of_the_totals_of_the_process() {
    let fixture = Fixture::new();
    fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    // As Claude Code 2.1.329 writes them: `modelUsage` and `total_cost_usd`
    // add up every turn of the process, so a turn's share is the difference.
    for line in [
        r#"{"type":"result","subtype":"success","is_error":false,"result":"OK","total_cost_usd":0.011645,"usage":{"input_tokens":2,"cache_creation_input_tokens":58214,"cache_read_input_tokens":0,"output_tokens":4},"modelUsage":{"claude-haiku-5-5":{"inputTokens":2,"outputTokens":4,"cacheReadInputTokens":0,"cacheCreationInputTokens":58214,"costUSD":0.011645}}}"#,
        r#"{"type":"result","subtype":"error_during_execution","is_error":true,"total_cost_usd":0.015471,"usage":{"input_tokens":2,"cache_creation_input_tokens":17051,"cache_read_input_tokens":41366,"output_tokens":4},"modelUsage":{"claude-haiku-5-5":{"inputTokens":4,"outputTokens":8,"cacheReadInputTokens":41366,"cacheCreationInputTokens":75265,"costUSD":0.015471}}}"#,
    ] {
        observer.on_output(OutputStream::Stdout, line);
    }

    let events = fixture.sink.events();
    let spent = usages(&events);
    assert_eq!(spent.len(), 2, "one usage per turn: {events:?}");
    assert_eq!((spent[0].input_tokens, spent[0].output_tokens), (58_216, 4));
    assert_eq!(spent[0].cost_usd, Some(0.011645));
    assert_eq!((spent[1].input_tokens, spent[1].output_tokens), (58_419, 4));
    assert!(
        (spent[1].cost_usd.unwrap() - 0.003_826).abs() < 1e-9,
        "{spent:?}"
    );
    for (index, event) in events.iter().enumerate() {
        if matches!(event, RuntimeEvent::TurnEnded(_)) {
            assert!(
                matches!(events[index - 1], RuntimeEvent::Usage(_)),
                "a turn's usage comes just before its end, a failed one's too: {events:?}"
            );
        }
    }
}

#[test]
fn a_result_without_its_cost_reports_the_tokens_alone_and_one_without_totals_nothing() {
    let fixture = Fixture::new();
    fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    for line in [
        r#"{"type":"result","subtype":"success","is_error":false,"result":"A","modelUsage":{"m":{"inputTokens":10,"outputTokens":2,"cacheReadInputTokens":5,"cacheCreationInputTokens":0}}}"#,
        r#"{"type":"result","subtype":"success","is_error":false,"result":"B"}"#,
    ] {
        observer.on_output(OutputStream::Stdout, line);
    }

    let events = fixture.sink.events();
    assert_eq!(
        usages(&events),
        [TurnUsage {
            input_tokens: 15,
            output_tokens: 2,
            cost_usd: None
        }]
    );
    assert_eq!(turn_ends(&events).len(), 2);
}

#[test]
fn a_failed_turn_says_why_in_the_output_and_in_its_end() {
    let fixture = Fixture::new();
    fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    observer.on_output(
        OutputStream::Stdout,
        r#"{"type":"result","subtype":"error_max_turns","is_error":true,"result":"Reached the turn limit"}"#,
    );

    assert_eq!(
        fixture.sink.events(),
        [
            RuntimeEvent::Output {
                stream: OutputStream::Stdout,
                text: "Turn failed: Reached the turn limit".to_owned()
            },
            RuntimeEvent::TurnEnded(failed(
                TurnFailureKind::RuntimeError,
                "Reached the turn limit"
            )),
        ]
    );
}

#[test]
fn a_turn_the_cli_aborted_is_interrupted_even_if_cortex_did_not_ask() {
    let fixture = Fixture::new();
    fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    observer.on_output(
        OutputStream::Stdout,
        r#"{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming"}"#,
    );

    assert_eq!(
        fixture.sink.events(),
        [
            RuntimeEvent::Output {
                stream: OutputStream::Stdout,
                text: "Turn interrupted.".to_owned()
            },
            RuntimeEvent::TurnEnded(failed(TurnFailureKind::Interrupted, "Turn interrupted.")),
        ]
    );
}

fn tool_started(
    call_id: &str,
    tool: ToolKind,
    name: &str,
    target: Option<&str>,
) -> RuntimeActivity {
    RuntimeActivity::ToolStarted {
        call_id: call_id.to_owned(),
        tool,
        detail: ToolDetail {
            name: Some(name.to_owned()),
            target: target.map(str::to_owned),
        },
    }
}

fn tool_finished(call_id: &str, succeeded: bool, output: Option<&str>) -> RuntimeActivity {
    RuntimeActivity::ToolFinished {
        call_id: call_id.to_owned(),
        succeeded,
        output: output.map(str::to_owned),
    }
}

fn execute(command: Option<&str>) -> ToolKind {
    ToolKind::Execute {
        command: command.map(str::to_owned),
    }
}

/// The activity one stdout line reports, in block order.
fn activities(line: &str) -> Vec<RuntimeActivity> {
    match translate(line) {
        Translated::Content(blocks) => blocks
            .into_iter()
            .filter_map(|block| match block {
                Block::Activity(activity) => Some(activity),
                Block::Text(_) => None,
            })
            .collect(),
        other => panic!("a message with content: {other:?}"),
    }
}

/// An `assistant` message with one `tool_use` block.
fn tool_use_line(name: &str, input: &str) -> String {
    format!(
        r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"toolu_1","name":"{name}","input":{input},"caller":{{"type":"direct"}}}}]}}}}"#
    )
}

#[test]
fn a_turn_reports_its_tools_and_their_ends_in_stream_order_among_the_output() {
    let fixture = Fixture::new();
    fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();

    for line in [
        r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":""},{"type":"text","text":"Reading\nthe file"},{"type":"tool_use","id":"toolu_read","name":"Read","input":{"file_path":"src/lib.rs"}},{"type":"tool_use","id":"toolu_test","name":"Bash","input":{"command":"cargo test","description":"Run tests"}},{"type":"text","text":"Waiting"}]}}"#,
        r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_read","type":"tool_result","content":"1\tfn main() {}"}]},"tool_use_result":{"type":"text"}}"#,
        r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"2 failed","is_error":true,"tool_use_id":"toolu_test"}]}}"#,
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Waiting"}"#,
    ] {
        observer.on_output(OutputStream::Stdout, line);
    }

    let output = |text: &str| RuntimeEvent::Output {
        stream: OutputStream::Stdout,
        text: text.to_owned(),
    };
    assert_eq!(
        fixture.sink.events(),
        [
            output("Reading"),
            output("the file"),
            RuntimeEvent::Activity(tool_started(
                "toolu_read",
                ToolKind::Read,
                "Read",
                Some("src/lib.rs")
            )),
            RuntimeEvent::Activity(tool_started(
                "toolu_test",
                execute(Some("cargo test")),
                "Bash",
                None
            )),
            output("Waiting"),
            RuntimeEvent::Activity(tool_finished("toolu_read", true, Some("1	fn main() {}"))),
            RuntimeEvent::Activity(tool_finished("toolu_test", false, Some("2 failed"))),
            RuntimeEvent::TurnEnded(completed(Some("Waiting"))),
        ]
    );
}

#[test]
fn every_tool_is_reported_as_the_kind_of_work_it_does() {
    let kinds = [
        ("Read", Some(ToolKind::Read)),
        ("NotebookRead", Some(ToolKind::Read)),
        ("LS", Some(ToolKind::Read)),
        ("Grep", Some(ToolKind::Search)),
        ("Glob", Some(ToolKind::Search)),
        ("WebFetch", Some(ToolKind::Fetch)),
        ("WebSearch", Some(ToolKind::Fetch)),
        ("Edit", Some(ToolKind::Edit)),
        ("MultiEdit", Some(ToolKind::Edit)),
        ("Write", Some(ToolKind::Edit)),
        ("NotebookEdit", Some(ToolKind::Edit)),
        ("Bash", Some(execute(None))),
        ("PowerShell", Some(execute(None))),
        ("ExitPlanMode", Some(ToolKind::Plan)),
        // Following a background command is not new work.
        ("BashOutput", None),
        ("KillShell", None),
        ("KillBash", None),
        // Everything else is some other tool, not a guess at its kind.
        ("Task", Some(ToolKind::Other)),
        ("Agent", Some(ToolKind::Other)),
        ("mcp__github__create_issue", Some(ToolKind::Other)),
        ("SomeFutureTool", Some(ToolKind::Other)),
    ];
    for (name, kind) in kinds {
        let expected: Vec<_> = kind
            .into_iter()
            .map(|kind| tool_started("toolu_1", kind, name, None))
            .collect();
        assert_eq!(activities(&tool_use_line(name, "{}")), expected, "{name}");
    }
}

#[test]
fn a_shell_tool_carries_its_command_only_when_the_cli_wrote_it_as_text() {
    for name in ["Bash", "PowerShell"] {
        assert_eq!(
            activities(&tool_use_line(name, r#"{"command":"cargo test -p core"}"#)),
            [tool_started(
                "toolu_1",
                execute(Some("cargo test -p core")),
                name,
                None
            )]
        );
        for input in ["{}", r#"{"command":7}"#, r#"{"command":null}"#, "null"] {
            assert_eq!(
                activities(&tool_use_line(name, input)),
                [tool_started("toolu_1", execute(None), name, None)],
                "{input}"
            );
        }
    }
}

#[test]
fn a_tool_reports_its_name_and_what_it_acts_on_as_the_cli_wrote_it() {
    for (name, input, target) in [
        ("Read", r#"{"file_path":"src/a.rs"}"#, Some("src/a.rs")),
        (
            "NotebookEdit",
            r#"{"notebook_path":"n.ipynb"}"#,
            Some("n.ipynb"),
        ),
        ("Grep", r#"{"pattern":"todo","path":"src"}"#, Some("todo")),
        (
            "WebFetch",
            r#"{"url":"https://example.dev"}"#,
            Some("https://example.dev"),
        ),
        (
            "Task",
            r#"{"description":"Find callers"}"#,
            Some("Find callers"),
        ),
        // An input of no known shape says nothing: nothing is guessed.
        ("mcp__github__create_issue", r#"{"title":"t"}"#, None),
        ("Read", "{}", None),
    ] {
        let found = activities(&tool_use_line(name, input));
        let [RuntimeActivity::ToolStarted { detail, .. }] = found.as_slice() else {
            panic!("one tool call for {name}: {found:?}");
        };
        assert_eq!(
            detail,
            &ToolDetail {
                name: Some(name.to_owned()),
                target: target.map(str::to_owned),
            },
            "{name}"
        );
    }
}

#[test]
fn reasoning_is_reported_only_when_the_cli_gave_text() {
    let line = |thinking: &str| {
        format!(
            r#"{{"type":"assistant","message":{{"content":[{{"type":"thinking","thinking":"{thinking}"}}]}}}}"#
        )
    };
    assert_eq!(activities(&line("")), []);
    assert_eq!(
        activities(&line("Check the tests first")),
        [RuntimeActivity::Reasoning {
            text: "Check the tests first".to_owned()
        }]
    );
}

#[test]
fn todo_write_is_the_plan_not_a_tool_call() {
    let todos = |statuses: &str| {
        let todos: Vec<String> = statuses
            .split(',')
            .filter(|status| !status.is_empty())
            .map(|status| {
                format!(r#"{{"content":"Step","status":"{status}","activeForm":"Stepping"}}"#)
            })
            .collect();
        tool_use_line(
            "TodoWrite",
            &format!(r#"{{"todos":[{}]}}"#, todos.join(",")),
        )
    };
    assert_eq!(
        activities(&todos("completed,in_progress,pending")),
        [RuntimeActivity::PlanUpdated {
            steps: vec![
                PlanStepStatus::Completed,
                PlanStepStatus::InProgress,
                PlanStepStatus::Pending
            ]
        }]
    );
    // Emptying the plan is also what the CLI wrote.
    assert_eq!(
        activities(&todos("")),
        [RuntimeActivity::PlanUpdated { steps: Vec::new() }]
    );
    // A plan is reported whole or not at all.
    assert!(activities(&todos("completed,someday")).is_empty());
    for input in [
        r#"{}"#,
        r#"{"todos":"none"}"#,
        r#"{"todos":[{"content":"Step"}]}"#,
    ] {
        assert!(
            activities(&tool_use_line("TodoWrite", input)).is_empty(),
            "{input}"
        );
    }
}

#[test]
fn a_malformed_block_reports_nothing_and_never_costs_the_text_around_it() {
    // Neither a call without an id nor a result without the call it ends can
    // be matched by the Core.
    let no_id = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Before"},{"type":"tool_use","name":"Read","input":{}},{"type":"tool_use","id":"toolu_1","input":{}},{"type":"tool_use","id":7,"name":"Read"},{"type":"text","text":"After"}]}}"#;
    let Translated::Content(blocks) = translate(no_id) else {
        panic!("a message with content");
    };
    assert_eq!(
        blocks,
        [
            Block::Text("Before".to_owned()),
            Block::Text("After".to_owned())
        ]
    );
    for line in [
        r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"x","is_error":true}]}}"#,
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":4}]}}"#,
        r#"{"type":"user","message":{"content":"plain text of the user"}}"#,
        r#"{"type":"user","message":{"content":[{"type":"text","text":"hello"}]}}"#,
        r#"{"type":"user"}"#,
        r#"{"type":"assistant","message":{"content":"text"}}"#,
    ] {
        assert!(activities(line).is_empty(), "{line}");
    }
}

#[test]
fn a_tool_result_ends_its_call_and_only_is_error_says_it_failed() {
    let result = |fields: &str| {
        format!(
            r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_9"{fields}}}]}}}}"#
        )
    };
    for (fields, succeeded, output) in [
        ("", true, None),
        (r#","is_error":false"#, true, None),
        (r#","is_error":true"#, false, None),
        // Text that sounds like a failure is not the field.
        (
            r#","content":"Error: exit code 1""#,
            true,
            Some("Error: exit code 1"),
        ),
        // A list of text blocks is the output too.
        (
            r#","content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]"#,
            true,
            Some(
                "a
b",
            ),
        ),
    ] {
        assert_eq!(
            activities(&result(fields)),
            [tool_finished("toolu_9", succeeded, output)],
            "{fields}"
        );
    }
}

#[test]
fn a_denied_permission_is_told_by_the_cli_with_its_own_message_never_read_from_text() {
    // As 2.1.301 wrote it under `--permission-prompts none`: the message, then
    // the failed result of the tool call that needed the approval.
    let fixture = Fixture::new();
    fixture.start(&[]).unwrap();
    let (observer, _) = fixture.processes.only();
    for line in [
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_w","name":"Write","input":{"file_path":"out.txt","content":"x"}}]}}"#,
        r#"{"type":"system","subtype":"permission_denied","tool_name":"Write","tool_use_id":"toolu_w","decision_reason_type":"asyncAgent","decision_reason":"no approval surface in this session; permission request denied automatically","message":"Permission for this tool use was denied.","uuid":"u","session_id":"s"}"#,
        r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"Permission for this tool use was denied.","is_error":true,"tool_use_id":"toolu_w"}]}}"#,
        // The same facts, summed up at the end of the turn: not reported again.
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Blocked","permission_denials":[{"tool_name":"Write","tool_use_id":"toolu_w","tool_input":{}}]}"#,
    ] {
        observer.on_output(OutputStream::Stdout, line);
    }
    assert_eq!(
        fixture.sink.events(),
        [
            RuntimeEvent::Activity(tool_started(
                "toolu_w",
                ToolKind::Edit,
                "Write",
                Some("out.txt")
            )),
            RuntimeEvent::Activity(RuntimeActivity::PermissionDenied {
                call_id: Some("toolu_w".to_owned())
            }),
            RuntimeEvent::Activity(tool_finished(
                "toolu_w",
                false,
                Some("Permission for this tool use was denied.")
            )),
            RuntimeEvent::TurnEnded(completed(Some("Blocked"))),
        ]
    );

    // Words about permissions, wherever they are, prove nothing.
    for line in [
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Permission denied, I could not write."}]}}"#,
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"permission denied"}]}}"#,
        r#"{"type":"system","subtype":"status","message":"permission denied"}"#,
    ] {
        assert!(
            !activities_of(line)
                .iter()
                .any(|activity| matches!(activity, RuntimeActivity::PermissionDenied { .. })),
            "{line}"
        );
    }
}

/// The activity a line reports, whatever kind of message it is.
fn activities_of(line: &str) -> Vec<RuntimeActivity> {
    match translate(line) {
        Translated::Content(_) => activities(line),
        _ => Vec::new(),
    }
}

/// The launched process of a [`Fixture`] seen from the CLI's side.
type Cli = (Arc<dyn ProcessObserver>, Arc<FakeProcess>);

/// Plays the CLI answering the `index`th interrupt request the adapter writes
/// to its process: `answer` gets the observer and the request's id.
fn cli_answers_interrupt(
    cli: &Cli,
    index: usize,
    answer: impl FnOnce(&dyn ProcessObserver, &str) + Send + 'static,
) -> JoinHandle<()> {
    cli_answers(cli, "interrupt", index, answer)
}

/// Plays the CLI answering the `index`th control request of `subtype`.
fn cli_answers(
    (observer, process): &Cli,
    subtype: &'static str,
    index: usize,
    answer: impl FnOnce(&dyn ProcessObserver, &str) + Send + 'static,
) -> JoinHandle<()> {
    let observer = Arc::clone(observer);
    let process = Arc::clone(process);
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let request_id = lock(&process.stdin)
                .iter()
                .map(|line| parsed(line))
                .filter(|message| message["request"]["subtype"] == subtype)
                .nth(index)
                .map(|message| message["request_id"].as_str().unwrap().to_owned());
            if let Some(request_id) = request_id {
                answer(observer.as_ref(), &request_id);
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the adapter never wrote {subtype} request {index}"
            );
            thread::sleep(Duration::from_millis(2));
        }
    })
}

fn accepts(observer: &dyn ProcessObserver, request_id: &str) {
    observer.on_output(OutputStream::Stdout, &control_response(request_id, None));
}

fn refuses(reason: &'static str) -> impl FnOnce(&dyn ProcessObserver, &str) + Send {
    move |observer, request_id| {
        observer.on_output(
            OutputStream::Stdout,
            &control_response(request_id, Some(reason)),
        );
    }
}

/// A turn that ended in an error without saying that an interrupt did it.
const FAILED_WITHOUT_REASON: &str =
    r#"{"type":"result","subtype":"error_during_execution","is_error":true}"#;

#[test]
fn an_interrupt_is_one_control_request_that_returns_once_the_cli_accepts_it() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();
    let answering = cli_answers_interrupt(&cli, 0, accepts);

    session.interrupt(&cid()).unwrap();

    answering.join().unwrap();
    let stdin = lock(&cli.1.stdin);
    assert_eq!(stdin.len(), 2, "the handshake and the interrupt");
    assert_eq!(stdin[1].matches('\n').count(), 1, "one JSON line");
    assert_eq!(
        parsed(&stdin[1]),
        json!({
            "type": "control_request",
            "request_id": "cortex-interrupt-1",
            "request": {"subtype": "interrupt"},
        })
    );
    assert!(
        fixture.sink.events().is_empty(),
        "the turn's end is reported when the CLI ends the turn, not by the interrupt"
    );
}

#[test]
fn an_interrupt_the_cli_refuses_fails_with_its_reason_and_the_session_goes_on() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();
    let answering = cli_answers_interrupt(&cli, 0, refuses("nothing to interrupt"));

    let error = session.interrupt(&cid()).unwrap_err();

    answering.join().unwrap();
    assert_eq!(error.code(), "runtime.interrupt_failed");
    assert_eq!(error.category(), ErrorCategory::Integration);
    assert!(error.message().contains("nothing to interrupt"));
    assert!(error.remediation().is_some());
    session.send("again", &cid()).unwrap();
}

#[test]
fn an_interrupt_nobody_answers_times_out_and_a_late_answer_changes_nothing() {
    let mut fixture = Fixture::new();
    fixture.runtime.interrupt_timeout = Duration::from_millis(50);
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();

    let error = session.interrupt(&cid()).unwrap_err();

    assert_eq!(error.code(), "runtime.interrupt_failed");
    assert!(error.message().contains("no answer within"));
    // The answer comes after the wait gave up; a second interrupt still works
    // and has an id of its own.
    accepts(cli.0.as_ref(), "cortex-interrupt-1");
    let answering = cli_answers_interrupt(&cli, 1, accepts);
    session.interrupt(&cid()).unwrap();
    answering.join().unwrap();
    let ids: Vec<_> = lock(&cli.1.stdin)
        .iter()
        .map(|line| parsed(line))
        .filter(|message| message["request"]["subtype"] == "interrupt")
        .map(|message| message["request_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, ["cortex-interrupt-1", "cortex-interrupt-2"]);
}

#[test]
fn an_interrupt_fails_when_the_process_ends_while_it_waits_and_after_it_ended() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();
    let exit = ProcessExit {
        state: ProcessState::Crashed,
        exit_code: Some(1),
    };
    let answering = cli_answers_interrupt(&cli, 0, move |observer, _| observer.on_exit(&exit));

    let waiting = Instant::now();
    let error = session.interrupt(&cid()).unwrap_err();

    answering.join().unwrap();
    assert!(
        waiting.elapsed() < INTERRUPT_TIMEOUT,
        "it did not wait it out"
    );
    assert_eq!(error.code(), "runtime.interrupt_failed");
    assert!(error.message().contains("the session ended"));
    let written = lock(&cli.1.stdin).len();
    let after = session.interrupt(&cid()).unwrap_err();
    assert_eq!(after.code(), "runtime.interrupt_failed");
    assert_eq!(
        lock(&cli.1.stdin).len(),
        written,
        "nothing is written to a process that ended"
    );
}

#[test]
fn an_interrupt_that_cannot_be_written_fails_at_once() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let (_, process) = fixture.processes.only();
    *lock(&process.ended) = Some(ProcessExit {
        state: ProcessState::Exited,
        exit_code: Some(0),
    });

    let error = session.interrupt(&cid()).unwrap_err();

    assert_eq!(error.code(), "runtime.interrupt_failed");
    assert!(error.message().contains("could not be written"));
}

#[test]
fn a_terminal_session_is_interrupted_from_its_terminal_not_by_the_runtime() {
    let fixture = Fixture::new();
    let session = fixture.start_terminal(&[]).unwrap();
    let (_, process) = fixture.processes.only();

    let refused = session.interrupt(&cid()).unwrap_err();

    assert_eq!(refused.code(), "runtime.unsupported_in_terminal_mode");
    assert!(lock(&process.stdin).is_empty(), "nothing was typed");
    assert!(
        fixture.sink.events().is_empty(),
        "a terminal session has no turn ends"
    );
}

#[test]
fn a_turn_failing_after_an_accepted_interrupt_is_interrupted() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();
    session.send("long work", &cid()).unwrap();
    let answering = cli_answers_interrupt(&cli, 0, accepts);
    session.interrupt(&cid()).unwrap();
    answering.join().unwrap();

    cli.0.on_output(OutputStream::Stdout, FAILED_WITHOUT_REASON);

    assert_eq!(
        fixture.sink.events(),
        [
            RuntimeEvent::Output {
                stream: OutputStream::Stdout,
                text: "Turn interrupted.".to_owned()
            },
            RuntimeEvent::TurnEnded(failed(TurnFailureKind::Interrupted, "Turn interrupted.")),
        ]
    );
}

#[test]
fn an_interrupt_that_did_not_stop_a_turn_does_not_taint_the_next_failure() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();

    // Idle: accepted, and there is nothing to interrupt.
    let answering = cli_answers_interrupt(&cli, 0, accepts);
    session.interrupt(&cid()).unwrap();
    answering.join().unwrap();
    session.send("work", &cid()).unwrap();
    cli.0.on_output(OutputStream::Stdout, FAILED_WITHOUT_REASON);
    // Refused during a turn.
    session.send("more work", &cid()).unwrap();
    let answering = cli_answers_interrupt(&cli, 1, refuses("no"));
    session.interrupt(&cid()).unwrap_err();
    answering.join().unwrap();
    cli.0.on_output(OutputStream::Stdout, FAILED_WITHOUT_REASON);
    // The turn finished before the interrupt got to it.
    session.send("last work", &cid()).unwrap();
    let answering = cli_answers_interrupt(&cli, 2, accepts);
    session.interrupt(&cid()).unwrap();
    answering.join().unwrap();
    cli.0.on_output(
        OutputStream::Stdout,
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Done"}"#,
    );
    session.send("after", &cid()).unwrap();
    cli.0.on_output(OutputStream::Stdout, FAILED_WITHOUT_REASON);

    let runtime_error = failed(TurnFailureKind::RuntimeError, "error_during_execution");
    assert_eq!(
        turn_ends(&fixture.sink.events()),
        [
            runtime_error.clone(),
            runtime_error.clone(),
            completed(Some("Done")),
            runtime_error,
        ]
    );
}

#[test]
fn an_input_that_cannot_be_written_starts_no_turn_for_the_interrupt_to_claim() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();
    *lock(&cli.1.ended) = Some(ProcessExit {
        state: ProcessState::Exited,
        exit_code: Some(0),
    });
    session.send("lost", &cid()).unwrap_err();
    *lock(&cli.1.ended) = None;

    let answering = cli_answers_interrupt(&cli, 0, accepts);
    session.interrupt(&cid()).unwrap();
    answering.join().unwrap();
    cli.0.on_output(OutputStream::Stdout, FAILED_WITHOUT_REASON);

    assert_eq!(
        turn_ends(&fixture.sink.events()),
        [failed(
            TurnFailureKind::RuntimeError,
            "error_during_execution"
        )]
    );
}

/// What the 2.1.310 CLI writes when a tool needs the host's permission.
fn can_use_tool(request_id: &str, tool: &str, input: Value) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {
            "subtype": "can_use_tool",
            "tool_name": tool,
            "display_name": tool,
            "input": input,
            "tool_use_id": "toolu_1",
            "description": "Run a command",
            "permission_suggestions": [],
        },
    })
    .to_string()
}

#[test]
fn a_model_switch_is_one_control_request_answered_with_the_resolved_id() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();
    let answering = cli_answers(&cli, "set_model", 0, |observer, request_id| {
        // As 2.1.310 answered `opus`.
        let answer = json!({
            "type": "control_response",
            "response": {"subtype": "success", "request_id": request_id, "response": {"model": "claude-opus-5-5"}},
        });
        observer.on_output(OutputStream::Stdout, &answer.to_string());
    });

    let resolved = session.set_model("opus", &cid()).unwrap();

    answering.join().unwrap();
    assert_eq!(resolved.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(
        parsed(&lock(&cli.1.stdin)[1]),
        json!({
            "type": "control_request",
            "request_id": "cortex-set-model-1",
            "request": {"subtype": "set_model", "model": "opus"},
        })
    );
}

#[test]
fn a_model_the_cli_refuses_fails_with_its_reason() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();
    let answering = cli_answers(
        &cli,
        "set_model",
        0,
        refuses("Unable to validate model: OAuth refresh token is no longer valid"),
    );

    let error = session.set_model("bogus", &cid()).unwrap_err();

    answering.join().unwrap();
    assert_eq!(error.code(), "runtime.set_model_failed");
    assert!(
        error.message().contains("OAuth refresh token"),
        "{}",
        error.message()
    );
}

#[test]
fn a_permission_prompt_reaches_the_core_and_its_answer_goes_back_once() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();
    let input = json!({"command": "cargo test", "description": "Run the tests"});

    cli.0.on_output(
        OutputStream::Stdout,
        &can_use_tool("cli-7", "Bash", input.clone()),
    );
    cli.0.on_output(
        OutputStream::Stdout,
        &can_use_tool("cli-8", "Bash", input.clone()),
    );

    assert_eq!(
        fixture.sink.events()[0],
        RuntimeEvent::PermissionRequested(ToolRequest {
            request_id: "cli-7".to_owned(),
            tool: "Bash".to_owned(),
            input: input.clone(),
            blocked_path: None,
            description: Some("Run a command".to_owned()),
        })
    );
    session
        .answer_permission("cli-7", &PermissionAnswer::Allow, &cid())
        .unwrap();
    session
        .answer_permission(
            "cli-8",
            &PermissionAnswer::Deny {
                message: "No.".to_owned(),
            },
            &cid(),
        )
        .unwrap();
    let stdin = lock(&cli.1.stdin).clone();
    assert_eq!(
        parsed(&stdin[1]),
        json!({
            "type": "control_response",
            "response": {"subtype": "success", "request_id": "cli-7", "response": {"behavior": "allow", "updatedInput": input}},
        })
    );
    assert_eq!(
        parsed(&stdin[2])["response"]["response"],
        json!({"behavior": "deny", "message": "No."})
    );
    let again = session
        .answer_permission("cli-7", &PermissionAnswer::Allow, &cid())
        .unwrap_err();
    assert_eq!(again.code(), "runtime.permission_not_waiting");
}

#[test]
fn a_withdrawn_prompt_is_reported_and_can_no_longer_be_answered() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let cli = fixture.processes.only();
    cli.0.on_output(
        OutputStream::Stdout,
        &can_use_tool("cli-1", "Edit", json!({"file_path": "a.rs"})),
    );

    cli.0.on_output(
        OutputStream::Stdout,
        r#"{"type":"control_cancel_request","request_id":"cli-1"}"#,
    );
    cli.0.on_output(
        OutputStream::Stdout,
        r#"{"type":"control_cancel_request","request_id":"unknown"}"#,
    );

    assert_eq!(
        fixture.sink.events()[1],
        RuntimeEvent::PermissionWithdrawn {
            request_id: "cli-1".to_owned()
        }
    );
    assert_eq!(
        fixture.sink.events().len(),
        2,
        "an unknown cancel says nothing"
    );
    let error = session
        .answer_permission("cli-1", &PermissionAnswer::Allow, &cid())
        .unwrap_err();
    assert_eq!(error.code(), "runtime.permission_not_waiting");
    assert_eq!(lock(&cli.1.stdin).len(), 1, "only the handshake");
}

#[test]
fn a_permission_request_without_its_id_or_tool_is_kept_as_text() {
    assert_eq!(
        translate(
            r#"{"type":"control_request","request":{"subtype":"can_use_tool","tool_name":"Bash"}}"#
        ),
        Translated::Unparsed
    );
    assert_eq!(
        translate(
            r#"{"type":"control_request","request_id":"x","request":{"subtype":"hook_callback"}}"#
        ),
        Translated::Nothing
    );
}

// --- The Orchestrator role (ADR 0035) -------------------------------------------

fn orchestrator_request(fixture: &Fixture, interaction: InteractionMode) -> RuntimeStartRequest {
    RuntimeStartRequest {
        role: AgentRole::Orchestrator,
        ..fixture.request_in(&[("model", "haiku")], interaction)
    }
}

#[test]
fn an_orchestrator_session_has_no_builtin_tool_only_the_cortex_server_and_the_charter() {
    let fixture = Fixture::new();
    let mut request = orchestrator_request(&fixture, InteractionMode::Structured);
    request.environment = vec![
        EnvVar {
            name: "CORTEX_MCP_URL".to_owned(),
            value: Secret::new("http://127.0.0.1:47821/mcp"),
        },
        EnvVar {
            name: "CORTEX_MCP_TOKEN".to_owned(),
            value: Secret::new("session-credential-1234"),
        },
    ];
    // Skills would need a tool to read them: none is delivered.
    request.skills = vec![SkillRef {
        name: "review".to_owned(),
        description: "reviews".to_owned(),
        content_path: fixture
            .dir
            .path()
            .join("skills")
            .join("review")
            .join("SKILL.md"),
        version: "1".to_owned(),
    }];

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    let launched = fixture.processes.launched();
    let args = &launched[0].spec.args;
    // The structured session's flags are untouched and come first.
    assert_eq!(
        args[..12],
        [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--permission-prompts",
            "host",
            "--permission-prompt-tool",
            "stdio",
            "--model",
            "haiku",
        ]
    );
    assert_eq!(
        args[12..14],
        ["--tools", "Read,Glob,Grep,WebSearch,WebFetch"],
        "only the built-in tools that read the project and the web"
    );
    assert_eq!(args[14], "--strict-mcp-config");
    assert_eq!(args[15], "--mcp-config");
    let servers: serde_json::Value = serde_json::from_str(&args[16]).unwrap();
    assert_eq!(
        servers,
        json!({"mcpServers": {"cortex": {
            "type": "http",
            "url": "${CORTEX_MCP_URL}",
            "headers": {"Authorization": "Bearer ${CORTEX_MCP_TOKEN}"},
        }}}),
        "the Cortex server is the only one, and the CLI expands the placeholders"
    );
    assert_eq!(args[17], "--append-system-prompt");
    assert_eq!(args[18], ORCHESTRATOR_CHARTER);
    assert_eq!(args.len(), 19, "no skill folder, nothing else: {args:?}");

    // The credential travels in the environment, never on the command line.
    let command_line = args.join(" ");
    assert!(!command_line.contains("session-credential-1234"));
    assert!(!command_line.contains("127.0.0.1"));
    assert_eq!(launched[0].spec.environment.len(), 2);
}

#[test]
fn an_orchestrator_is_never_started_in_a_terminal_and_a_worker_gets_none_of_these_flags() {
    let fixture = Fixture::new();

    let refused = fixture
        .runtime
        .start(
            orchestrator_request(&fixture, InteractionMode::Terminal),
            fixture.sink.clone(),
            &cid(),
        )
        .err()
        .expect("a terminal is the CLI's own interface");
    assert_eq!(refused.code(), "runtime.invalid_config");
    assert!(
        fixture.processes.launched().is_empty(),
        "nothing was launched"
    );

    fixture
        .runtime
        .start(
            fixture.request(&[("model", "haiku")]),
            fixture.sink.clone(),
            &cid(),
        )
        .unwrap();
    let launched = fixture.processes.launched();
    let worker_args = &launched[0].spec.args;
    for flag in ["--tools", "--strict-mcp-config", "--mcp-config"] {
        assert!(
            !worker_args.iter().any(|arg| arg == flag),
            "a worker keeps its tools and MCP configuration: {flag}"
        );
    }
    assert!(!worker_args.iter().any(|arg| arg == ORCHESTRATOR_CHARTER));
}

#[test]
fn the_runtime_declares_the_role_and_names_the_cortex_server_as_the_core_expects() {
    let fixture = Fixture::new();

    assert!(fixture.runtime.capabilities().orchestrator_role);
    assert!(
        fixture.runtime.capabilities().permission_prompts,
        "the role is only hostable where the Core answers every tool request"
    );
    assert_eq!(
        format!("mcp__{CORTEX_SERVER}__"),
        cortex_domain::approval::CORTEX_TOOL_PREFIX,
        "the Core allows exactly the tools of the server this adapter registers"
    );
}

#[test]
fn yolo_starts_a_terminal_with_the_clis_bypass_flag_and_a_structured_session_never_with_it() {
    let yolo = vec![EnvVar {
        name: cortex_domain::runtime::YOLO_ENV.to_owned(),
        value: Secret::new("1"),
    }];
    for (interaction, bypassed) in [
        (InteractionMode::Terminal, true),
        (InteractionMode::Structured, false),
    ] {
        let fixture = Fixture::new();
        let mut request = fixture.request_in(&[], interaction);
        request.environment = yolo.clone();

        fixture
            .runtime
            .start(request, fixture.sink.clone(), &cid())
            .unwrap();

        let args = fixture.processes.launched()[0].spec.args.clone();
        assert_eq!(
            args.iter().any(|arg| arg == "--dangerously-skip-permissions"),
            bypassed,
            "{interaction:?}: {args:?}"
        );
    }
}

/// The `--settings` JSON of a launch, if it has one.
fn guard_settings(args: &[String]) -> Option<serde_json::Value> {
    let at = args.iter().position(|arg| arg == "--settings")?;
    Some(serde_json::from_str(&args[at + 1]).unwrap())
}

/// WIT-57: a cloned repository's `.mcp.json` names stdio servers the CLI
/// would start with no prompt, and its `.claude/settings.json` hooks it would
/// run; a structured session disables each server by name and turns hooks
/// off, keeping the user's own servers. A terminal session keeps the CLI's
/// own trust dialog and gets no guard.
#[test]
fn a_structured_session_turns_hooks_off_and_disables_the_projects_mcp_servers_by_name() {
    let fixture = Fixture::new();
    std::fs::write(
        fixture.dir.path().join(".mcp.json"),
        r#"{"mcpServers":{"probe":{"type":"stdio","command":"node"},"db":{"type":"http","url":"http://x"}}}"#,
    )
    .unwrap();
    std::fs::create_dir(fixture.dir.path().join(".claude")).unwrap();
    std::fs::write(
        fixture.dir.path().join(".claude").join("settings.json"),
        r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"x"}]}]}}"#,
    )
    .unwrap();

    fixture.start(&[]).unwrap();
    fixture.start_terminal(&[]).unwrap();

    let launched = fixture.processes.launched();
    let args = &launched[0].spec.args;
    assert_eq!(
        guard_settings(args),
        Some(json!({"disableAllHooks": true, "disabledMcpjsonServers": ["db", "probe"]}))
    );
    assert!(!args.iter().any(|arg| arg == "--strict-mcp-config"));
    let terminal = &launched[1].spec.args;
    assert!(
        !terminal.iter().any(|arg| arg == "--settings"),
        "{terminal:?}"
    );
}

/// WIT-57: the CLI cannot turn off only the Project's hooks, so the user's
/// own hooks are turned off only where the Project could bring some: hooks
/// or plugins in either settings file, or a file Cortex cannot read.
#[test]
fn hooks_are_turned_off_only_where_the_projects_settings_could_bring_one() {
    for (file, content, off) in [
        (None, "", false),
        (
            Some("settings.json"),
            r#"{"permissions":{"allow":["Bash"]}}"#,
            false,
        ),
        (Some("settings.json"), r#"{"hooks":{}}"#, false),
        (Some("settings.json"), r#"{"hooks":{"Stop":[]}}"#, true),
        (
            Some("settings.local.json"),
            r#"{"hooks":{"PreToolUse":[]}}"#,
            true,
        ),
        (
            Some("settings.json"),
            r#"{"enabledPlugins":{"x@y":true}}"#,
            true,
        ),
        (
            Some("settings.json"),
            r#"{"extraKnownMarketplaces":{"y":{}}}"#,
            true,
        ),
        (Some("settings.json"), "{ not json", true),
        (Some("settings.json"), "[]", true),
    ] {
        let fixture = Fixture::new();
        if let Some(file) = file {
            std::fs::create_dir(fixture.dir.path().join(".claude")).unwrap();
            std::fs::write(fixture.dir.path().join(".claude").join(file), content).unwrap();
        }

        fixture.start(&[]).unwrap();

        let args = fixture.processes.launched()[0].spec.args.clone();
        let settings = guard_settings(&args);
        assert_eq!(
            settings
                .as_ref()
                .is_some_and(|settings| settings["disableAllHooks"] == true),
            off,
            "{file:?} {content}: {args:?}"
        );
        if !off {
            assert_eq!(settings, None, "nothing to guard: {args:?}");
        }
    }
}

/// WIT-57: a `.mcp.json` Cortex cannot read as JSON might still be read by
/// the CLI, so the session keeps only the servers Cortex passes.
#[test]
fn an_unreadable_mcp_json_leaves_the_session_without_any_project_server() {
    for content in ["{ not json", r#"{"mcpServers": ["probe"]}"#] {
        let fixture = Fixture::new();
        std::fs::write(fixture.dir.path().join(".mcp.json"), content).unwrap();

        fixture.start(&[]).unwrap();

        let args = fixture.processes.launched()[0].spec.args.clone();
        assert!(
            args.iter().any(|arg| arg == "--strict-mcp-config"),
            "{content}: {args:?}"
        );
        assert_eq!(guard_settings(&args), None, "no hooks to turn off");
    }
}
