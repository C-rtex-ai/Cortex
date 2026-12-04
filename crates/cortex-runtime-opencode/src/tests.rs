use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};

use cortex_domain::ids::{AgentId, SessionId};
use cortex_domain::process::{OrphanReconciliation, ProcessSnapshot, ProcessState};
use cortex_domain::terminal::TerminalSize;
use cortex_domain::testing::runtime_contract::{self, RuntimeContractHarness, TurnScript};
use cortex_domain::testing::{FakeExit, FakeProcessPort, FixedLocator, SequentialIds};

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
    /// Where a process launched in a pseudoconsole goes: one that draws, takes
    /// input, resizes and ends like a CLI in a console.
    console: FakeProcessPort,
}

struct Launched {
    spec: ProcessSpec,
    observer: Arc<dyn ProcessObserver>,
    process: Arc<FakeProcess>,
}

#[derive(Default)]
struct FakeProcess {
    stdin: Mutex<Vec<String>>,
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
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        if matches!(spec.io, ProcessIo::PseudoConsole(_)) {
            return self.console.spawn(spec, observer, correlation_id);
        }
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

    /// The text of the output events, with the stream.
    fn output(&self) -> Vec<(OutputStream, String)> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                RuntimeEvent::Output { stream, text } => Some((stream, text)),
                _ => None,
            })
            .collect()
    }

    /// The text of the stdout lines.
    fn stdout(&self) -> Vec<String> {
        self.output()
            .into_iter()
            .filter(|(stream, _)| *stream == OutputStream::Stdout)
            .map(|(_, text)| text)
            .collect()
    }

    fn turns(&self) -> Vec<TurnOutcome> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                RuntimeEvent::TurnEnded(outcome) => Some(outcome),
                _ => None,
            })
            .collect()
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
    runtime: OpenCodeRuntime,
    /// Holds the fake executable and serves as the project directory.
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("Open Code ")
            .tempdir()
            .unwrap();
        let executable = dir.path().join(EXECUTABLE);
        fs::write(&executable, b"").unwrap();
        let processes = Arc::new(FakeProcesses::default());
        processes.console.set_exit(FakeExit::Hang);
        Self {
            runtime: OpenCodeRuntime::new(processes.clone(), Some(executable)),
            processes,
            sink: Arc::new(RecordingSink::default()),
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

    /// A started session whose handshake the test plays, step by step.
    fn live(&self, config: &[(&str, &str)]) -> Live {
        let session = self.start(config).unwrap();
        let (observer, process) = self.processes.only();
        Live {
            session,
            observer,
            process,
        }
    }

    /// A session that completed its handshake: `initialize` (request 1),
    /// `session/new` (2) and, for a model, `session/set_config_option` (3).
    fn ready(&self, config: &[(&str, &str)]) -> Live {
        let live = self.live(config);
        live.reply(result(
            1,
            json!({"protocolVersion": 1, "agentInfo": {"version": "1.2.3"}}),
        ));
        live.reply(result(2, json!({"sessionId": SESSION})));
        if config.iter().any(|(key, _)| *key == "model") {
            live.reply(result(3, json!({"configOptions": []})));
        }
        live.session
            .wait_ready(Duration::from_secs(5), &cid())
            .unwrap();
        live
    }
}

const SESSION: &str = "ses_1";

struct Live {
    session: Box<dyn RuntimeSession>,
    observer: Arc<dyn ProcessObserver>,
    process: Arc<FakeProcess>,
}

impl Live {
    fn reply(&self, message: Value) {
        self.observer
            .on_output(OutputStream::Stdout, &message.to_string());
    }

    /// The JSON messages written to the process so far.
    fn stdin(&self) -> Vec<Value> {
        lock(&self.process.stdin)
            .iter()
            .map(|line| {
                assert!(line.ends_with('\n') && line.matches('\n').count() == 1);
                serde_json::from_str(line).unwrap()
            })
            .collect()
    }

    /// The id of the last `session/prompt` written.
    fn prompt_id(&self) -> u64 {
        self.stdin()
            .iter()
            .rev()
            .find(|message| message["method"] == "session/prompt")
            .expect("a prompt was written")["id"]
            .as_u64()
            .unwrap()
    }

    fn text(&self, text: &str) {
        self.reply(chunk(SESSION, text));
    }

    fn end_turn(&self) {
        self.reply(result(
            self.prompt_id(),
            json!({"stopReason": "end_turn", "usage": {}}),
        ));
    }
}

fn result(id: u64, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn failure(id: u64, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn chunk(session_id: &str, text: &str) -> Value {
    update(
        session_id,
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
    )
}

fn update(session_id: &str, update: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": session_id, "update": update}})
}

fn permission_request(id: Value, options: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "session/request_permission",
        "params": {
            "sessionId": SESSION,
            "toolCall": {"toolCallId": "call_1", "title": "C:\\project\\hello.txt", "kind": "edit"},
            "options": options,
        },
    })
}

fn all_options() -> Value {
    json!([
        {"optionId": "once", "kind": "allow_once", "name": "Allow once"},
        {"optionId": "always", "kind": "allow_always", "name": "Always allow"},
        {"optionId": "reject", "kind": "reject_once", "name": "Reject"},
    ])
}

// ---- Launch and executable ----

/// OpenCode 2 (`@opencode/cli`) has no `--cwd` flag: it is launched as `acp`
/// alone, and the project folder comes from the process's working directory.
#[test]
fn opencode_2_is_launched_as_acp_alone_in_the_project() {
    let fixture = Fixture::new();
    let v2 = fixture
        .dir
        .path()
        .join("node_modules")
        .join("@opencode")
        .join("cli")
        .join("bin")
        .join(EXECUTABLE);
    fs::create_dir_all(v2.parent().unwrap()).unwrap();
    fs::write(&v2, b"").unwrap();
    let runtime = OpenCodeRuntime::new(fixture.processes.clone(), Some(v2.clone()));

    runtime
        .start(fixture.request(&[]), fixture.sink.clone(), &cid())
        .unwrap();

    let launched = fixture.processes.launched();
    assert_eq!(launched.len(), 1);
    assert_eq!(launched[0].spec.executable, v2);
    assert_eq!(launched[0].spec.args, ["acp"]);
    assert_eq!(launched[0].spec.working_dir, fixture.dir.path());
}

#[test]
fn launches_the_documented_command_in_the_project_and_asks_to_initialize_first() {
    let fixture = Fixture::new();

    let live = fixture.live(&[]);

    let launched = fixture.processes.launched();
    let spec = &launched[0].spec;
    let project = fixture.dir.path();
    assert_eq!(spec.executable, project.join("opencode.exe"));
    assert_eq!(spec.args, ["acp", "--cwd", &project.to_string_lossy()]);
    assert_eq!(spec.io, ProcessIo::Pipes);
    assert_eq!(spec.working_dir, project);
    assert_eq!(spec.owner.session_id.as_str(), "session-1");
    assert_eq!(spec.owner.agent_id.as_str(), "agent-1");
    assert_eq!(
        live.stdin(),
        [json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                },
            },
        })]
    );
}

#[test]
fn the_request_environment_is_forwarded_and_the_adapter_adds_only_its_permission_rules() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[]);
    request.environment = vec![EnvVar {
        name: "CORTEX_PROBE".to_owned(),
        value: Secret::new("probe=1"),
    }];

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    let launched = fixture.processes.launched();
    let environment: Vec<_> = launched[0]
        .spec
        .environment
        .iter()
        .map(|var| (var.name.as_str(), var.value.expose()))
        .collect();
    assert_eq!(
        environment,
        [
            ("CORTEX_PROBE", "probe=1"),
            (
                "OPENCODE_PERMISSION",
                r#"{"edit":"ask","bash":"ask","webfetch":"ask"}"#
            ),
        ]
    );
}

#[test]
fn active_skills_are_config_instructions_by_path_and_the_permission_rules_stay() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[]);
    let skill = |name: &str| SkillRef {
        name: name.to_owned(),
        version: "1.0.0".to_owned(),
        description: "Guidance".to_owned(),
        content_path: fixture.dir.path().join(name).join("SKILL.md"),
    };
    request.skills = vec![skill("review"), skill("style")];

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();
    fixture.start(&[]).unwrap();

    let launched = fixture.processes.launched();
    let variables = |at: usize| -> Vec<(String, String)> {
        launched[at]
            .spec
            .environment
            .iter()
            .map(|var| (var.name.clone(), var.value.expose().to_owned()))
            .collect()
    };
    let with_skills = variables(0);
    assert_eq!(with_skills[0].0, "OPENCODE_PERMISSION");
    assert_eq!(with_skills[1].0, "OPENCODE_CONFIG_CONTENT");
    let config: serde_json::Value = serde_json::from_str(&with_skills[1].1).unwrap();
    assert_eq!(
        config,
        json!({"instructions": [
            fixture.dir.path().join("review").join("SKILL.md").display().to_string(),
            fixture.dir.path().join("style").join("SKILL.md").display().to_string(),
        ]})
    );
    assert_eq!(variables(1), with_skills[..1], "no skills, no config");
    assert_eq!(launched[0].spec.args, launched[1].spec.args);
}

