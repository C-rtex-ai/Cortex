//! The basic control of Agents through the real composition root (TODO S5):
//! the process limit from the configuration, the boot recovery after a Cortex
//! that did not shut down, and the runtime contract version. The runtime is
//! the fake one.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use cortex_application::{Agent, AgentState, CreateAgentRequest, InteractionMode, Project};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::error::CortexError;
use cortex_domain::ids::{CorrelationId, RuntimeId};
use cortex_domain::runtime::{
    AgentRuntime, HealthReport, RUNTIME_CONTRACT_VERSION, RuntimeEventSink, RuntimeIdentity,
    RuntimeSession, RuntimeStartRequest,
};
use cortex_domain::testing::FakeRuntime;
use serde_json::{Value, json};

const RUNTIME: &str = "test-runtime";

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    /// The data directory, with a configuration that turns the MCP server off
    /// unless the test wrote its own: its port is a shared resource, and these
    /// tests are not about it.
    fn data_dir(&self) -> PathBuf {
        let dir = self.root.path().join("Cortex Data");
        fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.json");
        if !config.exists() {
            fs::write(
                &config,
                r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
            )
            .unwrap();
        }
        dir
    }

    fn options(&self) -> BootOptions {
        BootOptions {
            data_dir: Some(self.data_dir()),
        }
    }

    fn project_dir(&self) -> PathBuf {
        let dir = self.root.path().join("My Project");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn boot(&self, fake: &Arc<FakeRuntime>) -> RunningCore {
        let fake = Arc::clone(fake);
        start_with(self.options(), move |_| vec![fake as Arc<dyn AgentRuntime>]).unwrap()
    }

    /// The structured log records with `event`, oldest first.
    fn logged(&self, event: &str) -> Vec<Value> {
        fs::read_to_string(self.data_dir().join("logs").join("cortex.log"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|record| record["event"] == event)
            .collect()
    }
}

fn create_agent(core: &RunningCore, project: &Project, runtime_id: &str, name: &str) -> Agent {
    core.api()
        .create_agent(CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: runtime_id.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap()
}

#[test]
fn a_cortex_that_did_not_shut_down_leaves_its_active_agents_crashed_with_the_cause() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let core = setup.boot(&fake);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let running = create_agent(&core, &project, RUNTIME, "Running");
    let idle = create_agent(&core, &project, RUNTIME, "Idle");
    core.api().start_agent(running.agent_id()).unwrap();
    // A crash: nothing is stopped and nothing is persisted but the states.
    drop(core);

    let rebooted = setup.boot(&fake);

    let crashed = rebooted.api().get_agent(running.agent_id()).unwrap();
    assert_eq!(crashed.state(), AgentState::Crashed);
    let failure = crashed.last_failure().unwrap();
    assert_eq!(failure.code(), "recovery.cortex_restart");
    assert_eq!(
        failure.message(),
        "Cortex ended while the agent was READY and its runtime process did not survive"
    );
    assert_eq!(
        rebooted.api().get_agent(idle.agent_id()).unwrap(),
        idle,
        "an agent that was not active is left alone"
    );
    assert_eq!(
        rebooted
            .api()
            .start_agent(running.agent_id())
            .unwrap()
            .state(),
        AgentState::Ready,
        "a crashed agent can start again"
    );
    rebooted.shutdown().unwrap();

    // The recovery is idempotent: another boot changes nothing more.
    let third = setup.boot(&fake);
    let restopped = third.api().get_agent(running.agent_id()).unwrap();
    assert_eq!(restopped.state(), AgentState::Stopped);
    third.shutdown().unwrap();
    let counts: Vec<_> = setup
        .logged("recovery.completed")
        .iter()
        .map(|record| record["fields"]["agents_crashed"].clone())
        .collect();
    assert_eq!(counts, [json!(0), json!(1), json!(0)]);
}

#[test]
fn recovering_twice_in_a_row_gives_the_same_state() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let core = setup.boot(&fake);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let agent = create_agent(&core, &project, RUNTIME, "Running");
    core.api().start_agent(agent.agent_id()).unwrap();
    drop(core);

    let second = setup.boot(&fake);
    let after_first_recovery = second.api().get_agent(agent.agent_id()).unwrap();
    drop(second);
    let third = setup.boot(&fake);

    assert_eq!(after_first_recovery.state(), AgentState::Crashed);
    assert_eq!(
        third.api().get_agent(agent.agent_id()).unwrap(),
        after_first_recovery
    );
    third.shutdown().unwrap();
}

