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

/// A conversation id as agy 1.5.12 writes it.
const CONVERSATION: &str = "101e9c2f-63c0-4ec8-abfa-d710860a967a";
const VERSION: &str = "1.5.12";

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("corr"))
}

/// The Process Manager as a double. Manual: the test drives each process by
/// hand, through its observer. Scripted: a process behaves like agy (the
/// version check answers, a turn answers once its stdin closes), for the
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

    /// The prompt of the message written to stdin.
    fn prompt(&self) -> String {
        let written = lock(&self.stdin).join("");
        let message: Value = serde_json::from_str(written.trim()).unwrap();
        message["message"]["content"].as_str().unwrap().to_owned()
    }

    fn run_turn_script(&self) {
        let Some(script) = self.script else {
            return;
        };
        let conversation = self
            .argument_after("--conversation")
            .unwrap_or(CONVERSATION)
            .to_owned();
        self.say(&init_of(&conversation));
        match script {
            TurnScript::Complete => {
                let answer = format!("echo: {}", self.prompt());
                self.say(&text(2, &answer, true));
                self.say(&result_of("SUCCESS", &answer, [1, 1, 0, 0]));
                self.end(ProcessState::Exited, 0);
            }
            TurnScript::Fail => {
                self.say(&result_of("ERROR", "the fake turn failed", [1, 1, 0, 0]));
                self.end(ProcessState::Crashed, 1);
            }
            TurnScript::Hold => {}
        }
    }
}

fn init_of(conversation: &str) -> Value {
    json!({"event": "init", "conversation_id": conversation, "init": {"model": "gemini-3.8-flash-low", "permission_mode": "request-review"}})
}

fn step(index: u64, state: &str, step_type: &str, fields: Value) -> Value {
    let mut update = json!({"conversation_id": CONVERSATION, "step_index": index, "state": state, "step_type": step_type});
    if let (Value::Object(update), Value::Object(fields)) = (&mut update, fields) {
        update.extend(fields);
    }
    json!({"event": "step_update", "step_update": update})
}

/// A fragment of the agent's answer in step `index`; `done` ends the step.
fn text(index: u64, delta: &str, done: bool) -> Value {
    step(
        index,
        if done { "DONE" } else { "ACTIVE" },
        "agent_response",
        json!({"text_delta": delta}),
    )
}

/// A `result` whose usage counts `[input, output, thinking, cache_read]`.
fn result_of(status: &str, response: &str, usage: [u64; 4]) -> Value {
    json!({"event": "result", "result": {
        "conversation_id": CONVERSATION, "status": status, "response": response, "num_turns": 1,
        "usage": {"input_tokens": usage[0], "output_tokens": usage[1], "thinking_tokens": usage[2], "cache_read_tokens": usage[3], "total_tokens": 0},
    }})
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
        let probe = spec.args.first().map(String::as_str) == Some("--version");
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
                process.stderr("agy: broken install");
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

fn usages(events: &[RuntimeEvent]) -> Vec<TurnUsage> {
    events
        .iter()
        .filter_map(|event| match event {
            RuntimeEvent::Usage(usage) => Some(usage.clone()),
            _ => None,
        })
        .collect()
}

struct Fixture {
    processes: Arc<FakeProcesses>,
    sink: Arc<RecordingSink>,
    runtime: AntigravityRuntime,
    /// Holds the fake executable and serves as the project directory.
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self::over(FakeProcesses::new(false))
    }

    fn over(processes: FakeProcesses) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("Antigravity ")
            .tempdir()
            .unwrap();
        let executable = dir.path().join(EXECUTABLE);
        fs::write(&executable, b"").unwrap();
        let processes = Arc::new(processes);
        let mut runtime = AntigravityRuntime::new(processes.clone(), Some(executable));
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
}