#[test]
fn the_users_own_config_variable_is_extended_never_replaced() {
    let skills = [SkillRef {
        name: "review".to_owned(),
        version: "1.0.0".to_owned(),
        description: "Guidance".to_owned(),
        content_path: PathBuf::from(r"C:\skills\review\SKILL.md"),
    }];
    let config = |environment: Vec<EnvVar>| -> Option<serde_json::Value> {
        environment
            .iter()
            .find(|var| var.name == "OPENCODE_CONFIG_CONTENT")
            .map(|var| serde_json::from_str(var.value.expose()).unwrap())
    };

    let merged = config(with_skill_instructions(
        Vec::new(),
        &skills,
        Some(r#"{"model": "x/y", "instructions": ["C:\\mine.md"]}"#),
    ));
    let not_an_object = with_skill_instructions(Vec::new(), &skills, Some("[1, 2]"));
    let requested = with_skill_instructions(
        vec![EnvVar {
            name: "opencode_config_content".to_owned(),
            value: Secret::new("{}"),
        }],
        &skills,
        None,
    );

    assert_eq!(
        merged,
        Some(json!({
            "model": "x/y",
            "instructions": [r"C:\mine.md", r"C:\skills\review\SKILL.md"],
        }))
    );
    assert!(not_an_object.is_empty(), "left alone, no skills added");
    assert_eq!(requested.len(), 1);
    assert_eq!(requested[0].value.expose(), "{}");
}

#[test]
fn a_permission_variable_in_the_request_is_not_overridden() {
    let fixture = Fixture::new();
    let mut request = fixture.request(&[]);
    request.environment = vec![EnvVar {
        name: "opencode_permission".to_owned(),
        value: Secret::new("{}"),
    }];

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    let launched = fixture.processes.launched();
    assert_eq!(launched[0].spec.environment.len(), 1);
    assert_eq!(launched[0].spec.environment[0].value.expose(), "{}");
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

fn permission_rules() -> Value {
    json!({"edit": "ask", "bash": "ask", "webfetch": "ask"})
}

#[test]
fn opencode_1_terminal_session_runs_the_tui_in_a_console_with_no_acp_and_the_model_as_a_flag() {
    let fixture = Fixture::new();

    let session = fixture
        .start_terminal(&[("model", "opencode/big-pickle")])
        .unwrap();

    let spec = fixture.console_launch();
    assert_eq!(spec.executable, fixture.dir.path().join("opencode.exe"));
    assert_eq!(
        spec.args,
        ["--model", "opencode/big-pickle"],
        "the interactive CLI: no `acp`, no --cwd"
    );
    assert_eq!(spec.io, ProcessIo::PseudoConsole(TerminalSize::default()));
    assert_eq!(spec.working_dir, fixture.dir.path());
    assert_eq!(spec.owner.session_id.as_str(), "session-1");
    assert_eq!(spec.owner.agent_id.as_str(), "agent-1");
    assert!(
        fixture.processes.launched().is_empty(),
        "no ACP process and no handshake"
    );
    assert!(session.terminal().is_some());
}

#[test]
fn opencode_1_terminal_edits_commands_and_fetches_ask_the_user_instead_of_running() {
    let fixture = Fixture::new();

    let _session = fixture.start_terminal(&[]).unwrap();

    let spec = fixture.console_launch();
    assert!(spec.args.is_empty());
    let rules: Vec<_> = spec
        .environment
        .iter()
        .filter(|var| var.name == "OPENCODE_PERMISSION")
        .collect();
    assert_eq!(rules.len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(rules[0].value.expose()).unwrap(),
        permission_rules(),
        "OpenCode's own default would edit without asking"
    );
}

#[test]
fn opencode_2_terminal_runs_with_a_private_server_and_its_config_carries_model_rules_and_skills() {
    let fixture = v2_fixture();
    fixture.processes.console.set_exit(FakeExit::Hang);
    let skill = fixture.dir.path().join("review").join("SKILL.md");
    let mut request = fixture.request_in(
        &[("model", "opencode/big-pickle")],
        InteractionMode::Terminal,
    );
    request.skills = vec![SkillRef {
        name: "review".to_owned(),
        version: "1.0.0".to_owned(),
        description: "Guidance".to_owned(),
        content_path: skill.clone(),
    }];
    request.environment = vec![EnvVar {
        name: "CORTEX_PROBE".to_owned(),
        value: Secret::new("probe=1"),
    }];

    let _session = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    let spec = fixture.console_launch();
    assert_eq!(
        spec.args,
        ["--standalone"],
        "a server of its own, inside the tree Cortex owns; it has no --model"
    );
    assert_eq!(spec.io, ProcessIo::PseudoConsole(TerminalSize::default()));
    let names: Vec<_> = spec
        .environment
        .iter()
        .map(|var| var.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["CORTEX_PROBE", "OPENCODE_CONFIG_CONTENT"],
        "OpenCode 2 reads no OPENCODE_PERMISSION"
    );
    let config: Value = serde_json::from_str(spec.environment[1].value.expose()).unwrap();
    assert_eq!(
        config,
        json!({
            "instructions": [skill.display().to_string()],
            "permission": permission_rules(),
            "model": "opencode/big-pickle",
        })
    );
}

#[test]
fn opencode_2_terminal_without_a_model_leaves_the_users_own_choice() {
    let fixture = v2_fixture();
    fixture.processes.console.set_exit(FakeExit::Hang);

    let _session = fixture.start_terminal(&[]).unwrap();

    let spec = fixture.console_launch();
    let config: Value = serde_json::from_str(spec.environment[0].value.expose()).unwrap();
    assert_eq!(config, json!({"permission": permission_rules()}));
}

#[test]
fn opencode_2_terminal_with_a_config_that_cannot_carry_the_rules_is_not_launched() {
    let fixture = v2_fixture();
    let mut request = fixture.request_in(&[], InteractionMode::Terminal);
    request.environment = vec![EnvVar {
        name: "OPENCODE_CONFIG_CONTENT".to_owned(),
        value: Secret::new("[1]"),
    }];

    let error = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .err()
        .unwrap();

    assert_eq!(error.code(), "runtime.invalid_config");
    assert!(fixture.processes.console.launches().is_empty());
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

    assert_eq!(
        fixture.processes.console.console_size(),
        Some(TerminalSize::parse(132, 43, &cid()).unwrap())
    );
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
    assert_eq!(
        error.message(),
        "OpenCode exited during startup (exit code 2)"
    );
    assert!(error.remediation().unwrap().contains("`opencode`"));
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

    terminal.write(b"/models\r", &cid()).unwrap();
    terminal.resize(resized, &cid()).unwrap();
    let sent = session.send("hello", &cid()).unwrap_err();
    let interrupted = session.interrupt(&cid()).unwrap_err();

    assert_eq!(fixture.processes.console.console_size(), Some(resized));
    assert_eq!(sent.code(), "runtime.unsupported_in_terminal_mode");
    assert_eq!(interrupted.code(), "runtime.unsupported_in_terminal_mode");
    assert_eq!(
        fixture.sink.events().last(),
        Some(&RuntimeEvent::Terminal(b"/models\r".to_vec())),
        "what was typed reached the console and nothing else did"
    );
    let exit = session.stop(&cid()).unwrap().unwrap();
    assert_eq!(exit.state, ProcessState::Killed);
    assert_eq!(fixture.processes.console.alive(), 0);
}

#[test]
fn a_structured_session_has_no_terminal() {
    let fixture = Fixture::new();

    let live = fixture.ready(&[]);

    assert!(live.session.terminal().is_none());
    assert!(fixture.processes.console.launches().is_empty());
}

#[test]
fn a_config_entry_the_runtime_does_not_understand_is_refused_in_terminal_mode_too() {
    let fixture = Fixture::new();

    let error = fixture
        .start_terminal(&[("permission_mode", "bypass")])
        .err()
        .unwrap();

    assert_eq!(error.code(), "runtime.invalid_config");
    assert!(fixture.processes.console.launches().is_empty());
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn a_missing_executable_is_reported_with_how_to_fix_it_and_nothing_is_launched() {
    let fixture = Fixture::new();
    let runtime = OpenCodeRuntime::new(
        fixture.processes.clone(),
        Some(fixture.dir.path().join("missing").join("opencode.exe")),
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
            .contains("`runtimes.opencode.executable`")
    );
    assert!(fixture.processes.launched().is_empty());
    assert_eq!(
        runtime.health(&cid()).unwrap_err().code(),
        "runtime.not_installed"
    );
}

#[test]
fn a_configured_script_is_not_an_executable() {
    let fixture = Fixture::new();
    let shim = fixture.dir.path().join("opencode.cmd");
    fs::write(&shim, b"").unwrap();
    let runtime = OpenCodeRuntime::new(fixture.processes.clone(), Some(shim));

    let error = runtime.health(&cid()).unwrap_err();

    assert_eq!(error.code(), "runtime.not_installed");
    assert!(error.message().contains("needs a shell"));
}

#[test]
fn health_resolves_the_executable_without_launching_anything() {
    let fixture = Fixture::new();

    let report = fixture.runtime.health(&cid()).unwrap();

    assert!(report.detail.contains("opencode.exe"));
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn the_executable_is_the_first_opencode_exe_in_path() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let third = tempfile::tempdir().unwrap();
    fs::write(second.path().join("opencode.exe"), b"").unwrap();
    fs::write(third.path().join("opencode.exe"), b"").unwrap();
    let path = dirs([first.path(), second.path(), third.path()]);

    assert_eq!(
        find_in_path(&path),
        Some(second.path().join("opencode.exe"))
    );
    assert_eq!(find_in_path(&dirs([first.path()])), None);
}

#[test]
fn without_an_exe_in_path_the_native_binary_beside_the_npm_shim_is_used() {
    let bare = tempfile::tempdir().unwrap();
    let npm = tempfile::tempdir().unwrap();
    fs::write(npm.path().join("opencode.cmd"), b"").unwrap();
    fs::write(npm.path().join("opencode"), b"").unwrap();
    let native_dir = npm
        .path()
        .join("node_modules")
        .join("opencode-ai")
        .join("bin");
    let path = dirs([bare.path(), npm.path()]);

    assert_eq!(
        find_in_path(&path),
        None,
        "a shim without its native binary is nothing to run"
    );
    fs::create_dir_all(&native_dir).unwrap();
    fs::write(native_dir.join("opencode.exe"), b"").unwrap();
    assert_eq!(find_in_path(&path), Some(native_dir.join("opencode.exe")));

    let direct = tempfile::tempdir().unwrap();
    fs::write(direct.path().join("opencode.exe"), b"").unwrap();
    let both = dirs([npm.path(), direct.path()]);
    assert_eq!(
        find_in_path(&both),
        Some(direct.path().join("opencode.exe")),
        "an opencode.exe in PATH wins over the npm layout"
    );
}

fn dirs<const N: usize>(paths: [&Path; N]) -> Vec<PathBuf> {
    paths.iter().map(|path| path.to_path_buf()).collect()
}

#[test]
fn outside_path_the_npm_global_folder_is_found() {
    let roaming = tempfile::tempdir().unwrap();
    let locator = FixedLocator::default().with_folder(KnownFolder::RoamingAppData, roaming.path());
    assert!(
        locate(None, &locator)
            .unwrap_err()
            .contains("npm's global folder")
    );

    let native = roaming
        .path()
        .join("npm")
        .join("node_modules")
        .join("opencode-ai")
        .join("bin");
    fs::create_dir_all(&native).unwrap();
    fs::write(native.join("opencode.exe"), b"").unwrap();
    assert_eq!(locate(None, &locator), Ok(native.join("opencode.exe")));
}

/// `prefix\node_modules\@opencode\cli\bin`: where OpenCode 2's npm package
/// keeps its native binary.
fn v2_bin(prefix: &Path) -> PathBuf {
    prefix
        .join("node_modules")
        .join("@opencode")
        .join("cli")
        .join("bin")
}

/// A fixture whose configured executable is in OpenCode 2's npm layout.
fn v2_fixture() -> Fixture {
    let mut fixture = Fixture::new();
    let bin = v2_bin(fixture.dir.path());
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join(EXECUTABLE), b"").unwrap();
    fixture.runtime = OpenCodeRuntime::new(fixture.processes.clone(), Some(bin.join(EXECUTABLE)));
    fixture
}

#[test]
fn opencode_2_from_npm_is_found_beside_the_shim_and_in_npms_global_folder() {
    let npm = tempfile::tempdir().unwrap();
    fs::write(npm.path().join("opencode.cmd"), b"").unwrap();
    let v2 = v2_bin(npm.path());
    fs::create_dir_all(&v2).unwrap();
    fs::write(v2.join("opencode.exe"), b"").unwrap();
    assert_eq!(
        find_in_path(&dirs([npm.path()])),
        Some(v2.join("opencode.exe"))
    );

    // OpenCode 1 beside the same shim is taken first.
    let v1 = npm
        .path()
        .join("node_modules")
        .join("opencode-ai")
        .join("bin");
    fs::create_dir_all(&v1).unwrap();
    fs::write(v1.join("opencode.exe"), b"").unwrap();
    assert_eq!(
        find_in_path(&dirs([npm.path()])),
        Some(v1.join("opencode.exe"))
    );

    // The same through npm's global folder when it is not in PATH.
    let roaming = tempfile::tempdir().unwrap();
    let global = v2_bin(&roaming.path().join("npm"));
    fs::create_dir_all(&global).unwrap();
    fs::write(global.join("opencode.exe"), b"").unwrap();
    let folder = FixedLocator::default().with_folder(KnownFolder::RoamingAppData, roaming.path());
    assert_eq!(locate(None, &folder), Ok(global.join("opencode.exe")));

    let fixture = Fixture::new();
    let runtime =
        OpenCodeRuntime::new(fixture.processes.clone(), None).with_locator(Arc::new(folder));
    assert_eq!(
        runtime.health(&cid()).unwrap().executable,
        Some(global.join("opencode.exe"))
    );
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn only_the_npm_layout_of_opencode_2_is_launched_as_opencode_2() {
    let npm = PathBuf::from("C:").join("npm");
    assert_eq!(
        Generation::of(&v2_bin(&npm).join(EXECUTABLE)),
        Generation::Two
    );
    for other in [
        npm.join("node_modules")
            .join("opencode-ai")
            .join("bin")
            .join(EXECUTABLE),
        npm.join("cli").join("bin").join(EXECUTABLE),
        npm.join(EXECUTABLE),
    ] {
        assert_eq!(
            Generation::of(&other),
            Generation::One,
            "{}",
            other.display()
        );
    }

    assert_eq!(Generation::of_version("2.0.31"), Some(Generation::Two));
    assert_eq!(Generation::of_version("1.18.33"), Some(Generation::One));
    assert_eq!(Generation::of_version("9.9.9"), None);
    assert_eq!(Generation::of_version("12.0.0"), None);
}

#[test]
fn opencode_2_is_launched_without_cwd_and_gets_the_permission_rules_in_its_config() {
    let fixture = v2_fixture();
    let mut request = fixture.request(&[]);
    request.environment = vec![EnvVar {
        name: "CORTEX_PROBE".to_owned(),
        value: Secret::new("probe=1"),
    }];
    request.skills = vec![SkillRef {
        name: "review".to_owned(),
        version: "1.0.0".to_owned(),
        description: "Guidance".to_owned(),
        content_path: fixture.dir.path().join("review").join("SKILL.md"),
    }];

    fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .unwrap();

    let launched = fixture.processes.launched();
    let spec = &launched[0].spec;
    assert_eq!(spec.args, ["acp"], "OpenCode 2 refuses --cwd");
    assert_eq!(spec.working_dir, fixture.dir.path());
    let names: Vec<_> = spec
        .environment
        .iter()
        .map(|var| var.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["CORTEX_PROBE", "OPENCODE_CONFIG_CONTENT"],
        "OpenCode 2 reads no OPENCODE_PERMISSION"
    );
    let config: Value = serde_json::from_str(spec.environment[1].value.expose()).unwrap();
    assert_eq!(
        config,
        json!({
            "instructions": [fixture.dir.path().join("review").join("SKILL.md").display().to_string()],
            "permission": {"edit": "ask", "bash": "ask", "webfetch": "ask"},
        })
    );
}

#[test]
fn opencode_2_config_carries_the_rules_over_the_users_own_or_nothing_is_launched() {
    let skills = [SkillRef {
        name: "review".to_owned(),
        version: "1.0.0".to_owned(),
        description: "Guidance".to_owned(),
        content_path: PathBuf::from("review").join("SKILL.md"),
    }];
    let skill_path = skills[0].content_path.display().to_string();
    let config = |environment: Vec<EnvVar>| -> Value {
        let var = environment
            .iter()
            .find(|var| var.name.eq_ignore_ascii_case(CONFIG_VARIABLE))
            .unwrap();
        serde_json::from_str(var.value.expose()).unwrap()
    };

    // Cortex's own config is extended: the rules win over its permissions,
    // the rest stays.
    let inherited = r#"{"model":"a/b","instructions":["mine.md"],"permission":{"edit":"allow","skill":"allow"}}"#;
    assert_eq!(
        config(with_permission_config(Vec::new(), &skills, Some(inherited)).unwrap()),
        json!({
            "model": "a/b",
            "instructions": ["mine.md", skill_path],
            "permission": {"edit": "ask", "skill": "allow", "bash": "ask", "webfetch": "ask"},
        })
    );
    assert_eq!(
        config(with_permission_config(Vec::new(), &[], Some(r#"{"permission":"allow"}"#)).unwrap()),
        json!({"permission": {"edit": "ask", "bash": "ask", "webfetch": "ask"}})
    );

    // A config the request brings is extended with the rules only, under its own name.
    let own = vec![EnvVar {
        name: "opencode_config_content".to_owned(),
        value: Secret::new(r#"{"theme":"x"}"#),
    }];
    let environment = with_permission_config(own, &skills, Some(inherited)).unwrap();
    assert_eq!(environment.len(), 1);
    assert_eq!(environment[0].name, "opencode_config_content");
    assert_eq!(
        config(environment),
        json!({"theme": "x", "permission": {"edit": "ask", "bash": "ask", "webfetch": "ask"}})
    );

    // A config that cannot carry the rules: nothing to launch.
    assert!(with_permission_config(Vec::new(), &skills, Some("[1]")).is_none());
    assert!(with_permission_config(Vec::new(), &[], Some("not json")).is_none());
}

#[test]
fn opencode_2_with_a_config_that_cannot_carry_the_rules_is_not_launched() {
    let fixture = v2_fixture();
    let mut request = fixture.request(&[]);
    request.environment = vec![EnvVar {
        name: CONFIG_VARIABLE.to_owned(),
        value: Secret::new("[]"),
    }];

    let error = fixture
        .runtime
        .start(request, fixture.sink.clone(), &cid())
        .err()
        .unwrap();

    assert_eq!(error.code(), "runtime.invalid_config");
    assert!(error.message().contains("permission rules"));
    assert!(fixture.processes.launched().is_empty());
}

#[test]
fn a_handshake_from_the_other_opencode_is_refused_since_its_rules_were_not_read() {
    // Launched as OpenCode 1 (rules in OPENCODE_PERMISSION), answered by an OpenCode 2.
    let fixture = Fixture::new();
    let live = fixture.live(&[]);
    live.reply(result(
        1,
        json!({"protocolVersion": 1, "agentInfo": {"name": "OpenCode", "version": "2.0.31"}}),
    ));
    let error = live
        .session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap_err();
    assert_eq!(error.code(), "runtime.start_failed");
    assert!(
        error
            .message()
            .contains("OpenCode 2.0.31 was launched as OpenCode 1"),
        "{}",
        error.message()
    );
    assert_eq!(live.stdin().len(), 1, "no session is opened");

    // Launched as OpenCode 2, an OpenCode 2 is ready.
    let fixture = v2_fixture();
    let live = fixture.live(&[]);
    live.reply(result(
        1,
        json!({"protocolVersion": 1, "agentInfo": {"name": "OpenCode", "version": "2.0.31"}}),
    ));
    live.reply(result(2, json!({"sessionId": SESSION})));
    live.session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap();
    assert_eq!(
        fixture.runtime.identity().cli_version.as_deref(),
        Some("2.0.31")
    );
}

#[test]
fn setup_of_opencode_2_lists_its_integrations_on_a_private_server() {
    let fixture = v2_fixture();
    let setup = fixture.runtime.setup().unwrap();
    assert_eq!(
        setup.install,
        InstallMethod::NpmGlobal {
            package: "opencode-ai"
        },
        "Cortex installs OpenCode 1 only"
    );
    assert_eq!(
        setup.sign_in.args,
        ["auth", "list", "--standalone", "--format", "json"]
    );
    assert_eq!(setup.sign_in_command, "opencode auth login");

    let answer = |exit_code: Option<i32>, stdout: &str| {
        (setup.sign_in.read)(&CommandOutcome {
            exit_code,
            stdout: stdout.to_owned(),
            ..CommandOutcome::default()
        })
    };
    let mcp_only = r#"[{"id":"mcp_0123456789abcdef","name":"docs","connections":[{"type":"credential","id":"cred_1","label":"docs","method":"oauth"}]}]"#;
    let tool = r#"[{"id":"exa","name":"Exa","connections":[{"type":"credential","id":"cred_2"}]}]"#;
    assert_eq!(answer(Some(0), "[]\n"), SignIn::SignedOut);
    assert_eq!(answer(Some(0), mcp_only), SignIn::SignedOut);
    assert_eq!(
        answer(Some(0), tool),
        SignIn::Unknown,
        "a provider and a tool look alike"
    );
    assert_eq!(answer(Some(0), "docs  docs  stored"), SignIn::Unknown);
    assert_eq!(answer(Some(1), "[]"), SignIn::Unknown);
}

#[test]
fn setup_is_the_npm_package_and_providers_list_counts_credentials() {
    let fixture = Fixture::new();
    let setup = fixture.runtime.setup().unwrap();
    assert_eq!(
        setup.install,
        InstallMethod::NpmGlobal {
            package: "opencode-ai"
        }
    );
    assert_eq!(setup.sign_in.args, ["providers", "list"]);
    assert_eq!(setup.sign_in_command, "opencode auth login");
    assert!(
        !setup.sign_in_required,
        "free models work without a provider"
    );

    let answer = |exit_code: Option<i32>, stdout: &str| {
        (setup.sign_in.read)(&CommandOutcome {
            exit_code,
            stdout: stdout.to_owned(),
            ..CommandOutcome::default()
        })
    };
    let one = "\u{1b}[0m┌  Credentials ~/.local/share/opencode/auth.json\n│\n●  anthropic \u{1b}[90mapi\n│\n└  1 credentials\n";
    let none = "┌  Credentials C:/x/auth.json\n│\n└  \u{1b}[90m0 credentials\u{1b}[0m\n";
    assert_eq!(answer(Some(0), one), SignIn::SignedIn);
    assert_eq!(answer(Some(0), none), SignIn::SignedOut);
    assert_eq!(answer(Some(0), "something else"), SignIn::Unknown);
    assert_eq!(answer(Some(1), one), SignIn::Unknown);
}

// ---- Handshake ----

#[test]
fn ready_only_once_initialize_and_the_session_are_answered_and_the_cli_version_is_known() {
    let fixture = Fixture::new();
    let live = fixture.live(&[]);
    assert_eq!(fixture.runtime.identity().cli_version, None);

    let early = live
        .session
        .wait_ready(Duration::from_millis(10), &cid())
        .unwrap_err();
    assert_eq!(early.code(), "runtime.start_failed");
    assert!(early.message().contains("not ready"));

    live.reply(result(
        1,
        json!({"protocolVersion": 1, "agentInfo": {"name": "OpenCode", "version": "1.18.33"}}),
    ));
    assert!(
        live.session
            .wait_ready(Duration::from_millis(10), &cid())
            .is_err(),
        "a session is still to be opened"
    );
    assert_eq!(
        live.stdin()[1],
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": {"cwd": fixture.dir.path().to_string_lossy(), "mcpServers": []},
        })
    );
    live.reply(result(
        2,
        json!({"sessionId": SESSION, "configOptions": []}),
    ));

    live.session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap();
    assert_eq!(live.stdin().len(), 2, "no model: nothing else is asked");
    assert_eq!(
        fixture.runtime.identity().cli_version.as_deref(),
        Some("1.18.33")
    );
}

#[test]
fn the_configured_model_is_selected_before_the_session_is_ready() {
    let fixture = Fixture::new();
    let live = fixture.live(&[("model", " opencode/big-pickle ")]);
    live.reply(result(1, json!({"protocolVersion": 1})));
    live.reply(result(2, json!({"sessionId": SESSION})));

    assert_eq!(
        live.stdin()[2],
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "session/set_config_option",
            "params": {"sessionId": SESSION, "configId": "model", "value": "opencode/big-pickle"},
        })
    );
    assert!(
        live.session
            .wait_ready(Duration::from_millis(10), &cid())
            .is_err()
    );
    live.reply(result(3, json!({"configOptions": []})));
    live.session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap();
}

#[test]
fn an_unknown_model_is_an_invalid_config_with_the_cli_message() {
    let fixture = Fixture::new();
    let live = fixture.live(&[("model", "nonexistent/model")]);
    live.reply(result(1, json!({"protocolVersion": 1})));
    live.reply(result(2, json!({"sessionId": SESSION})));

    live.reply(failure(
        3,
        -32602,
        "Invalid params: model not found: nonexistent/model",
    ));

    let error = live
        .session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap_err();
    assert_eq!(error.code(), "runtime.invalid_config");
    assert_eq!(error.category(), ErrorCategory::User);
    assert!(
        error
            .message()
            .contains("model not found: nonexistent/model")
    );
    assert!(error.remediation().unwrap().contains("opencode models"));
}

/// What the CLI answers during the handshake, played by a test.
type Step = &'static dyn Fn(&Live);

#[test]
fn a_refused_handshake_step_is_a_start_failure_with_its_reason() {
    let cases: [(Step, &str); 5] = [
        (
            &|live| live.reply(failure(1, -32603, "Internal error: boom")),
            "OpenCode refused its initialization: Internal error: boom",
        ),
        (
            &|live| live.reply(result(1, json!({"protocolVersion": 2}))),
            "OpenCode speaks ACP version 2, not 1",
        ),
        (
            &|live| {
                live.reply(result(1, json!({"protocolVersion": 1})));
                live.reply(failure(2, -32000, "Authentication required"));
            },
            "OpenCode could not open a session: Authentication required",
        ),
        (
            &|live| {
                live.reply(result(1, json!({"protocolVersion": 1})));
                live.reply(result(2, json!({})));
            },
            "OpenCode opened a session without an id",
        ),
        (
            &|live| {
                live.reply(result(1, json!({"protocolVersion": 1})));
                live.reply(result(2, json!({"sessionId": SESSION})));
                live.reply(failure(3, -32603, "no providers"));
            },
            "OpenCode could not select the model \"m/x\": no providers",
        ),
    ];
    for (step, message) in cases {
        let fixture = Fixture::new();
        let live = fixture.live(&[("model", "m/x")]);

        step(&live);

        let error = live
            .session
            .wait_ready(Duration::from_secs(5), &cid())
            .unwrap_err();
        assert_eq!(error.code(), "runtime.start_failed");
        assert_eq!(error.message(), message);
        assert!(error.remediation().is_some());
    }
}

#[test]
fn an_exit_during_startup_explains_itself_with_the_code_and_the_last_stderr_line() {
    let fixture = Fixture::new();
    let live = fixture.live(&[]);
    let exit = ProcessExit {
        state: ProcessState::Crashed,
        exit_code: Some(1),
    };

    live.observer
        .on_output(OutputStream::Stderr, "error: unknown option '--x'");
    live.observer.on_output(OutputStream::Stderr, "");
    live.observer.on_exit(&exit);

    let error = live
        .session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap_err();
    assert_eq!(
        error.message(),
        "OpenCode exited during startup (exit code 1): error: unknown option '--x'"
    );
    assert_eq!(
        fixture.sink.events().last(),
        Some(&RuntimeEvent::Exited(Some(exit)))
    );
}

/// The process may end before it reads the initialize request: the start fails
/// the same way as an exit during the handshake, never as a write error.
#[test]
fn a_process_that_ends_at_launch_fails_the_start_with_its_reason_and_is_stopped() {
    let fixture = Fixture::new();
    *lock(&fixture.processes.dies_at_launch) = Some("error: unknown option '--x'");

    let error = fixture.start(&[]).err().unwrap();

    assert_eq!(error.code(), "runtime.start_failed");
    assert_eq!(
        error.message(),
        "OpenCode exited during startup (exit code 1): error: unknown option '--x'"
    );
    let (_, process) = fixture.processes.only();
    assert_eq!(*lock(&process.stops), [STOP_GRACE]);
}

// ---- Output and turns ----

#[test]
fn fragments_of_the_answer_are_lines_and_the_rest_comes_before_the_turn_end() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("hi", &cid()).unwrap();

    live.text("Hel");
    assert!(fixture.sink.stdout().is_empty(), "no line is complete yet");
    live.text("lo\nWor");
    live.text("ld\r\n\nlast");
    live.reply(update(SESSION, json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "thinking"}})));
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "usage_update", "used": 1}),
    ));
    assert_eq!(fixture.sink.stdout(), ["Hello", "World", ""]);
    live.end_turn();

    assert_eq!(fixture.sink.stdout(), ["Hello", "World", "", "last"]);
    let events = fixture.sink.events();
    assert_eq!(
        events.last(),
        Some(&RuntimeEvent::TurnEnded(TurnOutcome::Completed {
            result: Some("Hello\nWorld\r\n\nlast".to_owned()),
        })),
        "the unfinished line was reported before the turn ended"
    );
    assert_eq!(fixture.sink.turns().len(), 1);
}

