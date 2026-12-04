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

/// A session id as Kilo 7.8.32 writes it.
const SESSION: &str = "ses_e01916ca1ffeXl6qvhHKLuOHDv";

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("corr"))
}

/// The Process Manager as a double. Manual: the test drives each process by
/// hand, through its observer. Scripted: a process behaves like Kilo (the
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
    stops: Mutex<Vec<Duration>>,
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

    fn environment(&self, name: &str) -> Option<String> {
        self.spec
            .environment
            .iter()
            .find(|var| var.name == name)
            .map(|var| var.value.expose().to_owned())
    }

    fn run_turn_script(&self) {
        let Some(script) = self.script else {
            return;
        };
        let session = self
            .argument_after("--session")
            .unwrap_or(SESSION)
            .to_owned();
        match script {
            TurnScript::Complete => {
                let prompt = lock(&self.stdin).join("");
                self.say(&text_in(&session, &format!("echo: {prompt}")));
                self.say(&step(1, 1, Some(0.0), "stop"));
                self.end(ProcessState::Exited, 0);
            }
            TurnScript::Fail => {
                self.say(&json!({"type": "error", "sessionID": session, "error": "the fake turn failed"}));
                self.end(ProcessState::Crashed, 1);
            }
            TurnScript::Hold => {}
        }
    }
}

fn text_in(session: &str, text: &str) -> Value {
    json!({"type": "text", "sessionID": session, "part": {"type": "text", "text": text}})
}

fn text(text: &str) -> Value {
    text_in(SESSION, text)
}

/// A `step_finish` as Kilo 7.8.32 writes it, with 10 tokens read from the
/// cache, 2 written to it and 1 of reasoning.
fn step(input: u64, output: u64, cost: Option<f64>, reason: &str) -> Value {
    let mut part = json!({
        "type": "step-finish",
        "reason": reason,
        "tokens": {"total": 0, "input": input, "output": output, "reasoning": 1, "cache": {"read": 10, "write": 2}},
    });
    if let Some(cost) = cost {
        part["cost"] = json!(cost);
    }
    json!({"type": "step_finish", "sessionID": SESSION, "part": part})
}

fn tool(call_id: &str, tool: &str, state: Value) -> Value {
    json!({
        "type": "tool_use",
        "sessionID": SESSION,
        "part": {"type": "tool", "callID": call_id, "tool": tool, "state": state},
    })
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
            stops: Mutex::default(),
        });
        let process_id = {
            let mut launched = self.launched();
            launched.push(Arc::clone(&process));
            ProcessId::from_string(format!("process-{}", launched.len()))
        };
        if probe && self.scripted {
            if self.answers.load(Ordering::SeqCst) {
                process.line("7.8.32");
                process.end(ProcessState::Exited, 0);
            } else {
                process.stderr("kilo: broken install");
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

    fn wait_for_turn_ends(&self, count: usize) -> Vec<RuntimeEvent> {
        self.wait_until(|events| {
            events
                .iter()
                .filter(|event| matches!(event, RuntimeEvent::TurnEnded(_)))
                .count()
                >= count
        })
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

struct Fixture {
    processes: Arc<FakeProcesses>,
    sink: Arc<RecordingSink>,
    runtime: KiloRuntime,
    /// Holds the fake executable and serves as the project directory.
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self::over(FakeProcesses::new(false))
    }

    fn over(processes: FakeProcesses) -> Self {
        let dir = tempfile::Builder::new().prefix("Kilo ").tempdir().unwrap();
        let executable = dir.path().join(EXECUTABLE);
        fs::write(&executable, b"").unwrap();
        let processes = Arc::new(processes);
        let mut runtime = KiloRuntime::new(processes.clone(), Some(executable));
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
        probe.line("7.8.32");
        probe.end(ProcessState::Exited, 0);
        session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
        session
    }

    /// Sends `input` and returns the process of the turn it started.
    fn turn(&self, session: &dyn RuntimeSession, input: &str) -> Arc<FakeProcess> {
        session.send(input, &cid()).unwrap();
        self.processes.last()
    }
}

#[test]
fn declares_a_per_turn_runtime_with_turns_interrupt_and_streaming() {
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
    assert_eq!(identity.runtime_id.as_str(), "kilo");
    assert_eq!(identity.display_name, "Kilo");
    assert_eq!(identity.cli_version, None, "nothing ran yet");
    let models = fixture.runtime.models();
    assert!(models.selectable && models.hint.is_some());
    let ModelOptions::Listed(listing) = models.options else {
        panic!("Kilo lists its models");
    };
    assert_eq!(listing.args, ["models"]);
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
    probe.line("7.8.32");
    probe.end(ProcessState::Exited, 0);

    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
    assert_eq!(
        fixture.runtime.identity().cli_version.as_deref(),
        Some("7.8.32")
    );
    assert!(fixture.sink.events().is_empty(), "the check prints nothing");
}

#[test]
fn a_turn_runs_kilo_with_the_prompt_on_stdin_and_the_next_one_continues_its_session() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[("model", "kilo/kilo-auto/free")]);

    let first = fixture.turn(session.as_ref(), "hello");
    assert_eq!(
        first.spec.args,
        ["run", "--format", "json", "--model", "kilo/kilo-auto/free"]
    );
    assert_eq!(first.spec.working_dir, fixture.dir.path());
    assert_eq!(*lock(&first.stdin), ["hello"]);
    assert!(first.stdin_closed.load(Ordering::SeqCst));
    first.say(&text("hi"));
    first.say(&step(1, 1, Some(0.0), "stop"));
    first.end(ProcessState::Exited, 0);
    fixture.sink.wait_for_turn_ends(1);

    let second = fixture.turn(session.as_ref(), "again");
    assert_eq!(
        second.spec.args,
        [
            "run",
            "--format",
            "json",
            "--model",
            "kilo/kilo-auto/free",
            "--session",
            SESSION
        ]
    );
}