/// The arguments of a turn: stream-json both ways, `model_and_more`, the
/// rules, `conversation` and the empty `-p`.
fn turn_args(model: Option<&str>, conversation: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = [
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
    ]
    .map(str::to_owned)
    .to_vec();
    if let Some(model) = model {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    args.extend(["--settings".to_owned(), PERMISSION_SETTINGS.to_owned()]);
    if let Some(conversation) = conversation {
        args.extend(["--conversation".to_owned(), conversation.to_owned()]);
    }
    args.extend(["-p".to_owned(), String::new()]);
    args
}

#[test]
fn declares_a_per_turn_runtime_with_turns_interrupt_streaming_and_its_setup() {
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
    assert_eq!(identity.runtime_id.as_str(), "antigravity");
    assert_eq!(identity.display_name, "Antigravity");
    assert_eq!(identity.cli_version, None, "nothing ran yet");
    let ModelOptions::Listed(listing) = fixture.runtime.models().options else {
        panic!("agy lists its models");
    };
    assert_eq!(listing.args, ["models"]);
    let setup = fixture.runtime.setup().expect("agy.exe answers the checks");
    assert_eq!(
        setup.install,
        InstallMethod::VendorPowerShell {
            url: "https://antigravity.google/cli/install.ps1",
            environment: &[],
        }
    );
    assert_eq!(setup.version_args, ["--version"]);
    assert_eq!(setup.sign_in.args, ["models"]);
    assert!(setup.sign_in_required);
}

#[test]
fn a_session_is_ready_once_the_cli_tells_its_version_which_the_identity_keeps() {
    let fixture = Fixture::new();
    let session = fixture.start(&[]).unwrap();
    let probe = fixture.processes.last();

    assert_eq!(probe.spec.args, ["--version"]);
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
fn a_turn_sends_its_prompt_as_a_stream_json_message_and_the_next_one_resumes_the_conversation() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[("model", "gemini-3.8-flash-low")]);

    let first = fixture.turn(session.as_ref(), "say \"hi\"\nplease");
    assert_eq!(
        first.spec.args,
        turn_args(Some("gemini-3.8-flash-low"), None)
    );
    assert_eq!(first.spec.working_dir, fixture.dir.path());
    assert_eq!(first.prompt(), "say \"hi\"\nplease");
    assert!(first.stdin_closed.load(Ordering::SeqCst));
    first.say(&init_of(CONVERSATION));
    first.say(&result_of("SUCCESS", "hi", [1, 1, 0, 0]));
    first.end(ProcessState::Exited, 0);
    fixture.sink.wait_for_turn_ends(1);

    let second = fixture.turn(session.as_ref(), "again");
    assert_eq!(
        second.spec.args,
        turn_args(Some("gemini-3.8-flash-low"), Some(CONVERSATION))
    );
}

#[test]
fn every_turn_gets_the_rules_that_deny_writes_and_never_the_bypass() {
    let rules: Value = serde_json::from_str(PERMISSION_SETTINGS).unwrap();

    assert_eq!(
        rules,
        json!({"toolPermission": "request-review", "permissions": {"deny": ["write_file(*)"]}})
    );
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");
    assert_eq!(turn.argument_after("--settings"), Some(PERMISSION_SETTINGS));
    assert!(
        !turn.spec.args.iter().any(|arg| arg.contains("dangerously")),
        "{:?}",
        turn.spec.args
    );
}

#[test]
fn a_conversation_id_that_could_be_read_as_a_flag_is_never_passed() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let first = fixture.turn(session.as_ref(), "hello");
    first.say(&init_of("--dangerously-skip-permissions"));
    first.end(ProcessState::Exited, 0);
    fixture.sink.wait_for_turn_ends(1);

    let second = fixture.turn(session.as_ref(), "again");

    assert_eq!(second.spec.args, turn_args(None, None));
}

#[test]
fn the_answer_is_output_once_its_step_ends_and_the_result_ends_the_turn_with_its_usage() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.say(&init_of(CONVERSATION));
    turn.say(&step(0, "DONE", "user_input", json!({})));
    turn.say(&text(2, "Wor", false));
    turn.say(&text(2, "king.\nDone", false));
    turn.say(&text(2, "\n", true));
    turn.say(&result_of("SUCCESS", "Working.\nDone\n", [100, 5, 2, 10]));
    turn.end(ProcessState::Exited, 0);

    assert_eq!(
        fixture.sink.wait_for_turn_ends(1),
        [
            out("Working."),
            out("Done"),
            RuntimeEvent::Usage(TurnUsage {
                input_tokens: 110,
                output_tokens: 7,
                cost_usd: None,
            }),
            RuntimeEvent::TurnEnded(TurnOutcome::Completed {
                result: Some("Working.\nDone".to_owned())
            }),
        ]
    );
}