#[test]
fn a_turn_that_said_nothing_completes_without_a_result() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("hi", &cid()).unwrap();

    live.end_turn();

    assert_eq!(
        fixture.sink.turns(),
        [TurnOutcome::Completed { result: None }]
    );
}

#[test]
fn a_prompt_is_one_text_block_in_the_opened_session_and_each_has_its_own_id() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);

    live.session.send("Say \"hi\"\nthen stop", &cid()).unwrap();
    let first = live.prompt_id();
    live.end_turn();
    live.session.send("again", &cid()).unwrap();

    assert_eq!(
        live.stdin()[2],
        json!({
            "jsonrpc": "2.0",
            "id": first,
            "method": "session/prompt",
            "params": {
                "sessionId": SESSION,
                "prompt": [{"type": "text", "text": "Say \"hi\"\nthen stop"}],
            },
        })
    );
    assert!(live.prompt_id() > first);
    assert_eq!(fixture.sink.turns().len(), 1, "the second turn is running");
}

#[test]
fn the_stop_reason_and_the_cli_errors_decide_how_a_turn_ends() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    let turns = [
        result(0, json!({"stopReason": "cancelled"})),
        result(0, json!({"stopReason": "max_tokens"})),
        result(0, json!({})),
        failure(0, -32603, "Internal error: model unavailable"),
    ];

    for mut response in turns {
        live.session.send("work", &cid()).unwrap();
        response["id"] = live.prompt_id().into();
        live.reply(response);
    }

    let failed = |kind, message: &str| TurnOutcome::Failed {
        cause: TurnFailure {
            kind,
            message: message.to_owned(),
        },
    };
    assert_eq!(
        fixture.sink.turns(),
        [
            failed(
                TurnFailureKind::Interrupted,
                "OpenCode cancelled the turn itself"
            ),
            failed(
                TurnFailureKind::RuntimeError,
                "OpenCode stopped the turn: max_tokens"
            ),
            failed(
                TurnFailureKind::RuntimeError,
                "OpenCode stopped the turn: unknown"
            ),
            failed(
                TurnFailureKind::RuntimeError,
                "Internal error: model unavailable"
            ),
        ]
    );
    assert_eq!(
        fixture.sink.stdout(),
        ["Turn failed: Internal error: model unavailable"]
    );
}