/// A record whose process is gone is dropped at boot: nothing is killed and
/// the file is rewritten empty.
#[cfg(windows)]
#[test]
fn a_process_record_of_a_dead_process_is_cleaned_at_boot() {
    let setup = Setup::new();
    let mut gone = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "exit 0"])
        .spawn()
        .unwrap();
    let pid = gone.id();
    gone.wait().unwrap();
    drop(gone);
    let records = setup.data_dir().join("processes.json");
    fs::write(
        &records,
        json!({
            "schema_version": 1,
            "processes": [{
                "process_id": "process-1",
                "session_id": "session-1",
                "agent_id": "agent-1",
                "pid": pid,
                "os_created": 1,
                "executable": "C:\\Gone\\claude.exe",
                "started_at": 1_000,
            }],
        })
        .to_string(),
    )
    .unwrap();

    let core = setup.boot(&Arc::new(FakeRuntime::new(RUNTIME)));

    let after: Value = serde_json::from_str(&fs::read_to_string(&records).unwrap()).unwrap();
    assert_eq!(after, json!({"schema_version": 1, "processes": []}));
    let completed = setup.logged("recovery.completed");
    assert_eq!(completed[0]["fields"]["process_records_dropped"], 1);
    assert_eq!(completed[0]["fields"]["orphans_terminated"], 0);
    core.shutdown().unwrap();
}

/// A Cortex killed between the write of a record and its rename leaves the
/// temporary file behind (I11): the next boot removes it, logs it and leaves
/// everything else alone.
#[test]
fn a_partial_write_left_by_a_killed_cortex_is_removed_at_boot() {
    let setup = Setup::new();
    let dir = setup.data_dir();
    let partial_name = ".agents.json.01a1503f-685a-7502-b896-25ba0ca34a4c.tmp";
    let partial = dir.join(partial_name);
    let unrelated = dir.join(".notes.tmp");
    fs::write(&partial, "{ half a record").unwrap();
    fs::write(&unrelated, "mine").unwrap();

    let core = setup.boot(&Arc::new(FakeRuntime::new(RUNTIME)));

    assert!(!partial.exists(), "the leftover of the cut write is gone");
    assert_eq!(fs::read_to_string(&unrelated).unwrap(), "mine");
    let removed = setup.logged("storage.partial_write_removed");
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0]["fields"]["file"], partial_name);
    core.shutdown().unwrap();
}

/// The workspace history is written to the default data directory, which
/// another instance may own: its temporary files are not this boot's to judge.
#[test]
fn the_temporary_file_of_the_workspace_history_is_left_alone() {
    let setup = Setup::new();
    let history = setup
        .data_dir()
        .join(".workspaces.json.01a1503f-685a-7502-b896-25ba0ca34a4c.tmp");
    fs::write(&history, "in flight").unwrap();

    let core = setup.boot(&Arc::new(FakeRuntime::new(RUNTIME)));

    assert_eq!(fs::read_to_string(&history).unwrap(), "in flight");
    assert!(setup.logged("storage.partial_write_removed").is_empty());
    core.shutdown().unwrap();
}

/// I12: a leftover that cannot be removed (here: held open by another program)
/// is logged and never stops the start.
#[cfg(windows)]
#[test]
fn a_partial_write_that_cannot_be_removed_never_stops_the_boot() {
    use std::os::windows::fs::OpenOptionsExt;

    let setup = Setup::new();
    let name = ".agents.json.01a1503f-685a-7502-b896-25ba0ca34a4c.tmp";
    let held = setup.data_dir().join(name);
    fs::write(&held, "{ half a record").unwrap();
    // Shared for reading and writing but not for deleting: Windows refuses to
    // delete the file while this handle lives.
    let _handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(&held)
        .unwrap();

    let core = setup.boot(&Arc::new(FakeRuntime::new(RUNTIME)));

    assert!(held.exists(), "the file could not be removed");
    let failed = setup.logged("storage.partial_write_not_removed");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["fields"]["file"], name);
    core.shutdown().unwrap();
}