#[test]
fn every_process_gets_the_permission_rules_that_make_kilo_refuse_edits_commands_and_fetches() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    let config: Value = serde_json::from_str(
        &turn
            .environment(CONFIG_VARIABLE)
            .expect("the rules are given"),
    )
    .unwrap();
    assert_eq!(
        config["permission"],
        json!({"edit": "ask", "bash": "ask", "webfetch": "ask"})
    );
    assert!(
        !turn.spec.args.iter().any(|arg| arg == "--auto"),
        "what Kilo would ask is refused, never approved: {:?}",
        turn.spec.args
    );
}

#[test]
fn the_rules_go_over_the_users_own_inline_config_which_must_be_a_json_object() {
    let merged: Value = serde_json::from_str(
        &permission_config(Some(
            r#"{"model":"kilo/kilo-auto/free","permission":{"read":"allow","edit":"allow"}}"#,
        ))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(merged["model"], "kilo/kilo-auto/free");
    assert_eq!(
        merged["permission"],
        json!({"read": "allow", "edit": "ask", "bash": "ask", "webfetch": "ask"})
    );
    assert_eq!(
        serde_json::from_str::<Value>(&permission_config(None).unwrap()).unwrap(),
        json!({"permission": {"edit": "ask", "bash": "ask", "webfetch": "ask"}})
    );
    assert_eq!(permission_config(Some("not json")), None);
    assert_eq!(permission_config(Some("[1]")), None);
}

#[test]
fn a_session_id_that_could_be_read_as_a_flag_is_never_passed() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let first = fixture.turn(session.as_ref(), "hello");
    first.say(&text_in("--auto", "hi"));
    first.end(ProcessState::Exited, 0);
    fixture.sink.wait_for_turn_ends(1);

    let second = fixture.turn(session.as_ref(), "again");

    assert_eq!(second.spec.args, ["run", "--format", "json"]);
}

#[test]
fn text_is_the_output_the_last_text_is_the_result_and_the_steps_add_up_to_the_turns_usage() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.say(&text("Working"));
    turn.say(&step(100, 5, Some(0.25), "tool-calls"));
    turn.say(&text("Done.\nBye"));
    turn.say(&step(200, 7, Some(0.5), "stop"));
    turn.end(ProcessState::Exited, 0);

    assert_eq!(
        fixture.sink.wait_for_turn_ends(1),
        [
            out("Working"),
            out("Done."),
            out("Bye"),
            RuntimeEvent::Usage(TurnUsage {
                input_tokens: 112 + 212,
                output_tokens: 6 + 8,
                cost_usd: Some(0.75),
            }),
            RuntimeEvent::TurnEnded(TurnOutcome::Completed {
                result: Some("Done.\nBye".to_owned())
            }),
        ]
    );
}

#[test]
fn a_step_without_its_cost_leaves_the_cost_of_the_turn_unknown() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.say(&step(100, 5, Some(0.25), "tool-calls"));
    turn.say(&step(200, 7, None, "stop"));
    turn.end(ProcessState::Exited, 0);

    let events = fixture.sink.wait_for_turn_ends(1);
    assert!(
        events.contains(&RuntimeEvent::Usage(TurnUsage {
            input_tokens: 324,
            output_tokens: 14,
            cost_usd: None,
        })),
        "{events:?}"
    );
}