#[test]
fn an_input_during_a_turn_is_refused_until_the_turn_ends() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("first", &cid()).unwrap();

    let refused = live.session.send("second", &cid()).unwrap_err();

    assert_eq!(refused.code(), "runtime.turn_in_progress");
    assert_eq!(live.stdin().len(), 3, "the second input was not written");
    live.end_turn();
    live.session.send("second", &cid()).unwrap();
    assert_eq!(live.stdin().len(), 4);
}

#[test]
fn an_input_that_cannot_be_written_starts_no_turn() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    *lock(&live.process.ended) = Some(ProcessExit {
        state: ProcessState::Crashed,
        exit_code: Some(1),
    });

    let failed = live.session.send("lost", &cid()).unwrap_err();
    assert_eq!(failed.code(), "process.write_failed");

    *lock(&live.process.ended) = None;
    live.session
        .send("retry", &cid())
        .expect("the failed input left no turn behind");
}

#[test]
fn an_input_before_the_session_is_ready_is_refused() {
    let fixture = Fixture::new();
    let live = fixture.live(&[]);

    let error = live.session.send("too early", &cid()).unwrap_err();

    assert_eq!(error.code(), "runtime.send_failed");
    assert_eq!(live.stdin().len(), 1);
}

/// The next input can be sent from the subscriber of the turn's end.
#[test]
fn the_turn_is_released_before_its_end_is_reported() {
    struct Chaining {
        session: OnceLock<Arc<dyn RuntimeSession>>,
        sent: Mutex<Vec<Result<(), &'static str>>>,
    }
    impl RuntimeEventSink for Chaining {
        fn on_event(&self, event: RuntimeEvent) {
            if matches!(event, RuntimeEvent::TurnEnded(_)) {
                let sent = self.session.get().unwrap().send("next", &cid());
                lock(&self.sent).push(sent.map_err(|error| error.code()));
            }
        }
    }
    let fixture = Fixture::new();
    let sink = Arc::new(Chaining {
        session: OnceLock::new(),
        sent: Mutex::new(Vec::new()),
    });
    let session: Arc<dyn RuntimeSession> = Arc::from(
        fixture
            .runtime
            .start(fixture.request(&[]), sink.clone(), &cid())
            .unwrap(),
    );
    assert!(sink.session.set(session.clone()).is_ok());
    let (observer, process) = fixture.processes.only();
    let live = Live {
        session: Box::new(Forward(session)),
        observer,
        process,
    };
    live.reply(result(1, json!({"protocolVersion": 1})));
    live.reply(result(2, json!({"sessionId": SESSION})));
    live.session.send("first", &cid()).unwrap();

    live.end_turn();

    assert_eq!(*lock(&sink.sent), [Ok(())]);
    assert_eq!(live.stdin().len(), 4);
}