#[test]
fn a_process_record_that_cannot_be_read_stops_the_boot_and_frees_the_data_directory() {
    let setup = Setup::new();
    let records = setup.data_dir().join("processes.json");
    fs::write(&records, "{ not json").unwrap();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let runtime = Arc::clone(&fake);

    let error: CortexError = start_with(setup.options(), move |_| {
        vec![runtime as Arc<dyn AgentRuntime>]
    })
    .err()
    .expect("the boot stops");

    assert_eq!(error.code(), "storage.corrupt_record");
    assert!(error.remediation().is_some());
    assert_eq!(fs::read_to_string(&records).unwrap(), "{ not json");
    fs::remove_file(&records).unwrap();
    setup.boot(&fake).shutdown().unwrap();
}

#[test]
fn the_process_limit_comes_from_the_configuration() {
    let setup = Setup::new();
    fs::write(
        setup.data_dir().join("config.json"),
        json!({
            "schema_version": 1,
            "resources": {"max_active_processes": 1},
            "mcp": {"enabled": false}
        })
        .to_string(),
    )
    .unwrap();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let core = setup.boot(&fake);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let first = create_agent(&core, &project, RUNTIME, "First");
    let second = create_agent(&core, &project, RUNTIME, "Second");
    core.api().start_agent(first.agent_id()).unwrap();

    let refused = core.api().start_agent(second.agent_id()).unwrap_err();

    assert_eq!(refused.code(), "resource.limit_reached");
    assert_eq!(core.api().get_agent(second.agent_id()).unwrap(), second);
    core.api().stop_agent(first.agent_id()).unwrap();
    assert_eq!(
        core.api().start_agent(second.agent_id()).unwrap().state(),
        AgentState::Ready,
        "the slot of the stopped agent is free"
    );
    core.shutdown().unwrap();
    assert_eq!(fake.running(), 0);
}

/// Declares another version of the runtime contract than the Core implements.
struct FromTheFuture(FakeRuntime);

impl AgentRuntime for FromTheFuture {
    fn runtime_id(&self) -> &RuntimeId {
        self.0.runtime_id()
    }

    fn contract_version(&self) -> u32 {
        RUNTIME_CONTRACT_VERSION + 1
    }

    fn identity(&self) -> RuntimeIdentity {
        self.0.identity()
    }

    fn health(&self, correlation_id: &CorrelationId) -> Result<HealthReport, CortexError> {
        self.0.health(correlation_id)
    }

    fn start(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        self.0.start(request, events, correlation_id)
    }
}

#[test]
fn an_adapter_of_another_contract_version_is_skipped_and_the_core_still_starts() {
    let setup = Setup::new();
    let supported = Arc::new(FakeRuntime::new(RUNTIME));
    let adapters: Vec<Arc<dyn AgentRuntime>> = vec![
        Arc::new(FromTheFuture(FakeRuntime::new("future-runtime"))),
        Arc::clone(&supported) as Arc<dyn AgentRuntime>,
    ];

    let core = start_with(setup.options(), move |_| adapters).unwrap();

    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    create_agent(&core, &project, RUNTIME, "Supported");
    let refused = core
        .api()
        .create_agent(CreateAgentRequest {
            display_name: "Future".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: "future-runtime".to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap_err();
    assert_eq!(refused.code(), "agent.runtime_not_registered");
    let skipped = setup.logged("runtime.contract_unsupported");
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0]["fields"]["runtime_id"], "future-runtime");
    assert_eq!(
        skipped[0]["fields"]["contract_version"],
        RUNTIME_CONTRACT_VERSION + 1
    );
    core.shutdown().unwrap();
}

/// A repeated start of a running Agent is the idempotent answer, not a failed
/// validation; once it is stopped, the validations apply again.
#[test]
fn a_duplicate_start_of_a_running_agent_does_not_depend_on_its_project_folder() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let core = setup.boot(&fake);
    let project_dir = setup.project_dir();
    let project = core.api().create_project("Demo", &project_dir).unwrap();
    let agent = create_agent(&core, &project, RUNTIME, "Running");
    core.api().start_agent(agent.agent_id()).unwrap();
    fs::remove_dir(&project_dir).unwrap();

    let again = core.api().start_agent(agent.agent_id()).unwrap();

    assert_eq!(again.state(), AgentState::Ready);
    assert_eq!(fake.sessions().len(), 1);
    core.api().stop_agent(agent.agent_id()).unwrap();
    let refused = core.api().start_agent(agent.agent_id()).unwrap_err();
    assert_eq!(refused.code(), "project.invalid_root");
    core.shutdown().unwrap();
}