#[test]
fn a_tool_call_is_reported_started_and_finished_with_what_it_acts_on() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.say(&tool(
        "call-1",
        "bash",
        json!({"status": "completed", "input": {"command": "ls"}, "output": "a\nb"}),
    ));
    turn.say(&tool(
        "call-2",
        "write",
        json!({"status": "error", "input": {"filePath": "C:\\p\\probe.txt"}, "error": "The user rejected permission to use this specific tool call."}),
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
                output: Some("a\nb".to_owned()),
            },
            RuntimeActivity::ToolStarted {
                call_id: "call-2".to_owned(),
                tool: ToolKind::Edit,
                detail: ToolDetail {
                    name: None,
                    target: Some("C:\\p\\probe.txt".to_owned()),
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
fn an_error_fails_the_turn_with_what_kilo_said_and_its_stderr_passes_without_colours() {
    let fixture = Fixture::new();
    let session = fixture.ready(&[]);
    let turn = fixture.turn(session.as_ref(), "hello");

    turn.stderr(
        "\u{1b}[93m\u{1b}[1m! \u{1b}[0mpermission requested: edit (probe.txt); auto-rejecting",
    );
    turn.say(&json!({"type": "error", "sessionID": SESSION, "error": "run ended with an auto-rejected permission"}));
    turn.end(ProcessState::Crashed, 1);

    assert_eq!(
        fixture.sink.wait_for_turn_ends(1),
        [
            RuntimeEvent::Output {
                stream: OutputStream::Stderr,
                text: "! permission requested: edit (probe.txt); auto-rejecting".to_owned()
            },
            out("Turn failed: run ended with an auto-rejected permission"),
            RuntimeEvent::TurnEnded(TurnOutcome::Failed {
                cause: TurnFailure {
                    kind: TurnFailureKind::RuntimeError,
                    message: "run ended with an auto-rejected permission".to_owned()
                }
            }),
        ]
    );
}

#[test]
fn a_terminal_session_runs_the_tui_in_a_console_with_the_rules_that_make_it_ask() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[("model", "kilo/kilo-auto/free")]);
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
    assert_eq!(spec.args, ["--model", "kilo/kilo-auto/free"]);
    assert_eq!(spec.working_dir, fixture.dir.path());
    let config = spec
        .environment
        .iter()
        .find(|variable| variable.name == CONFIG_VARIABLE)
        .expect("the rules reach the TUI");
    assert!(config.value.expose().contains(r#""edit":"ask""#));
}

#[test]
fn an_orchestrator_runs_as_the_cortex_agent_with_no_tool_but_cortex() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[]);
    request.role = AgentRole::Orchestrator;
    let session = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();
    let probe = fixture.processes.last();
    probe.line("7.8.32");
    probe.end(ProcessState::Exited, 0);
    session.wait_ready(Duration::from_secs(5), &cid()).unwrap();

    let turn = fixture.turn(session.as_ref(), "plan it");

    assert_eq!(
        turn.spec.args,
        ["run", "--format", "json", "--agent", "cortex-orchestrator"]
    );
    let config = turn
        .spec
        .environment
        .iter()
        .find(|variable| variable.name == CONFIG_VARIABLE)
        .expect("the config reaches the turn");
    let config: Value = serde_json::from_str(config.value.expose()).unwrap();
    let server = &config["mcp"]["cortex"];
    assert_eq!(server["type"], "remote");
    assert_eq!(server["url"], "{env:CORTEX_MCP_URL}");
    assert_eq!(
        server["headers"]["Authorization"], "Bearer {env:CORTEX_MCP_TOKEN}",
        "the credential stays in the environment"
    );
    let agent = &config["agent"]["cortex-orchestrator"];
    assert_eq!(agent["prompt"], ORCHESTRATOR_CHARTER);
    assert_eq!(
        agent["tools"],
        json!({
            "*": false,
            "cortex_*": true,
            "read": true,
            "glob": true,
            "grep": true,
            "list": true,
            "webfetch": true,
        })
    );
    assert_eq!(
        agent["permission"],
        json!({"edit": "deny", "bash": "deny", "webfetch": "allow"})
    );
}

#[test]
fn an_orchestrator_has_no_terminal() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[]);
    request.role = AgentRole::Orchestrator;
    request.interaction = InteractionMode::Terminal;

    let error = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .err()
        .expect("structured only");

    assert_eq!(error.code(), "runtime.invalid_config");
    assert!(fixture.processes.launched().is_empty());
    assert!(fixture.processes.console.launches().is_empty());
}