/// A session behind an `Arc`, for the test that needs to share it.
struct Forward(Arc<dyn RuntimeSession>);

impl RuntimeSession for Forward {
    fn process_id(&self) -> Option<ProcessId> {
        self.0.process_id()
    }

    fn wait_ready(&self, timeout: Duration, cid: &CorrelationId) -> Result<(), CortexError> {
        self.0.wait_ready(timeout, cid)
    }

    fn send(&self, input: &str, cid: &CorrelationId) -> Result<(), CortexError> {
        self.0.send(input, cid)
    }

    fn stop(&self, cid: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.0.stop(cid)
    }
}

#[test]
fn what_is_not_the_answer_of_the_opened_session_is_not_output() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("hi", &cid()).unwrap();

    live.reply(chunk("ses_other", "from a child session\n"));
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "tool_call", "title": "write"}),
    ));
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "image"}}),
    ));
    live.reply(json!({"jsonrpc": "2.0", "method": "some/notification", "params": {}}));
    live.reply(result(99, json!({"stopReason": "end_turn"})));
    live.observer.on_output(OutputStream::Stdout, "");
    live.observer.on_output(OutputStream::Stdout, "plain text");
    live.observer.on_output(OutputStream::Stdout, "42");
    live.observer.on_output(OutputStream::Stderr, "a warning");

    assert_eq!(
        fixture.sink.output(),
        [
            (OutputStream::Stdout, "plain text".to_owned()),
            (OutputStream::Stdout, "42".to_owned()),
            (OutputStream::Stderr, "a warning".to_owned()),
        ]
    );
    assert!(fixture.sink.turns().is_empty());
}

// ---- Activity ----

fn tool_started(call_id: &str, tool: ToolKind) -> RuntimeActivity {
    RuntimeActivity::ToolStarted {
        call_id: call_id.to_owned(),
        tool,
        detail: ToolDetail::default(),
    }
}

fn tool_called(
    call_id: &str,
    tool: ToolKind,
    name: Option<&str>,
    target: Option<&str>,
) -> RuntimeActivity {
    RuntimeActivity::ToolStarted {
        call_id: call_id.to_owned(),
        tool,
        detail: ToolDetail {
            name: name.map(str::to_owned),
            target: target.map(str::to_owned),
        },
    }
}

fn tool_finished(call_id: &str, succeeded: bool) -> RuntimeActivity {
    RuntimeActivity::ToolFinished {
        call_id: call_id.to_owned(),
        succeeded,
        output: None,
    }
}

fn execute(command: Option<&str>) -> ToolKind {
    ToolKind::Execute {
        command: command.map(str::to_owned),
    }
}

/// What a `session/update` of the opened session reports, as `parse` reads it.
fn activities_of(update_body: Value) -> Vec<RuntimeActivity> {
    match parse(&update(SESSION, update_body).to_string()) {
        Incoming::Activity {
            session_id,
            activities,
            command: _,
        } => {
            assert_eq!(session_id.as_deref(), Some(SESSION));
            activities
        }
        Incoming::Nothing => Vec::new(),
        other => panic!("an activity or nothing: {other:?}"),
    }
}

fn tool_call_update_body(call_id: &str, status: &str) -> Value {
    json!({"sessionUpdate": "tool_call_update", "toolCallId": call_id, "status": status})
}

impl RecordingSink {
    fn activities(&self) -> Vec<RuntimeActivity> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                RuntimeEvent::Activity(activity) => Some(activity),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn tool_calls_and_their_ends_are_reported_among_the_output_in_stream_order() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("run the tests", &cid()).unwrap();

    live.text("Reading\n");
    // As OpenCode 2 sends a call: announced, running with its input, ended.
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "tool_call", "toolCallId": "call_1", "title": "read",
            "kind": "read", "status": "pending", "rawInput": {}}),
    ));
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "call_1", "status": "in_progress",
            "kind": "read", "rawInput": {"filePath": "src/lib.rs"}}),
    ));
    live.reply(update(
        SESSION,
        tool_call_update_body("call_1", "completed"),
    ));
    live.text("Testing\n");
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "tool_call", "toolCallId": "call_2", "title": "bash",
            "kind": "execute", "status": "pending", "rawInput": {"command": "cargo test"}}),
    ));
    live.reply(update(SESSION, tool_call_update_body("call_2", "failed")));
    live.end_turn();

    let output = |text: &str| RuntimeEvent::Output {
        stream: OutputStream::Stdout,
        text: text.to_owned(),
    };
    assert_eq!(
        fixture.sink.events(),
        [
            output("Reading"),
            RuntimeEvent::Activity(tool_called("call_1", ToolKind::Read, Some("read"), None)),
            // The path came with the update, which reports the start again with it.
            RuntimeEvent::Activity(tool_called(
                "call_1",
                ToolKind::Read,
                None,
                Some("src/lib.rs")
            )),
            RuntimeEvent::Activity(tool_finished("call_1", true)),
            output("Testing"),
            RuntimeEvent::Activity(tool_called(
                "call_2",
                execute(Some("cargo test")),
                Some("bash"),
                None
            )),
            RuntimeEvent::Activity(tool_finished("call_2", false)),
            RuntimeEvent::TurnEnded(TurnOutcome::Completed {
                result: Some("Reading\nTesting\n".to_owned())
            }),
        ]
    );
}