#[test]
fn the_usage_of_a_resumed_conversation_counts_only_what_the_new_turn_added() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);

    let first = fixture.turn(session.as_ref(), "hello");
    first.say(&init_of(CONVERSATION));
    first.say(&result_of("SUCCESS", "OK", [21_739, 1, 0, 0]));
    first.end(ProcessState::Exited, 0);
    fixture.sink.wait_for_turn_ends(1);
    // As agy 1.5.12 counts it: the whole conversation, the first turn included.
    let second = fixture.turn(session.as_ref(), "again");
    second.say(&init_of(CONVERSATION));
    second.say(&result_of("SUCCESS", "OK", [43_658, 2, 0, 0]));
    second.end(ProcessState::Exited, 0);
    // A conversation of its own starts over.
    fixture.sink.wait_for_turn_ends(2);
    let third = fixture.turn(session.as_ref(), "elsewhere");
    third.say(&init_of("1c0ffee0-0000-4000-8000-000000000000"));
    third.say(&result_of("SUCCESS", "OK", [500, 3, 0, 0]));
    third.end(ProcessState::Exited, 0);

    let usages = usages(&fixture.sink.wait_for_turn_ends(3));
    let counts: Vec<(u64, u64)> = usages
        .iter()
        .map(|usage| (usage.input_tokens, usage.output_tokens))
        .collect();
    assert_eq!(counts, [(21_739, 1), (21_919, 1), (500, 3)]);
    assert!(usages.iter().all(|usage| usage.cost_usd.is_none()));
}

#[test]
fn a_tool_step_is_reported_when_it_starts_and_when_it_ends() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");
    let command = json!({"tool_name": "run_command", "tool_info": {"name": "run_command", "parameters": {"CommandLine": "echo hi"}}});
    let write = json!({"tool_name": "write_file", "tool_info": {"name": "write_file", "parameters": {"Path": "C:\\p\\probe.txt"}}});

    turn.say(&step(3, "ACTIVE", "tool", command.clone()));
    turn.say(&step(3, "ERROR", "tool", command));
    turn.say(&step(4, "DONE", "tool", write));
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
                call_id: "step-3".to_owned(),
                tool: ToolKind::Execute {
                    command: Some("echo hi".to_owned())
                },
                detail: ToolDetail::default(),
            },
            RuntimeActivity::ToolFinished {
                call_id: "step-3".to_owned(),
                succeeded: false,
                output: None,
            },
            RuntimeActivity::ToolStarted {
                call_id: "step-4".to_owned(),
                tool: ToolKind::Edit,
                detail: ToolDetail {
                    name: None,
                    target: Some("C:\\p\\probe.txt".to_owned()),
                },
            },
            RuntimeActivity::ToolFinished {
                call_id: "step-4".to_owned(),
                succeeded: true,
                output: None,
            },
        ]
    );
}

#[test]
fn a_result_that_did_not_succeed_fails_the_turn_and_stderr_passes_without_colours() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.stderr("\u{1b}[31mError: authentication required\u{1b}[0m");
    turn.say(&result_of("ERROR", "", [0, 0, 0, 0]));
    turn.end(ProcessState::Crashed, 1);

    let events = fixture.sink.wait_for_turn_ends(1);
    assert_eq!(
        events.first(),
        Some(&RuntimeEvent::Output {
            stream: OutputStream::Stderr,
            text: "Error: authentication required".to_owned()
        })
    );
    assert_eq!(
        events.last(),
        Some(&RuntimeEvent::TurnEnded(TurnOutcome::Failed {
            cause: TurnFailure {
                kind: TurnFailureKind::RuntimeError,
                message:
                    "Antigravity ended the turn with status ERROR: Error: authentication required"
                        .to_owned()
            }
        }))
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
            orchestrator_request(&fixture, "agy-orchestrator-test"),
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
        .join("agy-orchestrator-test");
    assert_eq!(turn.spec.working_dir, folder, "not the Project's folder");
    let servers: Value =
        serde_json::from_slice(&fs::read(folder.join(".agents/mcp_config.json")).unwrap()).unwrap();
    assert_eq!(
        servers,
        json!({"mcpServers": {"cortex": {
            "serverUrl": "http://127.0.0.1:4555/mcp",
            "headers": {"Authorization": "Bearer session-secret"},
        }}})
    );
    assert_eq!(
        fs::read_to_string(folder.join("AGENTS.md")).unwrap(),
        ORCHESTRATOR_CHARTER
    );
    let at = turn
        .spec
        .args
        .iter()
        .position(|arg| arg == "--settings")
        .unwrap();
    let settings: Value = serde_json::from_str(&turn.spec.args[at + 1]).unwrap();
    assert_eq!(settings["permissions"]["allow"], json!(["mcp(cortex/*)"]));
    assert!(
        settings["permissions"]["deny"]
            .as_array()
            .unwrap()
            .contains(&json!("read_file(*)"))
    );
    assert_eq!(
        settings["trustedWorkspaces"],
        json!([folder.to_string_lossy()])
    );
    assert!(
        !turn
            .spec
            .args
            .iter()
            .any(|arg| arg.contains("session-secret")),
        "the credential is not on the command line"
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
    request.session_id = SessionId::from_string("agy-orchestrator-no-mcp");
    request.role = AgentRole::Orchestrator;

    let error = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .err()
        .expect("no MCP variables");

    assert_eq!(error.code(), "runtime.start_failed");
    assert!(fixture.processes.launched().is_empty());
    assert!(
        !std::env::temp_dir()
            .join("cortex-orchestrators")
            .join("agy-orchestrator-no-mcp")
            .exists()
    );
}

#[test]
fn an_orchestrator_has_no_terminal() {
    let fixture = Fixture::new();
    let mut request = orchestrator_request(&fixture, "agy-orchestrator-terminal");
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
fn a_terminal_session_runs_the_tui_in_a_console_that_asks_before_each_tool() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[("model", "gemini-3.8-flash-low")]);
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
        [
            "--model",
            "gemini-3.8-flash-low",
            "--settings",
            r#"{"toolPermission":"request-review"}"#
        ]
    );
    assert_eq!(spec.working_dir, fixture.dir.path());
}