/// A runtime whose session is a real, long-lived system process that ignores
/// the cooperative stop: only the forced end of its tree after the grace
/// period ends it. It goes through the production Process Manager.
#[cfg(windows)]
mod real_processes {
    use std::process::Command;
    use std::sync::{Condvar, Mutex};
    use std::time::{Duration, Instant};

    use cortex_application::{SessionId, TerminalSize};
    use cortex_domain::ids::ProcessId;
    use cortex_domain::ports::{ProcessHandle, ProcessObserver, ProcessPort};
    use cortex_domain::process::{OutputStream, ProcessExit, ProcessIo, ProcessOwner, ProcessSpec};
    use cortex_domain::runtime::{
        RuntimeCapabilities, RuntimeEvent, RuntimeTerminal, unsupported_in_terminal_mode,
    };

    use super::*;

    const PING_RUNTIME: &str = "ping-runtime";
    const GRACE: Duration = Duration::from_secs(4);

    struct PingRuntime {
        runtime_id: RuntimeId,
        processes: Arc<dyn ProcessPort>,
    }

    impl AgentRuntime for PingRuntime {
        fn runtime_id(&self) -> &RuntimeId {
            &self.runtime_id
        }

        fn contract_version(&self) -> u32 {
            RUNTIME_CONTRACT_VERSION
        }

        fn identity(&self) -> RuntimeIdentity {
            RuntimeIdentity {
                runtime_id: self.runtime_id.clone(),
                display_name: self.runtime_id.to_string(),
                adapter_version: "test".to_owned(),
                cli_version: None,
            }
        }

        fn health(&self, _correlation_id: &CorrelationId) -> Result<HealthReport, CortexError> {
            Ok(HealthReport {
                detail: "cmd.exe".to_owned(),
                executable: None,
            })
        }

        fn start(
            &self,
            request: RuntimeStartRequest,
            events: Arc<dyn RuntimeEventSink>,
            correlation_id: &CorrelationId,
        ) -> Result<Box<dyn RuntimeSession>, CortexError> {
            let cmd = PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set"))
                .join("System32")
                .join("cmd.exe");
            let process = self.processes.spawn(
                ProcessSpec {
                    executable: cmd,
                    args: ["/d", "/c", "ping -n 120 127.0.0.1 >nul"]
                        .map(str::to_owned)
                        .to_vec(),
                    working_dir: request.working_dir,
                    environment: request.environment,
                    owner: ProcessOwner {
                        session_id: request.session_id,
                        agent_id: request.agent_id,
                    },
                    options: Default::default(),
                    io: ProcessIo::Pipes,
                },
                Arc::new(ForwardExit(events)),
                correlation_id,
            )?;
            Ok(Box::new(PingSession(process)))
        }
    }

    struct ForwardExit(Arc<dyn RuntimeEventSink>);

    impl ProcessObserver for ForwardExit {
        fn on_output(&self, _stream: OutputStream, _line: &str) {}

        fn on_terminal_output(&self, _bytes: &[u8]) {}

        fn on_exit(&self, exit: &ProcessExit) {
            self.0.on_event(RuntimeEvent::Exited(Some(*exit)));
        }
    }

    struct PingSession(Box<dyn ProcessHandle>);

    impl RuntimeSession for PingSession {
        fn process_id(&self) -> Option<ProcessId> {
            Some(self.0.process_id().clone())
        }

        fn wait_ready(
            &self,
            _timeout: Duration,
            _correlation_id: &CorrelationId,
        ) -> Result<(), CortexError> {
            Ok(())
        }

        fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
            self.0.write_stdin(input.as_bytes(), correlation_id)
        }

        fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
            self.0.stop(GRACE, correlation_id).map(Some)
        }
    }

    /// Whether a process with this PID runs, asked of the OS without Cortex.
    fn pid_is_running(pid: u32) -> bool {
        let output = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ 'running' }}"
                ),
            ])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).contains("running")
    }

    /// TODO 5.3: closing Cortex with two running Agents leaves no process of
    /// theirs and no process record, and their two forced ends overlap.
    #[test]
    fn closing_cortex_with_two_agents_on_real_processes_leaves_no_child_and_no_record() {
        let setup = Setup::new();
        let core = start_with(setup.options(), |context| {
            vec![Arc::new(PingRuntime {
                runtime_id: RuntimeId::try_from(PING_RUNTIME.to_owned()).unwrap(),
                processes: Arc::clone(&context.processes),
            }) as Arc<dyn AgentRuntime>]
        })
        .unwrap();
        let project = core
            .api()
            .create_project("Demo", &setup.project_dir())
            .unwrap();
        let agents = [
            create_agent(&core, &project, PING_RUNTIME, "First"),
            create_agent(&core, &project, PING_RUNTIME, "Second"),
        ];
        for agent in &agents {
            let ready = core.api().start_agent(agent.agent_id()).unwrap();
            assert_eq!(ready.state(), AgentState::Ready);
        }
        let pids: Vec<u32> = core
            .api()
            .list_processes()
            .unwrap()
            .iter()
            .map(|process| process.pid)
            .collect();
        assert_eq!(pids.len(), 2);
        assert!(pids.iter().all(|pid| pid_is_running(*pid)));
        let records: Value = serde_json::from_str(
            &fs::read_to_string(setup.data_dir().join("processes.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(records["processes"].as_array().unwrap().len(), 2);

        let closing = Instant::now();
        core.shutdown().unwrap();
        let took = closing.elapsed();

        assert!(
            took < GRACE * 2,
            "the two stops ran one after the other ({took:?})"
        );
        for pid in pids {
            assert!(!pid_is_running(pid), "pid {pid} outlived Cortex");
        }
        let records: Value = serde_json::from_str(
            &fs::read_to_string(setup.data_dir().join("processes.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(records["processes"], json!([]));
        let reopened = start_with(setup.options(), |_| Vec::new()).unwrap();
        for agent in &agents {
            assert_eq!(
                reopened.api().get_agent(agent.agent_id()).unwrap().state(),
                AgentState::Stopped
            );
        }
        reopened.shutdown().unwrap();
    }

    const CONSOLE_RUNTIME: &str = "console-runtime";
    const WAIT: Duration = Duration::from_secs(20);

    /// A terminal-capable runtime whose session is an interactive `cmd.exe` in
    /// a pseudoconsole, launched through the production Process Manager: the
    /// shape of the Claude Code terminal mode with a CLI that costs nothing.
    struct ConsoleRuntime {
        runtime_id: RuntimeId,
        processes: Arc<dyn ProcessPort>,
    }

    impl AgentRuntime for ConsoleRuntime {
        fn runtime_id(&self) -> &RuntimeId {
            &self.runtime_id
        }

        fn contract_version(&self) -> u32 {
            RUNTIME_CONTRACT_VERSION
        }

        fn identity(&self) -> RuntimeIdentity {
            RuntimeIdentity {
                runtime_id: self.runtime_id.clone(),
                display_name: self.runtime_id.to_string(),
                adapter_version: "test".to_owned(),
                cli_version: None,
            }
        }

        fn health(&self, _correlation_id: &CorrelationId) -> Result<HealthReport, CortexError> {
            Ok(HealthReport {
                detail: "cmd.exe".to_owned(),
                executable: None,
            })
        }

        fn capabilities(&self) -> RuntimeCapabilities {
            RuntimeCapabilities {
                interactive_terminal: true,
                ..RuntimeCapabilities::default()
            }
        }

        fn start(
            &self,
            request: RuntimeStartRequest,
            events: Arc<dyn RuntimeEventSink>,
            correlation_id: &CorrelationId,
        ) -> Result<Box<dyn RuntimeSession>, CortexError> {
            let cmd = PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set"))
                .join("System32")
                .join("cmd.exe");
            let drawn = Arc::new(Drawn::default());
            let process = self.processes.spawn(
                ProcessSpec {
                    executable: cmd,
                    args: vec!["/d".to_owned()],
                    working_dir: request.working_dir,
                    environment: request.environment,
                    owner: ProcessOwner {
                        session_id: request.session_id,
                        agent_id: request.agent_id,
                    },
                    options: Default::default(),
                    io: ProcessIo::PseudoConsole(request.terminal_size),
                },
                Arc::new(ConsoleObserver {
                    events,
                    drawn: Arc::clone(&drawn),
                }),
                correlation_id,
            )?;
            Ok(Box::new(ConsoleSession { process, drawn }))
        }
    }

    /// Set once the console printed its first bytes.
    #[derive(Default)]
    struct Drawn {
        printed: Mutex<bool>,
        changed: Condvar,
    }

    struct ConsoleObserver {
        events: Arc<dyn RuntimeEventSink>,
        drawn: Arc<Drawn>,
    }

    impl ProcessObserver for ConsoleObserver {
        fn on_output(&self, _stream: OutputStream, _line: &str) {}

        fn on_terminal_output(&self, bytes: &[u8]) {
            self.events.on_event(RuntimeEvent::Terminal(bytes.to_vec()));
            *self.drawn.printed.lock().unwrap() = true;
            self.drawn.changed.notify_all();
        }

        fn on_exit(&self, exit: &ProcessExit) {
            self.events.on_event(RuntimeEvent::Exited(Some(*exit)));
        }
    }

    struct ConsoleSession {
        process: Box<dyn ProcessHandle>,
        drawn: Arc<Drawn>,
    }

    impl RuntimeSession for ConsoleSession {
        fn process_id(&self) -> Option<ProcessId> {
            Some(self.process.process_id().clone())
        }

        fn wait_ready(
            &self,
            timeout: Duration,
            correlation_id: &CorrelationId,
        ) -> Result<(), CortexError> {
            let printed = self.drawn.printed.lock().unwrap();
            let (printed, _) = self
                .drawn
                .changed
                .wait_timeout_while(printed, timeout, |printed| !*printed)
                .unwrap();
            if *printed {
                return Ok(());
            }
            Err(CortexError::new(
                "runtime.start_failed",
                cortex_domain::error::ErrorCategory::Integration,
                "The console printed nothing",
                correlation_id,
            ))
        }

        fn send(&self, _input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
            Err(unsupported_in_terminal_mode(correlation_id))
        }

        fn terminal(&self) -> Option<&dyn RuntimeTerminal> {
            Some(self)
        }

        fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
            self.process.stop(GRACE, correlation_id).map(Some)
        }
    }

    impl RuntimeTerminal for ConsoleSession {
        fn write(&self, bytes: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError> {
            self.process.write_stdin(bytes, correlation_id)
        }

        fn resize(
            &self,
            size: TerminalSize,
            correlation_id: &CorrelationId,
        ) -> Result<(), CortexError> {
            self.process.resize_terminal(size, correlation_id)
        }
    }

    fn boot_with_console(setup: &Setup) -> RunningCore {
        start_with(setup.options(), |context| {
            vec![Arc::new(ConsoleRuntime {
                runtime_id: RuntimeId::try_from(CONSOLE_RUNTIME.to_owned()).unwrap(),
                processes: Arc::clone(&context.processes),
            }) as Arc<dyn AgentRuntime>]
        })
        .unwrap()
    }

    fn terminal_agent(core: &RunningCore, project: &Project) -> Agent {
        core.api()
            .create_agent(CreateAgentRequest {
                display_name: "Console".to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: CONSOLE_RUNTIME.to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Terminal,
                role: Default::default(),
            })
            .unwrap()
    }

    /// Reads the terminal of `agent` until its text satisfies `holds`.
    fn read_until(
        core: &RunningCore,
        agent: &Agent,
        session: &SessionId,
        holds: impl Fn(&str) -> bool,
    ) -> String {
        let deadline = Instant::now() + WAIT;
        let (mut bytes, mut after) = (Vec::new(), None);
        loop {
            let slice = core
                .api()
                .read_terminal(agent.agent_id(), session, after)
                .unwrap();
            bytes.extend_from_slice(&slice.data);
            after = Some(slice.next);
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if holds(&text) {
                return text;
            }
            assert!(
                Instant::now() < deadline && !slice.ended,
                "the terminal never showed it: {text:?}"
            );
        }
    }

    fn wait_for_state(core: &RunningCore, agent: &Agent, state: AgentState) {
        let deadline = Instant::now() + WAIT;
        while core.api().get_agent(agent.agent_id()).unwrap().state() != state {
            assert!(
                Instant::now() < deadline,
                "the agent never became {state:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn records(setup: &Setup) -> Value {
        serde_json::from_str::<Value>(
            &fs::read_to_string(setup.data_dir().join("processes.json")).unwrap(),
        )
        .unwrap()["processes"]
            .clone()
    }

    /// TODO 5.1: start, read, write, resize and stop through the Cortex API
    /// over a real console: one process, whose pid never changes, nothing left
    /// behind.
    #[test]
    fn a_terminal_agent_is_driven_through_the_api_over_a_real_console() {
        let setup = Setup::new();
        let core = boot_with_console(&setup);
        let project = core
            .api()
            .create_project("Demo", &setup.project_dir())
            .unwrap();
        let agent = terminal_agent(&core, &project);
        let id = agent.agent_id();

        let ready = core.api().start_agent(id).unwrap();

        assert_eq!(ready.state(), AgentState::Ready);
        let info = core.api().agent_terminal(id).unwrap().unwrap();
        assert_eq!(info.size, TerminalSize::default());
        let processes = core.api().list_processes().unwrap();
        assert_eq!(processes.len(), 1);
        let pid = processes[0].pid;
        assert!(pid_is_running(pid));
        read_until(&core, &agent, &info.session_id, |text| {
            text.contains("Microsoft Windows")
        });

        core.api()
            .write_terminal(id, &info.session_id, "echo hello-core\r")
            .unwrap();
        read_until(&core, &agent, &info.session_id, |text| {
            text.matches("hello-core").count() >= 2
        });
        core.api()
            .resize_terminal(id, &info.session_id, 100, 30)
            .unwrap();
        let resized = core.api().agent_terminal(id).unwrap().unwrap();
        assert_eq!((resized.size.cols(), resized.size.rows()), (100, 30));
        read_until(&core, &agent, &info.session_id, |text| {
            text.contains("\u{1b}[8;30;100t")
        });
        let refused = core.api().send_to_agent(id, "structured").unwrap_err();
        assert_eq!(refused.code(), "runtime.unsupported_in_terminal_mode");
        assert_eq!(core.api().list_processes().unwrap().len(), 1);
        assert_eq!(core.api().list_processes().unwrap()[0].pid, pid);
        assert_eq!(records(&setup).as_array().unwrap().len(), 1);

        let stopped = core.api().stop_agent(id).unwrap();

        assert_eq!(stopped.state(), AgentState::Stopped);
        assert!(!pid_is_running(pid), "pid {pid} outlived its Agent");
        assert!(core.api().list_processes().unwrap().is_empty());
        assert_eq!(records(&setup), json!([]));
        assert!(core.api().agent_terminal(id).unwrap().is_none());
        let late = core
            .api()
            .write_terminal(id, &info.session_id, "x")
            .unwrap_err();
        assert_eq!(late.code(), "agent.state_conflict");
        core.shutdown().unwrap();
    }

    /// Typing `exit` in the CLI is the user leaving it: the Agent stops in
    /// order instead of crashing, and nothing is left running.
    #[test]
    fn leaving_the_console_from_its_own_terminal_stops_the_agent_without_a_crash() {
        let setup = Setup::new();
        let core = boot_with_console(&setup);
        let project = core
            .api()
            .create_project("Demo", &setup.project_dir())
            .unwrap();
        let agent = terminal_agent(&core, &project);
        let id = agent.agent_id();
        core.api().start_agent(id).unwrap();
        let session = core.api().agent_terminal(id).unwrap().unwrap().session_id;
        let pid = core.api().list_processes().unwrap()[0].pid;

        core.api().write_terminal(id, &session, "exit\r").unwrap();

        wait_for_state(&core, &agent, AgentState::Stopped);
        let stopped = core.api().get_agent(id).unwrap();
        assert!(stopped.last_failure().is_none(), "an orderly end");
        assert!(!pid_is_running(pid));
        assert!(core.api().list_processes().unwrap().is_empty());
        assert_eq!(records(&setup), json!([]));
        assert_eq!(
            core.api().start_agent(id).unwrap().state(),
            AgentState::Ready,
            "the Agent starts again"
        );
        core.shutdown().unwrap();
    }

    #[test]
    fn closing_cortex_with_a_running_terminal_agent_leaves_no_process_and_no_record() {
        let setup = Setup::new();
        let core = boot_with_console(&setup);
        let project = core
            .api()
            .create_project("Demo", &setup.project_dir())
            .unwrap();
        let agent = terminal_agent(&core, &project);
        core.api().start_agent(agent.agent_id()).unwrap();
        let pid = core.api().list_processes().unwrap()[0].pid;
        assert!(pid_is_running(pid));

        core.shutdown().unwrap();

        assert!(!pid_is_running(pid), "pid {pid} outlived Cortex");
        assert_eq!(records(&setup), json!([]));
        let reopened = start_with(setup.options(), |_| Vec::new()).unwrap();
        assert_eq!(
            reopened.api().get_agent(agent.agent_id()).unwrap().state(),
            AgentState::Stopped
        );
        reopened.shutdown().unwrap();
    }
}