#[test]
fn every_kind_of_tool_call_is_the_kind_of_work_it_does() {
    let kinds = [
        (Some("read"), Some(ToolKind::Read)),
        (Some("search"), Some(ToolKind::Search)),
        (Some("fetch"), Some(ToolKind::Fetch)),
        (Some("edit"), Some(ToolKind::Edit)),
        (Some("delete"), Some(ToolKind::Edit)),
        (Some("move"), Some(ToolKind::Edit)),
        (Some("execute"), Some(execute(None))),
        // The agent thinking is not a tool.
        (Some("think"), None),
        (Some("switch_mode"), Some(ToolKind::Other)),
        (Some("other"), Some(ToolKind::Other)),
        (Some("some_future_kind"), Some(ToolKind::Other)),
        (None, Some(ToolKind::Other)),
    ];
    for (kind, tool) in kinds {
        let mut body =
            json!({"sessionUpdate": "tool_call", "toolCallId": "call_1", "status": "pending"});
        if let Some(kind) = kind {
            body["kind"] = json!(kind);
        }
        let expected: Vec<_> = tool
            .map(|tool| tool_started("call_1", tool))
            .into_iter()
            .collect();
        assert_eq!(activities_of(body), expected, "{kind:?}");
    }
}

#[test]
fn a_command_is_known_only_when_the_tool_call_carries_it_as_text() {
    let call = |raw_input: Value| {
        json!({"sessionUpdate": "tool_call", "toolCallId": "call_1", "kind": "execute",
            "status": "pending", "rawInput": raw_input})
    };
    assert_eq!(
        activities_of(call(
            json!({"command": "npm test", "description": "Run tests"})
        )),
        [tool_started("call_1", execute(Some("npm test")))]
    );
    for raw_input in [
        json!({}),
        json!({"command": 3}),
        json!(null),
        json!("npm test"),
    ] {
        assert_eq!(
            activities_of(call(raw_input.clone())),
            [tool_started("call_1", execute(None))],
            "{raw_input}"
        );
    }
    let mut no_input = call(json!({}));
    no_input.as_object_mut().unwrap().remove("rawInput");
    assert_eq!(
        activities_of(no_input),
        [tool_started("call_1", execute(None))]
    );
    // The input that comes with `in_progress` starts nothing new here: only
    // the session knows whether that call lacked its command.
    assert!(
        activities_of(
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "call_1",
            "status": "in_progress", "kind": "execute", "rawInput": {"command": "npm test"}})
        )
        .is_empty()
    );
}

#[test]
fn a_shell_call_announced_without_its_command_is_started_again_once_with_it() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("run the tests", &cid()).unwrap();

    // OpenCode 2: announced with an empty input, the command comes after.
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "tool_call", "toolCallId": "call_1", "title": "bash",
            "kind": "execute", "status": "pending", "rawInput": {}}),
    ));
    let running = json!({"sessionUpdate": "tool_call_update", "toolCallId": "call_1",
        "status": "in_progress", "rawInput": {"command": "cargo test", "description": "Test"}});
    live.reply(update(SESSION, running.clone()));
    live.reply(update(SESSION, running));
    live.reply(update(
        SESSION,
        tool_call_update_body("call_1", "completed"),
    ));
    // A call announced with its command, and an update for a call never
    // announced, are not reported again.
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "tool_call", "toolCallId": "call_2", "kind": "execute",
            "status": "pending", "rawInput": {"command": "ls"}}),
    ));
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "call_2",
            "status": "in_progress", "rawInput": {"command": "ls"}}),
    ));
    live.reply(update(
        SESSION,
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "call_9",
            "status": "in_progress", "rawInput": {"command": "npm test"}}),
    ));
    live.end_turn();

    assert_eq!(
        fixture.sink.activities(),
        [
            tool_called("call_1", execute(None), Some("bash"), None),
            tool_started("call_1", execute(Some("cargo test"))),
            tool_finished("call_1", true),
            tool_started("call_2", execute(Some("ls"))),
        ]
    );
}

#[test]
fn a_tool_call_already_ended_when_announced_is_started_and_ended() {
    for (status, succeeded) in [("completed", true), ("failed", false)] {
        assert_eq!(
            activities_of(json!({"sessionUpdate": "tool_call", "toolCallId": "call_1",
                "kind": "edit", "status": status})),
            [
                tool_started("call_1", ToolKind::Edit),
                tool_finished("call_1", succeeded)
            ]
        );
    }
    for status in ["pending", "in_progress", "something_else"] {
        assert!(
            activities_of(tool_call_update_body("call_1", status)).is_empty(),
            "{status}"
        );
    }
}

#[test]
fn an_ended_tool_call_reports_the_text_it_came_back_with() {
    let ended = |extra: Value| {
        let mut body = tool_call_update_body("call_1", "completed");
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        activities_of(body)
    };
    let finished = |output: Option<&str>| RuntimeActivity::ToolFinished {
        call_id: "call_1".to_owned(),
        succeeded: true,
        output: output.map(str::to_owned),
    };
    assert_eq!(
        ended(
            json!({"content": [{"type": "content", "content": {"type": "text", "text": "3 passed"}}]})
        ),
        [finished(Some("3 passed"))]
    );
    assert_eq!(
        ended(json!({"rawOutput": {"output": "from raw"}})),
        [finished(Some("from raw"))]
    );
    assert_eq!(ended(json!({"rawOutput": {}})), [finished(None)]);
}

#[test]
fn a_plan_is_reported_whole_or_not_at_all() {
    use PlanStepStatus::{Completed, InProgress, Pending};
    let plan_body = |statuses: &[&str]| {
        let entries: Vec<Value> = statuses
            .iter()
            .map(|status| json!({"content": "Step", "priority": "medium", "status": status}))
            .collect();
        json!({"sessionUpdate": "plan", "entries": entries})
    };
    assert_eq!(
        activities_of(plan_body(&["completed", "in_progress", "pending"])),
        [RuntimeActivity::PlanUpdated {
            steps: vec![Completed, InProgress, Pending]
        }]
    );
    assert_eq!(
        activities_of(plan_body(&[])),
        [RuntimeActivity::PlanUpdated { steps: Vec::new() }]
    );
    assert!(activities_of(plan_body(&["completed", "someday"])).is_empty());
    for body in [
        json!({"sessionUpdate": "plan"}),
        json!({"sessionUpdate": "plan", "entries": "none"}),
        json!({"sessionUpdate": "plan", "entries": [{"content": "Step"}]}),
    ] {
        assert!(activities_of(body.clone()).is_empty(), "{body}");
    }
}

#[test]
fn a_malformed_update_reports_nothing_and_never_costs_the_output() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("work", &cid()).unwrap();

    live.text("before\n");
    for body in [
        json!({"sessionUpdate": "tool_call", "kind": "read"}),
        json!({"sessionUpdate": "tool_call", "toolCallId": 7, "kind": "read"}),
        json!({"sessionUpdate": "tool_call_update", "status": "completed"}),
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "call_1"}),
        json!({"sessionUpdate": "tool_call"}),
        json!({"sessionUpdate": "plan", "entries": [{"status": 4}]}),
        json!("tool_call"),
    ] {
        live.reply(update(SESSION, body));
    }
    // Another session's calls, and a notification with no session, are not ours.
    live.reply(update(
        "ses_other",
        json!({"sessionUpdate": "tool_call", "toolCallId": "call_9", "kind": "read"}),
    ));
    live.reply(
        json!({"jsonrpc": "2.0", "method": "session/update", "params": {"update":
        {"sessionUpdate": "tool_call", "toolCallId": "call_9", "kind": "read"}}}),
    );
    live.text("after\n");

    assert_eq!(fixture.sink.stdout(), ["before", "after"]);
    assert!(fixture.sink.activities().is_empty());
}

#[test]
fn a_denied_permission_is_reported_after_the_answer_is_written_and_only_when_denied() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("make a file", &cid()).unwrap();

    live.reply(permission_request(json!(0), all_options()));

    assert_eq!(live.stdin().last().unwrap()["id"], 0);
    assert_eq!(
        fixture.sink.events(),
        [
            RuntimeEvent::Output {
                stream: OutputStream::Stdout,
                text: "Denied edit: C:\\project\\hello.txt".to_owned()
            },
            RuntimeEvent::Activity(RuntimeActivity::PermissionDenied {
                call_id: Some("call_1".to_owned())
            }),
        ]
    );

    // With no reject option it is cancelled, which is a denial all the same.
    live.reply(permission_request(
        json!(1),
        json!([{"optionId": "once", "kind": "allow_once", "name": "Allow"}]),
    ));
    assert_eq!(
        fixture.sink.activities(),
        [
            RuntimeActivity::PermissionDenied {
                call_id: Some("call_1".to_owned())
            },
            RuntimeActivity::PermissionDenied {
                call_id: Some("call_1".to_owned())
            }
        ]
    );

    // Other requests are refused as unsupported: no permission was denied.
    live.reply(json!({"jsonrpc": "2.0", "id": 5, "method": "fs/read_text_file", "params": {}}));
    assert_eq!(fixture.sink.activities().len(), 2);

    // After an interrupt the outcome is ACP's cancellation, not a denial.
    live.session.interrupt(&cid()).unwrap();
    live.reply(permission_request(json!(2), all_options()));
    assert_eq!(fixture.sink.activities().len(), 2);
}

