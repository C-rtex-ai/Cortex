use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;

use cortex_domain::ids::{AgentId, SessionId};
use cortex_domain::process::ProcessState;
use cortex_domain::testing::SequentialIds;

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
        let entries: BTreeMap<String, String> = config
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        RuntimeStartRequest {
            session_id: SessionId::from_string("session-1"),
            agent_id: AgentId::from_string("agent-1"),
            working_dir: self.dir.path().to_path_buf(),
            config: AgentConfig::parse(entries, &cid()).unwrap(),
        }
    }

    fn start(&self, config: &[(&str, &str)]) -> Result<Box<dyn RuntimeSession>, CortexError> {
        self.runtime
            .start(self.request(config), self.sink.clone(), &cid())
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
    assert_eq!(spec.working_dir, fixture.dir.path());
    assert_eq!(spec.owner.session_id.as_str(), "session-1");
    assert_eq!(spec.owner.agent_id.as_str(), "agent-1");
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
            RuntimeEvent::Exited(_) => panic!("no exit happened"),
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