#[test]
fn yolo_starts_the_terminal_skipping_the_questions() {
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
        ["--dangerously-skip-permissions"]
    );
}

#[test]
fn the_executable_is_configured_found_in_path_or_in_the_installers_folder() {
    let fixture = Fixture::new();
    let script = fixture.dir.path().join("agy.cmd");
    fs::write(&script, b"").unwrap();
    let health = |executable: PathBuf| {
        AntigravityRuntime::new(fixture.processes.clone(), Some(executable)).health(&cid())
    };
    assert_eq!(health(script).unwrap_err().code(), "runtime.invalid_config");
    let missing = health(fixture.dir.path().join("none").join(EXECUTABLE)).unwrap_err();
    assert_eq!(missing.code(), "runtime.not_installed");
    assert!(missing.remediation().is_some());

    let in_path = tempfile::tempdir().unwrap();
    fs::write(in_path.path().join(EXECUTABLE), b"").unwrap();
    assert_eq!(
        locate(&FixedLocator::searching([in_path.path()])),
        Some(in_path.path().join(EXECUTABLE))
    );
    let local = tempfile::tempdir().unwrap();
    let bin = local.path().join("agy").join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join(EXECUTABLE), b"").unwrap();
    assert_eq!(
        locate(
            &FixedLocator::searching(Vec::<PathBuf>::new())
                .with_folder(KnownFolder::LocalAppData, local.path())
        ),
        Some(bin.join(EXECUTABLE))
    );
    assert_eq!(
        locate(&FixedLocator::searching(Vec::<PathBuf>::new())),
        None
    );
}

#[test]
fn signed_in_is_a_model_list_and_models_are_the_first_column() {
    let listed = |stdout: &str, stderr: &str, exit_code: i32| CommandOutcome {
        exit_code: Some(exit_code),
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
        ..CommandOutcome::default()
    };
    let models = "gemini-3.8-flash-low\tGemini 3.8 Flash (Low)\nclaude-sonnet-4-6\tClaude Sonnet 4.6 (Thinking)\n";

    assert_eq!(
        read_sign_in(&listed(models, "Fetching available models...", 0)),
        SignIn::SignedIn
    );
    assert_eq!(
        read_sign_in(&listed("", "Error: authentication required", 1)),
        SignIn::SignedOut
    );
    assert_eq!(read_sign_in(&listed("", "boom", 1)), SignIn::Unknown);
    assert_eq!(
        read_models(&listed(models, "", 0)),
        ["gemini-3.8-flash-low", "claude-sonnet-4-6"]
    );
}

/// The adapter over the scripted Process Manager, for the contract suite.
struct AntigravityHarness {
    fixture: Fixture,
}

impl AntigravityHarness {
    fn new() -> Self {
        Self {
            fixture: Fixture::over(FakeProcesses::new(true)),
        }
    }
}

impl RuntimeContractHarness for AntigravityHarness {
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
        Some(Box::new(AntigravityRuntime::new(
            self.fixture.processes.clone(),
            Some(self.fixture.dir.path().join("missing").join(EXECUTABLE)),
        )))
    }
}

#[test]
fn the_adapter_satisfies_the_runtime_contract() {
    runtime_contract::run(AntigravityHarness::new);
}