// ---- Interrupt ----

#[test]
fn interrupt_does_nothing_without_a_running_prompt() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);

    live.session.interrupt(&cid()).unwrap();

    assert_eq!(live.stdin().len(), 2, "nothing was written");
}

#[test]
fn interrupt_cancels_the_prompt_and_the_turn_ends_when_the_cli_says_so() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("long work", &cid()).unwrap();
    live.text("partial");

    live.session.interrupt(&cid()).unwrap();

    assert_eq!(
        live.stdin().last().unwrap(),
        &json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": SESSION}}),
        "a notification: it has no id"
    );
    assert!(fixture.sink.turns().is_empty(), "the CLI reports the end");
    live.reply(result(live.prompt_id(), json!({"stopReason": "cancelled"})));
    assert!(matches!(
        fixture.sink.turns().as_slice(),
        [TurnOutcome::Failed { cause }] if cause.kind == TurnFailureKind::Interrupted
    ));
    assert_eq!(fixture.sink.stdout(), ["partial"]);
    live.session.send("next", &cid()).unwrap();
}

#[test]
fn interrupt_after_the_session_ended_or_with_a_closed_pipe_is_a_structured_error() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("work", &cid()).unwrap();
    *lock(&live.process.ended) = Some(ProcessExit {
        state: ProcessState::Crashed,
        exit_code: Some(1),
    });

    let unwritten = live.session.interrupt(&cid()).unwrap_err();
    assert_eq!(unwritten.code(), "runtime.interrupt_failed");

    live.observer.on_exit(&ProcessExit {
        state: ProcessState::Crashed,
        exit_code: Some(1),
    });
    let ended = live.session.interrupt(&cid()).unwrap_err();
    assert_eq!(ended.code(), "runtime.interrupt_failed");
    assert!(ended.message().contains("ended"));
}

// ---- Permissions and other requests of the CLI ----

#[test]
fn a_permission_request_is_rejected_at_once_and_the_user_is_told() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("make a file", &cid()).unwrap();

    live.reply(permission_request(json!(0), all_options()));

    assert_eq!(
        live.stdin().last().unwrap(),
        &json!({"jsonrpc": "2.0", "id": 0, "result": {"outcome": {"outcome": "selected", "optionId": "reject"}}})
    );
    assert_eq!(
        fixture.sink.stdout(),
        ["Denied edit: C:\\project\\hello.txt"]
    );
    live.end_turn();
    assert!(matches!(
        fixture.sink.turns().as_slice(),
        [TurnOutcome::Completed { .. }]
    ));
}

#[test]
fn opencode_2_cancelling_the_turn_after_a_rejection_needs_the_user_and_says_who_ended_it() {
    // What OpenCode 2.0.31 did: an edit asked over ACP, the rejection, then
    // `cancelled` with no interrupt from Cortex.
    let fixture = v2_fixture();
    let live = fixture.live(&[]);
    live.reply(result(
        1,
        json!({"protocolVersion": 1, "agentInfo": {"name": "OpenCode", "version": "2.0.31"}}),
    ));
    live.reply(result(2, json!({"sessionId": SESSION})));
    live.session
        .wait_ready(Duration::from_secs(5), &cid())
        .unwrap();
    live.session.send("make a file", &cid()).unwrap();

    live.text("I'll create the file as requested.\n");
    live.reply(permission_request(json!(0), all_options()));
    live.reply(result(
        live.prompt_id(),
        json!({"stopReason": "cancelled", "usage": {}}),
    ));

    assert_eq!(
        live.stdin().last().unwrap(),
        &json!({"jsonrpc": "2.0", "id": 0, "result": {"outcome": {"outcome": "selected", "optionId": "reject"}}})
    );
    assert_eq!(
        fixture.sink.stdout(),
        [
            "I'll create the file as requested.",
            "Denied edit: C:\\project\\hello.txt"
        ]
    );
    assert_eq!(
        fixture.sink.turns(),
        [TurnOutcome::Failed {
            cause: TurnFailure {
                kind: TurnFailureKind::Interrupted,
                message: "OpenCode cancelled the turn itself".to_owned(),
            },
        }]
    );
}

#[test]
fn the_id_of_a_request_is_answered_as_it_came_and_reject_always_is_the_fallback() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);

    live.reply(permission_request(
        json!("perm-7"),
        json!([
            {"optionId": "once", "kind": "allow_once", "name": "Allow"},
            {"optionId": "never", "kind": "reject_always", "name": "Never"},
        ]),
    ));

    assert_eq!(
        live.stdin().last().unwrap(),
        &json!({"jsonrpc": "2.0", "id": "perm-7", "result": {"outcome": {"outcome": "selected", "optionId": "never"}}})
    );
}

#[test]
fn without_a_reject_option_the_outcome_is_cancelled() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);

    live.reply(permission_request(
        json!(3),
        json!([{"optionId": "once", "kind": "allow_once", "name": "Allow"}]),
    ));

    assert_eq!(
        live.stdin().last().unwrap(),
        &json!({"jsonrpc": "2.0", "id": 3, "result": {"outcome": {"outcome": "cancelled"}}})
    );
    assert_eq!(fixture.sink.stdout().len(), 1, "it was denied all the same");
}

#[test]
fn a_permission_request_after_an_interrupt_is_cancelled_without_a_denial() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("work", &cid()).unwrap();
    live.session.interrupt(&cid()).unwrap();

    live.reply(permission_request(json!(1), all_options()));

    assert_eq!(
        live.stdin().last().unwrap(),
        &json!({"jsonrpc": "2.0", "id": 1, "result": {"outcome": {"outcome": "cancelled"}}})
    );
    assert!(fixture.sink.stdout().is_empty());
}

#[test]
fn any_other_request_of_the_cli_is_not_supported() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);

    for (id, method) in [
        (5, "fs/read_text_file"),
        (6, "terminal/create"),
        (7, "x/unknown"),
    ] {
        live.reply(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {"path": "a"}}));

        assert_eq!(
            live.stdin().last().unwrap(),
            &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not supported"}})
        );
    }
    assert!(fixture.sink.output().is_empty());
}

// ---- End of the session ----

#[test]
fn stopping_closes_stdin_with_a_grace_period_through_the_process_manager() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);

    let exit = live.session.stop(&cid()).unwrap();

    assert_eq!(exit.unwrap().state, ProcessState::Exited);
    assert_eq!(*lock(&live.process.stops), [STOP_GRACE]);
    assert_eq!(live.session.process_id().unwrap().as_str(), "process-1");
}

/// QA-005: a start cut short ends the process after the short grace.
#[test]
fn aborting_a_start_ends_the_process_after_the_short_grace() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);

    let exit = live.session.abort(&cid()).unwrap();

    assert_eq!(exit.unwrap().state, ProcessState::Exited);
    assert_eq!(*lock(&live.process.stops), [ABORT_GRACE]);
}

#[test]
fn when_the_process_exits_mid_turn_the_rest_is_reported_and_the_exit_is_last() {
    let fixture = Fixture::new();
    let live = fixture.ready(&[]);
    live.session.send("work", &cid()).unwrap();
    live.text("done th");
    let exit = ProcessExit {
        state: ProcessState::Crashed,
        exit_code: Some(1),
    };

    live.observer.on_exit(&exit);

    let events = fixture.sink.events();
    assert_eq!(
        events,
        [
            RuntimeEvent::Output {
                stream: OutputStream::Stdout,
                text: "done th".to_owned(),
            },
            RuntimeEvent::Exited(Some(exit)),
        ],
        "no TurnEnded: the end of the session says it"
    );
    assert_eq!(
        live.session.send("late", &cid()).unwrap_err().code(),
        "runtime.send_failed"
    );
    live.reply(result(live.prompt_id(), json!({"stopReason": "end_turn"})));
    assert_eq!(fixture.sink.events().len(), 2, "nothing follows the exit");
}

// ---- Protocol translation ----