#[test]
fn yolo_starts_the_terminal_with_auto() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[]);
    request.interaction = InteractionMode::Terminal;
    request.environment.push(EnvVar {
        name: cortex_domain::runtime::YOLO_ENV.to_owned(),
        value: Secret::new("1".to_owned()),
    });

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    assert_eq!(
        fixture.processes.console.launches().pop().unwrap().args,
        ["--auto"]
    );
}

#[test]
fn a_configured_launcher_script_is_refused_and_a_missing_file_is_not_installed() {
    let fixture = Fixture::new();
    let script = fixture.dir.path().join("kilo.cmd");
    fs::write(&script, b"").unwrap();

    let refused = KiloRuntime::new(fixture.processes.clone(), Some(script))
        .health(&cid())
        .unwrap_err();
    assert_eq!(refused.code(), "runtime.invalid_config");
    let missing = KiloRuntime::new(
        fixture.processes.clone(),
        Some(fixture.dir.path().join("none").join(EXECUTABLE)),
    )
    .health(&cid())
    .unwrap_err();
    assert_eq!(missing.code(), "runtime.not_installed");
    assert!(missing.remediation().is_some());
}

/// The native binary of an npm global install in `prefix`.
fn npm_native(prefix: &Path, build: &str) -> PathBuf {
    let bin = prefix
        .join("node_modules")
        .join("@kilocode")
        .join("cli")
        .join("node_modules")
        .join("@kilocode")
        .join(build)
        .join("bin");
    fs::create_dir_all(&bin).unwrap();
    let executable = bin.join(EXECUTABLE);
    fs::write(&executable, b"").unwrap();
    executable
}

#[test]
fn the_npm_install_is_found_behind_its_launcher_in_path_or_in_npms_global_folder() {
    let in_path = tempfile::tempdir().unwrap();
    fs::write(in_path.path().join("kilo.cmd"), b"").unwrap();
    let native = npm_native(in_path.path(), "cli-windows-x64");
    assert_eq!(
        locate(&FixedLocator::searching([in_path.path()])),
        Some(native)
    );

    let appdata = tempfile::tempdir().unwrap();
    let npm = appdata.path().join("npm");
    let baseline = npm_native(&npm, "cli-windows-x64-baseline");
    assert_eq!(
        locate(
            &FixedLocator::searching(Vec::<PathBuf>::new())
                .with_folder(KnownFolder::RoamingAppData, appdata.path())
        ),
        Some(baseline),
        "the build for processors without AVX2 when it is the one there"
    );
    assert_eq!(
        locate(&FixedLocator::searching(Vec::<PathBuf>::new())),
        None
    );
}

#[test]
fn sign_in_is_the_count_of_credentials_and_models_are_the_provider_model_lines() {
    let listed = |stdout: &str, exit_code: i32| CommandOutcome {
        exit_code: Some(exit_code),
        stdout: stdout.to_owned(),
        ..CommandOutcome::default()
    };
    assert_eq!(
        read_sign_in(&listed("\u{1b}[90m└\u{1b}[39m  2 credentials\n", 0)),
        SignIn::SignedIn
    );
    assert_eq!(
        read_sign_in(&listed("└  0 credentials\n", 0)),
        SignIn::SignedOut
    );
    assert_eq!(read_sign_in(&listed("boom", 1)), SignIn::Unknown);
    assert_eq!(
        read_models(&listed(
            "kilo/kilo-auto/free\nkilo/~anthropic/claude-haiku-latest\nINFO starting up\n",
            0
        )),
        ["kilo/kilo-auto/free", "kilo/~anthropic/claude-haiku-latest"]
    );
}

/// The adapter over the scripted Process Manager, for the contract suite.
struct KiloHarness {
    fixture: Fixture,
}

impl KiloHarness {
    fn new() -> Self {
        Self {
            fixture: Fixture::over(FakeProcesses::new(true)),
        }
    }
}

impl RuntimeContractHarness for KiloHarness {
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
        Some(Box::new(KiloRuntime::new(
            self.fixture.processes.clone(),
            Some(self.fixture.dir.path().join("missing").join(EXECUTABLE)),
        )))
    }
}

#[test]
fn the_adapter_satisfies_the_runtime_contract() {
    runtime_contract::run(KiloHarness::new);
}