#[test]
fn parse_tells_responses_updates_requests_and_noise_apart() {
    assert_eq!(
        parse(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#),
        Incoming::Response {
            id: 3,
            outcome: Ok(json!({"stopReason": "end_turn"})),
        }
    );
    assert_eq!(
        parse(r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32603,"message":"boom"}}"#),
        Incoming::Response {
            id: 4,
            outcome: Err(RpcError {
                code: -32603,
                message: "boom".to_owned(),
            }),
        }
    );
    assert_eq!(
        parse(r#"{"jsonrpc":"2.0","id":4,"error":{}}"#),
        Incoming::Response {
            id: 4,
            outcome: Err(RpcError {
                code: 0,
                message: "no reason given".to_owned(),
            }),
        }
    );
    assert_eq!(
        parse(&chunk("s", "hi").to_string()),
        Incoming::AgentText {
            session_id: Some("s".to_owned()),
            text: "hi".to_owned(),
        }
    );
    assert_eq!(
        parse(r#"{"jsonrpc":"2.0","id":"x","method":"fs/read_text_file","params":{"a":1}}"#),
        Incoming::AgentRequest {
            id: json!("x"),
            method: "fs/read_text_file".to_owned(),
            params: json!({"a": 1}),
        }
    );
    assert_eq!(
        parse(r#"{"jsonrpc":"2.0","method":"other"}"#),
        Incoming::Nothing
    );
    assert_eq!(
        parse(r#"{"jsonrpc":"2.0","id":"s","result":{}}"#),
        Incoming::Nothing
    );
    assert_eq!(parse("  "), Incoming::Nothing);
    assert_eq!(parse("not json"), Incoming::Unparsed);
    assert_eq!(parse("[1]"), Incoming::Unparsed);
    assert_eq!(parse(r#"{"hello":1}"#), Incoming::Unparsed);
}

#[test]
fn take_lines_keeps_the_unfinished_rest() {
    let mut buffer = String::new();

    assert_eq!(take_lines(&mut buffer, "a"), Vec::<String>::new());
    assert_eq!(take_lines(&mut buffer, "b\nc\r"), ["ab"]);
    assert_eq!(take_lines(&mut buffer, "\n\n\nd"), ["c", "", ""]);
    assert_eq!(buffer, "d");
    assert_eq!(take_lines(&mut buffer, "\n"), ["d"]);
    assert_eq!(buffer, "");
}

#[test]
fn the_denial_line_names_what_was_asked() {
    let line = |tool_call| denied_line(&tool_call);

    assert_eq!(
        line(json!({"kind": "execute", "title": "rm -rf x"})),
        "Denied execute: rm -rf x"
    );
    assert_eq!(line(json!({"title": "write"})), "Denied: write");
    assert_eq!(line(json!({"kind": "fetch"})), "Denied fetch");
    assert_eq!(line(json!({})), "Denied: a request for approval");
}

// ---- The contract suite ----

/// A Process Manager double that behaves like OpenCode where the contract
/// looks: it answers the handshake, ends a prompt as the harness scripts it,
/// answers a cancel, ends its process when asked and reports every exit to the
/// observer before `stop` returns.
#[derive(Default)]
struct ScriptedProcesses {
    launched: Mutex<Vec<Arc<ScriptedProcess>>>,
    owners: Mutex<Vec<ProcessOwner>>,
    /// How prompts end, for the processes launched and the ones to come.
    script: Arc<Mutex<Option<TurnScript>>>,
    /// Processes launched from now on end at once, like a bad flag.
    dies_at_launch: AtomicBool,
    /// Where a process launched in a pseudoconsole goes (see `FakeProcesses`).
    console: FakeProcessPort,
}

struct ScriptedProcess {
    observer: Arc<dyn ProcessObserver>,
    exit: Mutex<Option<ProcessExit>>,
    script: Arc<Mutex<Option<TurnScript>>>,
    /// The prompt that runs until it is cancelled.
    held: Mutex<Option<u64>>,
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

    fn say(&self, message: &Value) {
        self.observer
            .on_output(OutputStream::Stdout, &message.to_string());
    }
}

impl ProcessPort for ScriptedProcesses {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        if matches!(spec.io, ProcessIo::PseudoConsole(_)) {
            return self.console.spawn(spec, observer, correlation_id);
        }
        let environment = spec
            .environment
            .iter()
            .map(|var| (var.name.clone(), var.value.expose().to_owned()))
            .collect();
        let process = Arc::new(ScriptedProcess {
            observer,
            exit: Mutex::new(None),
            script: self.script.clone(),
            held: Mutex::new(None),
            environment,
        });
        lock(&self.owners).push(spec.owner);
        if self.dies_at_launch.load(Ordering::SeqCst) {
            process
                .observer
                .on_output(OutputStream::Stderr, "error: unknown option");
            process.end(ProcessState::Crashed, 1);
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
        let message: Value = serde_json::from_slice(data).expect("the adapter writes JSON lines");
        let id = message["id"].as_u64().unwrap_or_default();
        let process = &self.process;
        match message["method"].as_str() {
            Some("initialize") => process.say(&result(
                id,
                json!({"protocolVersion": 1, "agentInfo": {"name": "OpenCode", "version": "9.9.9"}}),
            )),
            Some("session/new") => process.say(&result(id, json!({"sessionId": "ses_contract"}))),
            Some("session/set_config_option") => {
                process.say(&result(id, json!({"configOptions": []})));
            }
            Some("session/prompt") => {
                let script = lock(&process.script).unwrap_or(TurnScript::Complete);
                match script {
                    TurnScript::Complete => {
                        process.say(&chunk("ses_contract", "Hello\nwor"));
                        process.say(&chunk("ses_contract", "ld"));
                        process.say(&result(id, json!({"stopReason": "end_turn"})));
                    }
                    TurnScript::Fail => {
                        process.say(&failure(id, -32603, "Internal error: scripted failure"));
                    }
                    TurnScript::Hold => *lock(&process.held) = Some(id),
                }
            }
            Some("session/cancel") => {
                let held = lock(&process.held).take();
                if let Some(id) = held {
                    process.say(&result(id, json!({"stopReason": "cancelled"})));
                }
            }
            other => panic!("the adapter wrote an unexpected message: {other:?}"),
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
        Ok(self.process.end(ProcessState::Exited, 0))
    }
}

/// The adapter over the scripted Process Manager, for the contract suite.
struct OpenCodeHarness {
    runtime: OpenCodeRuntime,
    processes: Arc<ScriptedProcesses>,
    /// Holds the fake executable and serves as the project directory.
    dir: tempfile::TempDir,
}

impl OpenCodeHarness {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("Open Code ")
            .tempdir()
            .unwrap();
        let executable = dir.path().join(EXECUTABLE);
        fs::write(&executable, b"").unwrap();
        let processes = Arc::new(ScriptedProcesses::default());
        processes.console.set_exit(FakeExit::Hang);
        Self {
            runtime: OpenCodeRuntime::new(processes.clone(), Some(executable)),
            processes,
            dir,
        }
    }
}

impl RuntimeContractHarness for OpenCodeHarness {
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

    fn launched_owners(&self) -> Option<Vec<ProcessOwner>> {
        Some(lock(&self.processes.owners).clone())
    }

    fn live_processes(&self) -> usize {
        lock(&self.processes.launched)
            .iter()
            .filter(|process| process.is_alive())
            .count()
            + self.processes.console.alive()
    }

    fn console_size(&self) -> TerminalSize {
        self.processes
            .console
            .console_size()
            .expect("a terminal session was started")
    }

    fn fail_next_start(&self) {
        self.processes.dies_at_launch.store(true, Ordering::SeqCst);
    }

    fn crash_latest_session(&self) {
        if self.processes.console.alive() > 0 {
            self.processes.console.crash_latest(1);
            return;
        }
        let launched = lock(&self.processes.launched);
        launched
            .last()
            .expect("a session was started")
            .end(ProcessState::Crashed, 1);
    }

    fn set_turns(&self, script: TurnScript) {
        *lock(&self.processes.script) = Some(script);
    }

    fn without_executable(&self) -> Option<Box<dyn AgentRuntime>> {
        Some(Box::new(OpenCodeRuntime::new(
            self.processes.clone(),
            Some(self.dir.path().join("missing").join(EXECUTABLE)),
        )))
    }
}

#[test]
fn the_adapter_satisfies_the_runtime_contract() {
    runtime_contract::run(OpenCodeHarness::new);
}

#[test]
fn the_adapter_declares_only_what_the_integration_provides() {
    let fixture = Fixture::new();

    let capabilities = fixture.runtime.capabilities();

    assert_eq!(
        capabilities.declared(),
        [
            "interactive_terminal",
            "interrupt",
            "streaming",
            "turn_completion",
            "skills",
            "context_handoff"
        ]
    );
    assert_eq!(
        capabilities.process_strategy,
        cortex_domain::runtime::ProcessStrategy::Persistent
    );
    let models = fixture.runtime.models();
    assert!(models.selectable);
    assert!(models.hint.unwrap().contains("opencode/big-pickle"));
    let identity = fixture.runtime.identity();
    assert_eq!(identity.display_name, "OpenCode");
    assert_eq!(identity.adapter_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(fixture.runtime.contract_version(), RUNTIME_CONTRACT_VERSION);
}

/// A permission request whose line was cut (the Process Manager keeps the
/// start of a very long line) is still refused, so the turn goes on.
#[test]
fn a_truncated_permission_request_is_still_answered_with_a_refusal() {
    let cut = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"session/request_permission\",\"params\":{{\"toolCall\":{{\"rawInput\":{{\"content\":\"{}",
        "x".repeat(4096)
    );

    let Incoming::AgentRequest { id, method, params } = parse(&cut) else {
        panic!("a cut request is still a request");
    };
    let (answer, denied) = answer_request(&id, &method, &params, false);

    assert_eq!(id, json!(7));
    assert_eq!(method, "session/request_permission");
    assert_eq!(
        answer,
        json!({"jsonrpc": "2.0", "id": 7, "result": {"outcome": {"outcome": "cancelled"}}})
    );
    assert_eq!(denied.as_deref(), Some("Denied: a request for approval"));
    let other = "{\"jsonrpc\":\"2.0\",\"id\":\"r-1\",\"method\":\"fs/write_text_file\",\"params\":{\"content\":\"xx";
    let Incoming::AgentRequest { id, method, .. } = parse(other) else {
        panic!("a cut request is still a request");
    };
    assert_eq!((id, method.as_str()), (json!("r-1"), "fs/write_text_file"));
    assert!(matches!(
        parse("{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"x"),
        Incoming::Unparsed
    ));
    assert!(matches!(parse("not json at all"), Incoming::Unparsed));
}

/// The output of `opencode models` as the CLI prints it, with a warning line
/// that is not a model name.
#[test]
fn the_model_list_keeps_only_the_provider_model_names() {
    let outcome = CommandOutcome {
        exit_code: Some(0),
        stdout: "opencode/beam-free\nopencode/big-pickle\n\nWarning: update check failed\nopencode/space-bunny-free\n".to_owned(),
        ..CommandOutcome::default()
    };

    assert_eq!(
        read_models(&outcome),
        [
            "opencode/beam-free",
            "opencode/big-pickle",
            "opencode/space-bunny-free"
        ]
    );
}
