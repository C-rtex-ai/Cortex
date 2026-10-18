//! WP-01: the boot recovery after a Cortex that was killed for real.
//!
//! The test binary re-executes itself as the Cortex: the child boots the real
//! composition root over a data directory, drives it to a defined point (an
//! Agent `STARTING`, `READY`, `BUSY`, `STOPPING`, ...), with real runtime
//! processes launched through the production Process Manager, and waits. The
//! parent ends it with `TerminateProcess`, so no destructor, no drain and no
//! graceful stop runs, records what was left on disk and in the process table,
//! boots a Core over the same directory and checks the Plan §4.3 contract:
//! the state is consistent (I2, I5, I9, I10), nothing of the earlier run is
//! alive (I7, I8) and a second boot changes nothing.
//!
//! The runtime is a stub (`cmd.exe` and `ping.exe`): a trial costs no tokens.
//! Processes are matched by PID and creation time, never by name. Every trial
//! writes its record (kill point, state before and after, processes found) to
//! `target/tmp/kill-recovery/<scenario>.json`.

#![cfg(windows)]

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cortex_application::{
    Agent, AgentId, AgentState, CreateAgentRequest, CreateObjectiveRequest, CreateTaskRequest,
    InteractionMode, Project, TaskState, TerminalSize,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, ProcessId, RuntimeId};
use cortex_domain::ports::{ProcessHandle, ProcessObserver, ProcessPort};
use cortex_domain::process::{OutputStream, ProcessExit, ProcessIo, ProcessOwner, ProcessSpec};
use cortex_domain::runtime::{
    AgentRuntime, HealthReport, RUNTIME_CONTRACT_VERSION, RuntimeCapabilities, RuntimeEvent,
    RuntimeEventSink, RuntimeIdentity, RuntimeSession, RuntimeStartRequest, RuntimeTerminal,
    unsupported_in_terminal_mode,
};
use cortex_infrastructure::processes;
use serde_json::{Value, json};

const RUNTIME: &str = "stub-runtime";
/// Set in the child: the scenario it plays. Unset in a normal test run.
const HOST_SCENARIO: &str = "CORTEX_KILL_HOST_SCENARIO";
/// Set in the child: the directory holding its data directory and project.
const HOST_ROOT: &str = "CORTEX_KILL_HOST_ROOT";
/// Written by the child once it is at the kill point.
const KILL_POINT_FILE: &str = "kill_point.json";
/// `CREATE_SUSPENDED` of `CreateProcess`: the process exists but its only
/// thread has not run.
const CREATE_SUSPENDED: u32 = 0x0000_0004;
/// A child that nobody killed ends itself after this long.
const HOST_LIFETIME: Duration = Duration::from_secs(150);
/// The most a step of the child may take before the trial gives up on it.
const STEP_TIMEOUT: Duration = Duration::from_secs(45);
/// How long the OS is given to end a killed Cortex's job before the
/// survivors, if any, are counted.
const OS_SETTLE: Duration = Duration::from_secs(5);
/// Grace the stub gives a cooperative stop in the scenarios that are not
/// about the stop.
const GRACE: Duration = Duration::from_secs(4);
/// Grace of the `stopping` scenario: the stop is still waiting when the
/// kill lands.
const LONG_GRACE: Duration = Duration::from_secs(90);
/// Grace of the `churn` scenario: short, so the loop turns fast and the kill
/// meets every stage of a start and of a stop.
const CHURN_GRACE: Duration = Duration::from_millis(50);

// ---- The scenarios (kill points) ------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scenario {
    Idle,
    Starting,
    Ready,
    ReadyTwo,
    ReadyTree,
    Busy,
    BusyAndReady,
    Stopping,
    Console,
    TreeKilledToo,
    /// No Core: a Cortex that contained itself, and a child it created
    /// suspended and never put in a job of its own.
    SuspendedContained,
    /// The same without the containment: the control of the test above.
    SuspendedUncontained,
    /// Agents started, given a Task and stopped over and over; the kill
    /// lands at a moment the parent picks.
    Churn,
}

/// What the stub runtime launches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// `cmd.exe` running one `ping.exe`, over pipes.
    Pipes,
    /// `cmd.exe` running two `ping.exe`, one detached with `start /b`.
    Tree,
    /// An interactive `cmd.exe` in a pseudoconsole.
    Console,
}

impl Scenario {
    const ALL: [Self; 13] = [
        Self::Idle,
        Self::Starting,
        Self::Ready,
        Self::ReadyTwo,
        Self::ReadyTree,
        Self::Busy,
        Self::BusyAndReady,
        Self::Stopping,
        Self::Console,
        Self::TreeKilledToo,
        Self::Churn,
        Self::SuspendedContained,
        Self::SuspendedUncontained,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::ReadyTwo => "ready_two",
            Self::ReadyTree => "ready_tree",
            Self::Busy => "busy",
            Self::BusyAndReady => "busy_and_ready",
            Self::Stopping => "stopping",
            Self::Console => "console",
            Self::TreeKilledToo => "tree_killed_too",
            Self::Churn => "churn",
            Self::SuspendedContained => "suspended_contained",
            Self::SuspendedUncontained => "suspended_uncontained",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|scenario| scenario.name() == name)
    }

    fn kill_point(self) -> &'static str {
        match self {
            Self::Idle => "Core READY, one Agent CREATED, no process",
            Self::Starting => {
                "Agent STARTING: process live and recorded, readiness handshake pending"
            }
            Self::Ready => "one Agent READY on a live process",
            Self::ReadyTwo => "two Agents READY on two live processes",
            Self::ReadyTree => "Agent READY whose runtime process has descendants",
            Self::Busy => "Agent BUSY: Task RUNNING with an open attempt",
            Self::BusyAndReady => "one Agent BUSY with a RUNNING Task, one Agent READY",
            Self::Stopping => {
                "Agent STOPPING: stop requested, the process ignores the cooperative stop"
            }
            Self::Console => "Agent READY on a pseudoconsole (ConPTY)",
            Self::TreeKilledToo => {
                "Agent READY; the runtime process tree is ended from outside, then Cortex"
            }
            Self::Churn => "Agent started, running a Task and stopped in a loop: any moment of it",
            Self::SuspendedContained | Self::SuspendedUncontained => {
                "a child created suspended and never assigned to a job, as a kill inside CreateProcess leaves it"
            }
        }
    }

    fn shape(self) -> Shape {
        match self {
            Self::ReadyTree | Self::TreeKilledToo => Shape::Tree,
            Self::Console => Shape::Console,
            _ => Shape::Pipes,
        }
    }
}

// ---- The stub runtime, in the child ----------------------------------------

struct StubRuntime {
    runtime_id: RuntimeId,
    processes: Arc<dyn ProcessPort>,
    shape: Shape,
    /// `wait_ready` never succeeds: the Agent stays `STARTING`.
    hold_ready: bool,
    stop_grace: Duration,
}

fn system32(program: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot is set"))
        .join("System32")
        .join(program)
}

impl AgentRuntime for StubRuntime {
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
        match self.shape {
            Shape::Console => RuntimeCapabilities {
                interactive_terminal: true,
                ..RuntimeCapabilities::default()
            },
            Shape::Pipes | Shape::Tree => RuntimeCapabilities {
                turn_completion: true,
                ..RuntimeCapabilities::default()
            },
        }
    }

    fn start(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let (script, io) = match self.shape {
            Shape::Pipes => (
                vec!["/d", "/c", "ping -n 600 127.0.0.1 >nul"],
                ProcessIo::Pipes,
            ),
            Shape::Tree => (
                vec![
                    "/d",
                    "/c",
                    "start /b ping -n 600 127.0.0.1 >nul & ping -n 600 127.0.0.1 >nul",
                ],
                ProcessIo::Pipes,
            ),
            Shape::Console => (vec!["/d"], ProcessIo::PseudoConsole(request.terminal_size)),
        };
        let drawn = Arc::new(Drawn::default());
        let process = self.processes.spawn(
            ProcessSpec {
                executable: system32("cmd.exe"),
                args: script.into_iter().map(str::to_owned).collect(),
                working_dir: request.working_dir,
                environment: request.environment,
                owner: ProcessOwner {
                    session_id: request.session_id,
                    agent_id: request.agent_id,
                },
                io,
            },
            Arc::new(StubObserver {
                events,
                drawn: Arc::clone(&drawn),
            }),
            correlation_id,
        )?;
        Ok(Box::new(StubSession {
            process,
            drawn,
            shape: self.shape,
            hold_ready: self.hold_ready,
            stop_grace: self.stop_grace,
        }))
    }
}

/// Set once a console printed its first bytes.
#[derive(Default)]
struct Drawn {
    printed: Mutex<bool>,
    changed: Condvar,
}

struct StubObserver {
    events: Arc<dyn RuntimeEventSink>,
    drawn: Arc<Drawn>,
}

impl ProcessObserver for StubObserver {
    fn on_output(&self, _stream: OutputStream, _line: &str) {}

    fn on_terminal_output(&self, bytes: &[u8]) {
        self.events.on_event(RuntimeEvent::Terminal(bytes.to_vec()));
        *self
            .drawn
            .printed
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = true;
        self.drawn.changed.notify_all();
    }

    fn on_exit(&self, exit: &ProcessExit) {
        self.events.on_event(RuntimeEvent::Exited(Some(*exit)));
    }
}

struct StubSession {
    process: Box<dyn ProcessHandle>,
    drawn: Arc<Drawn>,
    shape: Shape,
    hold_ready: bool,
    stop_grace: Duration,
}

impl RuntimeSession for StubSession {
    fn process_id(&self) -> Option<ProcessId> {
        Some(self.process.process_id().clone())
    }

    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let not_ready = |why: &str| {
            CortexError::new(
                "runtime.start_failed",
                ErrorCategory::Integration,
                why.to_owned(),
                correlation_id,
            )
        };
        if self.hold_ready {
            thread::sleep(timeout);
            return Err(not_ready("the stub never becomes ready"));
        }
        if self.shape != Shape::Console {
            return Ok(());
        }
        let printed = self
            .drawn
            .printed
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (printed, _) = self
            .drawn
            .changed
            .wait_timeout_while(printed, timeout, |printed| !*printed)
            .unwrap_or_else(PoisonError::into_inner);
        if *printed {
            Ok(())
        } else {
            Err(not_ready("the console printed nothing"))
        }
    }

    /// Takes the input and never ends the turn: the Agent stays `BUSY`.
    fn send(&self, _input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if self.shape == Shape::Console {
            return Err(unsupported_in_terminal_mode(correlation_id));
        }
        Ok(())
    }

    fn terminal(&self) -> Option<&dyn RuntimeTerminal> {
        (self.shape == Shape::Console).then_some(self as &dyn RuntimeTerminal)
    }

    fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.process.stop(self.stop_grace, correlation_id).map(Some)
    }
}

impl RuntimeTerminal for StubSession {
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

// ---- The data directory -----------------------------------------------------

/// Where a trial keeps its data directory and project folder.
struct Layout {
    root: PathBuf,
}

impl Layout {
    fn data_dir(&self) -> PathBuf {
        self.root.join("Cortex Data")
    }

    fn project_dir(&self) -> PathBuf {
        self.root.join("My Project")
    }

    fn options(&self) -> BootOptions {
        BootOptions {
            data_dir: Some(self.data_dir()),
        }
    }

    /// A fresh directory with the MCP server off: its port is shared and
    /// these trials are not about it.
    fn create(root: PathBuf) -> Self {
        let _ = fs::remove_dir_all(&root);
        let layout = Self { root };
        fs::create_dir_all(layout.data_dir()).unwrap();
        fs::create_dir_all(layout.project_dir()).unwrap();
        fs::write(
            layout.data_dir().join("config.json"),
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
        layout
    }
}

// ---- The child: a Cortex driven to a kill point ------------------------------

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + STEP_TIMEOUT;
    while !done() {
        assert!(Instant::now() < deadline, "never got there: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn new_agent(core: &RunningCore, project: &Project, name: &str, shape: Shape) -> Agent {
    core.api()
        .create_agent(CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: if shape == Shape::Console {
                InteractionMode::Terminal
            } else {
                InteractionMode::Structured
            },
        })
        .unwrap()
}

fn state_of(core: &RunningCore, agent: &AgentId) -> AgentState {
    core.api().get_agent(agent).unwrap().state()
}

/// A Task for `agent` that never completes: the stub takes its input and
/// never ends the turn.
fn give_task(core: &RunningCore, project: &Project, agent: &AgentId) {
    let created = core
        .api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Interrupted by a kill".to_owned(),
            tasks: vec![CreateTaskRequest {
                key: "a".to_owned(),
                title: "Task a".to_owned(),
                description: "Do a.".to_owned(),
                task_type: None,
                priority: None,
                depends_on: Vec::new(),
                assigned_agent_id: Some(agent.clone()),
                requirements: Vec::new(),
                max_retries: None,
            }],
        })
        .unwrap();
    let task = created.tasks[0].task.task_id().clone();
    wait_until("the Task is RUNNING", || {
        core.api().get_task(&task).unwrap().task.status() == TaskState::Running
    });
    wait_until("the Agent is BUSY", || {
        state_of(core, agent) == AgentState::Busy
    });
}

/// The child of the two `Suspended*` scenarios: no Core, only a process that
/// is contained or not, and a child of it created suspended and left so,
/// which is what a kill inside `CreateProcess` leaves.
fn host_with_a_suspended_child(scenario: Scenario, root: &Path) -> ! {
    if scenario == Scenario::SuspendedContained {
        processes::contain_this_process().expect("the child can contain itself");
    }
    let _suspended = Command::new(system32("cmd.exe"))
        .args(["/d", "/c", "ping -n 600 127.0.0.1 >nul"])
        .creation_flags(CREATE_SUSPENDED)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the suspended child starts");
    signal_kill_point(root, scenario);
    thread::sleep(HOST_LIFETIME);
    std::process::exit(3);
}

fn host(scenario: Scenario, root: &Path) {
    if matches!(
        scenario,
        Scenario::SuspendedContained | Scenario::SuspendedUncontained
    ) {
        host_with_a_suspended_child(scenario, root);
    }
    let layout = Layout {
        root: root.to_path_buf(),
    };
    let shape = scenario.shape();
    let hold_ready = scenario == Scenario::Starting;
    let stop_grace = match scenario {
        Scenario::Stopping => LONG_GRACE,
        Scenario::Churn => CHURN_GRACE,
        _ => GRACE,
    };
    let core = start_with(layout.options(), |context| {
        vec![Arc::new(StubRuntime {
            runtime_id: RuntimeId::try_from(RUNTIME.to_owned()).unwrap(),
            processes: Arc::clone(&context.processes),
            shape,
            hold_ready,
            stop_grace,
        }) as Arc<dyn AgentRuntime>]
    })
    .expect("the child Core boots");
    let project = core
        .api()
        .create_project("Demo", &layout.project_dir())
        .unwrap();
    let core = &core;
    thread::scope(|scope| {
        match scenario {
            Scenario::Idle => {
                new_agent(core, &project, "Idle", shape);
            }
            Scenario::Ready | Scenario::ReadyTree | Scenario::Console | Scenario::TreeKilledToo => {
                let agent = new_agent(core, &project, "Ready", shape);
                core.api().start_agent(agent.agent_id()).unwrap();
            }
            Scenario::ReadyTwo => {
                for name in ["First", "Second"] {
                    let agent = new_agent(core, &project, name, shape);
                    core.api().start_agent(agent.agent_id()).unwrap();
                }
            }
            Scenario::Busy => {
                let agent = new_agent(core, &project, "Busy", shape);
                core.api().start_agent(agent.agent_id()).unwrap();
                give_task(core, &project, agent.agent_id());
            }
            Scenario::BusyAndReady => {
                let busy = new_agent(core, &project, "Busy", shape);
                let ready = new_agent(core, &project, "Ready", shape);
                core.api().start_agent(busy.agent_id()).unwrap();
                core.api().start_agent(ready.agent_id()).unwrap();
                give_task(core, &project, busy.agent_id());
            }
            Scenario::Starting => {
                let agent = new_agent(core, &project, "Starting", shape);
                let id = agent.agent_id().clone();
                // Blocks in the readiness handshake until the kill.
                scope.spawn(move || {
                    let _ = core.api().start_agent(&id);
                });
                wait_until("the Agent is STARTING with a live process", || {
                    state_of(core, agent.agent_id()) == AgentState::Starting
                        && !core.api().list_processes().unwrap().is_empty()
                });
            }
            Scenario::Churn => {
                let agent = new_agent(core, &project, "Churn", shape);
                core.api().start_agent(agent.agent_id()).unwrap();
                give_task(core, &project, agent.agent_id());
                signal_kill_point(root, scenario);
                // The Task goes back to READY with every stop and the
                // dispatcher hands it to the Agent again at every start. A
                // refused call is part of the race and is ignored.
                loop {
                    let _ = core.api().stop_agent(agent.agent_id());
                    let _ = core.api().start_agent(agent.agent_id());
                }
            }
            Scenario::SuspendedContained | Scenario::SuspendedUncontained => {
                unreachable!("played before any Core boots")
            }
            Scenario::Stopping => {
                let agent = new_agent(core, &project, "Stopping", shape);
                core.api().start_agent(agent.agent_id()).unwrap();
                let id = agent.agent_id().clone();
                // Blocks in the grace period of the stop until the kill.
                scope.spawn(move || {
                    let _ = core.api().stop_agent(&id);
                });
                wait_until("the Agent is STOPPING", || {
                    state_of(core, agent.agent_id()) == AgentState::Stopping
                });
            }
        }
        signal_kill_point(root, scenario);
        // Never returns on its own: the parent ends it. The limit only keeps
        // a child whose parent vanished from living on.
        thread::sleep(HOST_LIFETIME);
        std::process::exit(3);
    });
}

/// Atomic, so the parent never reads half of it.
fn signal_kill_point(root: &Path, scenario: Scenario) {
    let partial = root.join("kill_point.partial");
    fs::write(
        &partial,
        json!({"scenario": scenario.name(), "host_pid": std::process::id()}).to_string(),
    )
    .unwrap();
    fs::rename(partial, root.join(KILL_POINT_FILE)).unwrap();
}

/// In a normal run this returns at once. As the child of a trial it is the
/// Cortex that gets killed.
#[test]
fn kill_host_entry() {
    let Ok(name) = std::env::var(HOST_SCENARIO) else {
        return;
    };
    let root = PathBuf::from(std::env::var_os(HOST_ROOT).expect("the child has a root"));
    host(Scenario::parse(&name).expect("a known scenario"), &root);
}

// ---- The process table, asked of the OS -------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct Proc {
    pid: u32,
    parent: u32,
    /// Creation time in 100 ns ticks since 1601-01-01 (microsecond precision).
    created: u64,
    executable: String,
}

impl Proc {
    fn json(&self) -> Value {
        json!({
            "pid": self.pid,
            "parent": self.parent,
            "created": self.created,
            "executable": self.executable,
        })
    }

    fn same(&self, other: &Self) -> bool {
        self.pid == other.pid && self.created == other.created
    }
}

fn process_table() -> Vec<Proc> {
    let script = "Get-CimInstance Win32_Process | Where-Object { $_.CreationDate } | \
                  ForEach-Object { '{0}|{1}|{2}|{3}' -f $_.ProcessId, $_.ParentProcessId, \
                  $_.CreationDate.ToFileTimeUtc(), $_.ExecutablePath }";
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .expect("powershell runs");
    assert!(
        output.status.success(),
        "the process table could not be read"
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(4, '|');
            Some(Proc {
                pid: fields.next()?.trim().parse().ok()?,
                parent: fields.next()?.trim().parse().ok()?,
                created: fields.next()?.trim().parse().ok()?,
                executable: fields.next().unwrap_or_default().trim().to_owned(),
            })
        })
        .collect()
}

/// Everything below `root_pid`, found through the parent PID and accepted
/// only if created after its parent, as the recovery does.
fn descendants(table: &[Proc], root_pid: u32) -> Vec<Proc> {
    let Some(root) = table.iter().find(|process| process.pid == root_pid) else {
        return Vec::new();
    };
    let mut found: Vec<Proc> = Vec::new();
    let mut level = vec![root.clone()];
    while !level.is_empty() {
        let mut next = Vec::new();
        for parent in &level {
            for process in table {
                let known = found.iter().any(|seen| seen.same(process));
                if process.parent == parent.pid && process.created >= parent.created && !known {
                    next.push(process.clone());
                }
            }
        }
        found.extend(next.iter().cloned());
        level = next;
    }
    found
}

/// The processes of `earlier` that are still alive: same PID and same
/// creation time. A reused PID is another program and does not count.
fn survivors(earlier: &[Proc]) -> Vec<Proc> {
    let table = process_table();
    earlier
        .iter()
        .filter(|process| table.iter().any(|now| now.same(process)))
        .cloned()
        .collect()
}

// ---- The persisted state, read from the files ------------------------------------

/// The records of `<name>.json`, or why they cannot be read.
fn collection(data_dir: &Path, name: &str) -> Result<Vec<Value>, String> {
    let path = data_dir.join(format!("{name}.json"));
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let record: Value =
        serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(record[name].as_array().cloned().unwrap_or_default())
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

/// What the files hold, in the terms of Plan §4.3.
#[derive(Debug, Clone, PartialEq)]
struct Persisted {
    agents: Vec<Value>,
    tasks: Vec<Value>,
    process_records: Vec<Value>,
    problems: Vec<String>,
}

impl Persisted {
    fn read(data_dir: &Path) -> Self {
        let mut problems = Vec::new();
        let mut load = |name: &str| {
            collection(data_dir, name).unwrap_or_else(|problem| {
                problems.push(format!("unreadable record: {problem}"));
                Vec::new()
            })
        };
        let agents = load("agents")
            .iter()
            .map(|agent| {
                json!({
                    "id": text(agent, "agent_id"),
                    "state": text(agent, "state"),
                    "current_execution_id": agent["current_execution_id"],
                    "failure": agent["last_failure"]["code"],
                })
            })
            .collect();
        let tasks = load("objectives")
            .iter()
            .flat_map(|objective| objective["tasks"].as_array().cloned().unwrap_or_default())
            .map(|task| {
                json!({
                    "id": text(&task, "task_id"),
                    "status": text(&task, "status"),
                    // An Execution is an attempt of a Task (ADR 0011).
                    "executions": task["attempts"].as_array().cloned().unwrap_or_default()
                        .iter()
                        .map(|attempt| json!({
                            "execution_id": attempt["execution_id"],
                            "outcome": attempt["outcome"],
                            "cause": attempt["cause"]["code"],
                        }))
                        .collect::<Vec<_>>(),
                })
            })
            .collect();
        let process_records = load("processes");
        Self {
            agents,
            tasks,
            process_records,
            problems,
        }
    }

    fn json(&self) -> Value {
        json!({
            "agents": self.agents,
            "tasks": self.tasks,
            "process_records": self.process_records,
            "problems": self.problems,
        })
    }

    fn agent(&self, id: &str) -> Option<&Value> {
        self.agents.iter().find(|agent| agent["id"] == id)
    }

    fn active_agents(&self) -> Vec<&Value> {
        self.agents
            .iter()
            .filter(|agent| {
                matches!(
                    agent["state"].as_str(),
                    Some("STARTING" | "READY" | "BUSY" | "STOPPING")
                )
            })
            .collect()
    }

    fn running_tasks(&self) -> Vec<&Value> {
        self.tasks
            .iter()
            .filter(|task| task["status"] == "RUNNING")
            .collect()
    }
}

/// The fields of the `index`-th `recovery.completed` line of the log.
fn recovery_logged(data_dir: &Path, index: usize) -> Value {
    fs::read_to_string(data_dir.join("logs").join("cortex.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|record| record["event"] == "recovery.completed")
        .nth(index)
        .map_or(Value::Null, |record| record["fields"].clone())
}

/// Hidden temporary files `write_atomic` leaves when a write is cut short.
fn stale_temp_files(data_dir: &Path) -> Vec<String> {
    fs::read_dir(data_dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with('.') && name.ends_with(".tmp"))
                .collect()
        })
        .unwrap_or_default()
}

// ---- A trial -----------------------------------------------------------------

/// What a trial does besides killing the child Cortex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    /// Only the kill, at the point of the scenario.
    Kill,
    /// After the kill, a live tree outside any Job Object takes the place of
    /// the dead one and the process record describes it: what a Cortex
    /// without kill-on-close would leave. The OS ends every tree of a killed
    /// Cortex by itself, so a survivor can only be planted.
    Survivor,
    /// The same, but the creation time in the record is not the process's:
    /// its PID now belongs to another program.
    ReusedPid,
    /// The kill lands this many milliseconds after the child started to churn.
    Churn(u64),
}

fn report_dir() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("kill-recovery")
}

fn host_failed(root: &Path, child: &mut Child) -> String {
    let _ = child.kill();
    let _ = child.wait();
    format!(
        "the child Cortex ended before its kill point:\n{}\n{}",
        fs::read_to_string(root.join("host.out")).unwrap_or_default(),
        fs::read_to_string(root.join("host.err")).unwrap_or_default()
    )
}

fn spawn_host(scenario: Scenario, root: &Path) -> Child {
    let out = fs::File::create(root.join("host.out")).unwrap();
    let err = fs::File::create(root.join("host.err")).unwrap();
    Command::new(std::env::current_exe().unwrap())
        .args([
            "kill_host_entry",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HOST_SCENARIO, scenario.name())
        .env(HOST_ROOT, root)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .unwrap()
}

/// Waits for the child to say it is at its kill point; its PID. A child that
/// ends first, or never gets there, fails the trial with what it printed.
fn reach_kill_point(root: &Path, child: &mut Child) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(90);
    let signal = loop {
        if let Ok(signal) = fs::read_to_string(root.join(KILL_POINT_FILE)) {
            break serde_json::from_str::<Value>(&signal).unwrap();
        }
        if matches!(child.try_wait(), Ok(Some(_))) {
            panic!("{}", host_failed(root, child));
        }
        if Instant::now() > deadline {
            panic!("kill point never reached: {}", host_failed(root, child));
        }
        thread::sleep(Duration::from_millis(50));
    };
    let host_pid = u32::try_from(signal["host_pid"].as_u64().unwrap()).unwrap();
    assert_eq!(host_pid, child.id());
    host_pid
}

/// Ends the whole tree of `pid` from outside Cortex's job.
fn end_tree_from_outside(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Ends by identity the earlier processes still alive, so a failed trial never
/// leaves the machine dirty. Not a recovery: only the harness's own cleanup.
fn clean_up(leftovers: &[Proc]) {
    if leftovers.is_empty() {
        return;
    }
    // Checked again by PID and creation time: a PID alone may be another
    // program's by now.
    for process in &survivors(leftovers) {
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &process.pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// This instant, in the unit of the process table.
fn ticks_now() -> u64 {
    let since_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (since_unix.as_secs() + 11_644_473_600) * 10_000_000
        + u64::from(since_unix.subsec_nanos() / 100)
}

/// What the killed `host` left running: its children, found through the
/// parent PID that stays in their record after it dies, and theirs. A child
/// counts only if created after its parent and before the kill, which a
/// program that took over the PID of the host cannot satisfy.
fn left_by(table: &[Proc], host: &Proc, killed_at: u64) -> Vec<Proc> {
    let mut found: Vec<Proc> = Vec::new();
    let mut parents = vec![(host.pid, host.created)];
    while !parents.is_empty() {
        let mut next = Vec::new();
        for (pid, created) in &parents {
            for process in table {
                let known = found.iter().any(|seen| seen.same(process));
                if process.parent == *pid
                    && process.created >= *created
                    && process.created <= killed_at
                    && !known
                {
                    found.push(process.clone());
                    next.push((process.pid, process.created));
                }
            }
        }
        parents = next;
    }
    found
}

/// The OS creation time of `pid` in 100 ns ticks, exactly as `GetProcessTimes`
/// reports it and the process record keeps it.
fn start_ticks(pid: u32) -> u64 {
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("(Get-Process -Id {pid}).StartTime.ToFileTimeUtc()"),
        ])
        .output()
        .expect("powershell runs");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("the creation time of a live process")
}

/// What the OS says about a process that should not exist any more:
/// `name|threads|handles|thread states and wait reasons`. A process that
/// ended but is held open by a handle somewhere has no threads left; one
/// created suspended and never resumed has one thread that waits as suspended.
fn describe(pid: u32) -> String {
    let script = format!(
        "$p = Get-CimInstance Win32_Process -Filter 'ProcessId={pid}'; \
         $g = Get-Process -Id {pid} -ErrorAction SilentlyContinue; \
         $t = if ($g) {{ ($g.Threads | ForEach-Object {{ [string]$_.ThreadState + ':' + \
         [string]$_.WaitReason }}) -join ',' }} else {{ '' }}; \
         [string]$p.Name + '|' + [string]$p.ThreadCount + '|' + [string]$p.HandleCount + '|' + $t"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .expect("powershell runs");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A live tree outside any job: `cmd.exe` with two `ping.exe` below it.
struct Planted {
    root: Child,
    /// The root and what it started.
    all: Vec<Proc>,
}

/// Starts a tree and rewrites the process record of the dead one so that it
/// describes the new root, or, with `reused`, a creation time that is not the
/// root's.
fn plant(data_dir: &Path, reused: bool) -> Planted {
    let root = Command::new(system32("cmd.exe"))
        .args([
            "/d",
            "/c",
            "start /b ping -n 600 127.0.0.1 >nul & ping -n 600 127.0.0.1 >nul",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + STEP_TIMEOUT;
    let all = loop {
        let table = process_table();
        let below = descendants(&table, root.id());
        if below.len() >= 2 {
            let mut all: Vec<Proc> = table
                .iter()
                .filter(|process| process.pid == root.id())
                .cloned()
                .collect();
            all.extend(below);
            break all;
        }
        assert!(Instant::now() < deadline, "the planted tree never grew");
        thread::sleep(Duration::from_millis(100));
    };
    let ticks = start_ticks(root.id());
    let path = data_dir.join("processes.json");
    let mut record: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let entry = &mut record["processes"][0];
    assert!(
        entry.is_object(),
        "the dead Cortex left no process record to reuse"
    );
    entry["pid"] = json!(root.id());
    entry["os_created"] = json!(if reused { ticks - 1 } else { ticks });
    fs::write(&path, record.to_string()).unwrap();
    Planted { root, all }
}

fn trial(scenario: Scenario, variant: Variant, label: &str) -> Value {
    let layout = Layout::create(report_dir().join(label));
    let data_dir = layout.data_dir();
    let mut violations: Vec<String> = Vec::new();
    let churn = matches!(variant, Variant::Churn(_));

    // 1. The child Cortex reaches its kill point.
    let mut child = spawn_host(scenario, &layout.root);
    let host_pid = reach_kill_point(&layout.root, &mut child);

    // 2. What it launched, by identity, and the records it wrote for it.
    let table = process_table();
    let host_process = table
        .iter()
        .find(|process| process.pid == host_pid)
        .cloned()
        .expect("the child Cortex is in the process table");
    let mut known = descendants(&table, host_pid);
    let direct: Vec<u32> = known
        .iter()
        .filter(|process| process.parent == host_pid)
        .map(|process| process.pid)
        .collect();
    if !churn {
        for record in &Persisted::read(&data_dir).process_records {
            let pid = u32::try_from(record["pid"].as_u64().unwrap_or_default()).unwrap_or_default();
            let created = record["os_created"].as_u64().unwrap_or_default();
            // The record carries the 100 ns time of `GetProcessTimes`, the
            // table the microsecond one of WMI: the same instant within a tick.
            let described = known
                .iter()
                .any(|process| process.pid == pid && process.created.abs_diff(created) < 20);
            if !described {
                violations.push(format!(
                    "I8: the record of pid {pid} does not describe a live process of the child"
                ));
            }
        }
    }

    // 3. The kill: TerminateProcess, nothing runs after it.
    if let Variant::Churn(delay) = variant {
        thread::sleep(Duration::from_millis(delay));
    }
    if scenario == Scenario::TreeKilledToo {
        for pid in &direct {
            end_tree_from_outside(*pid);
        }
    }
    if let Ok(Some(status)) = child.try_wait() {
        violations.push(format!(
            "the child Cortex ended by itself ({status}) before the kill:\n{}",
            fs::read_to_string(layout.root.join("host.err")).unwrap_or_default()
        ));
    } else {
        child.kill().unwrap();
        child.wait().unwrap();
    }
    let killed_at = ticks_now();

    // 4. What the OS made of it by itself (kill-on-close of the Job Object).
    let leftovers = |known: &[Proc]| -> Vec<Proc> {
        let table = process_table();
        let mut found = left_by(&table, &host_process, killed_at);
        for process in known {
            if table.iter().any(|now| now.same(process))
                && !found.iter().any(|seen| seen.same(process))
            {
                found.push(process.clone());
            }
        }
        found
    };
    let settle = Instant::now() + OS_SETTLE;
    let mut alive_after_kill = leftovers(&known);
    while !alive_after_kill.is_empty() && Instant::now() < settle {
        thread::sleep(Duration::from_millis(250));
        alive_after_kill = leftovers(&known);
    }
    let newly_seen: Vec<Proc> = alive_after_kill
        .iter()
        .filter(|process| !known.iter().any(|seen| seen.same(process)))
        .cloned()
        .collect();
    known.extend(newly_seen);
    let planted = match variant {
        Variant::Survivor => Some(plant(&data_dir, false)),
        Variant::ReusedPid => Some(plant(&data_dir, true)),
        Variant::Kill | Variant::Churn(_) => None,
    };
    if variant == Variant::Survivor {
        // A survivor is a process of the earlier run: it must be gone after.
        known.extend(planted.iter().flat_map(|planted| planted.all.clone()));
    }
    let before = Persisted::read(&data_dir);
    let active_before = before.active_agents().len();
    let running_before = before.running_tasks().len();
    let records_before = before.process_records.len();

    // 5. The next start: the boot recovery.
    let first = start_with(layout.options(), |_| Vec::new());
    let first_boot_error = first.as_ref().err().map(|error| error.to_string());
    let (after, live_processes, second_after) = match first {
        Ok(core) => {
            let after = Persisted::read(&data_dir);
            let live = core.api().list_processes().unwrap().len();
            core.shutdown().unwrap();
            // 6. And once more: a second boot must change nothing.
            let second_after = match start_with(layout.options(), |_| Vec::new()) {
                Ok(core) => {
                    let state = Persisted::read(&data_dir);
                    core.shutdown().unwrap();
                    Some(state)
                }
                Err(error) => {
                    violations.push(format!("I10: the second boot failed: {error}"));
                    None
                }
            };
            (Some(after), live, second_after)
        }
        Err(error) => {
            violations.push(format!("I13: the boot after the kill failed: {error}"));
            (None, 0, None)
        }
    };
    let alive_after_recovery = leftovers(&known);
    let alive_detail: Vec<Value> = alive_after_recovery
        .iter()
        .map(|process| json!({"pid": process.pid, "os_says": describe(process.pid)}))
        .collect();
    let reused_alive = planted
        .as_ref()
        .filter(|_| variant == Variant::ReusedPid)
        .map(|planted| survivors(&planted.all));
    let planted_json = planted
        .as_ref()
        .map(|planted| planted.all.iter().map(Proc::json).collect::<Vec<_>>());
    clean_up(&alive_after_recovery);
    if let Some(mut planted) = planted {
        clean_up(&planted.all);
        let _ = planted.root.wait();
    }
    let recovery = recovery_logged(&data_dir, 1);
    let second_recovery = recovery_logged(&data_dir, 2);
    let stale_after = stale_temp_files(&data_dir);

    // ---- The contract of Plan §4.3, as assertions ----------------------------
    violations.extend(before.problems.iter().cloned());
    if let Some(after) = &after {
        violations.extend(after.problems.iter().cloned());
        for agent in &before.agents {
            let id = text(agent, "id");
            let now = after.agent(&id);
            let was_active = before
                .active_agents()
                .iter()
                .any(|active| active["id"] == agent["id"]);
            match now {
                None => violations.push(format!("agent {id} vanished")),
                Some(now) if was_active => {
                    if now["state"] != "CRASHED" {
                        violations.push(format!(
                            "I9: agent {id} was {} and is {} after recovery",
                            agent["state"], now["state"]
                        ));
                    }
                    if now["failure"] != "recovery.cortex_restart" {
                        violations.push(format!(
                            "agent {id} crashed without the cause: {}",
                            now["failure"]
                        ));
                    }
                    if !now["current_execution_id"].is_null() {
                        violations
                            .push(format!("I2: agent {id} is not BUSY yet keeps an execution"));
                    }
                }
                Some(now) if now != agent => {
                    violations.push(format!(
                        "agent {id} was at rest and changed: {agent} -> {now}"
                    ));
                }
                Some(_) => {}
            }
        }
        if after.agents.len() != before.agents.len() {
            violations.push("I10: recovery changed the number of agents".to_owned());
        }
        for task in &before.tasks {
            let id = text(task, "id");
            let Some(now) = after.tasks.iter().find(|t| t["id"] == task["id"]) else {
                violations.push(format!("task {id} vanished"));
                continue;
            };
            let before_executions = task["executions"].as_array().map_or(0, Vec::len);
            let executions = now["executions"].as_array().cloned().unwrap_or_default();
            if executions.len() != before_executions {
                violations.push(format!("I10: recovery duplicated an attempt of task {id}"));
            }
            if task["status"] == "RUNNING" {
                if now["status"] != "READY" {
                    violations.push(format!(
                        "I5: task {id} was RUNNING and is {}",
                        now["status"]
                    ));
                }
                let last = executions.last().cloned().unwrap_or(Value::Null);
                if last["outcome"] != "CRASHED" || last["cause"] != "recovery.cortex_restart" {
                    violations.push(format!("I5: the open attempt of task {id} ended as {last}"));
                }
            } else if now != task {
                violations.push(format!("task {id} was not running and changed"));
            }
        }
        for task in &after.tasks {
            if task["status"] == "RUNNING" {
                violations.push(format!("I5: task {} is still RUNNING", task["id"]));
            }
            let open = task["executions"]
                .as_array()
                .is_some_and(|all| all.iter().any(|attempt| attempt["outcome"].is_null()));
            if open {
                violations.push(format!("I5: task {} keeps an open attempt", task["id"]));
            }
        }
        if !after.process_records.is_empty() {
            violations.push(format!(
                "I7: {} process record(s) outlived the recovery",
                after.process_records.len()
            ));
        }
        if live_processes != 0 {
            violations.push(format!(
                "I7: the new Core lists {live_processes} live process(es)"
            ));
        }
        if recovery["agents_crashed"] != json!(active_before) {
            violations.push(format!(
                "recovery crashed {} agent(s), {active_before} were active",
                recovery["agents_crashed"]
            ));
        }
        if recovery["tasks_reconciled"] != json!(running_before) {
            violations.push(format!(
                "recovery reconciled {} task(s), {running_before} were RUNNING",
                recovery["tasks_reconciled"]
            ));
        }
        let terminated = recovery["orphans_terminated"].as_u64().unwrap_or(0);
        let dropped = recovery["process_records_dropped"].as_u64().unwrap_or(0);
        if terminated + dropped != records_before as u64 {
            violations.push(format!(
                "I9: {records_before} process record(s) before, {} accounted for",
                terminated + dropped
            ));
        }
        match variant {
            Variant::Survivor if terminated != 1 => violations.push(format!(
                "I7: the recorded survivor was not ended (orphans_terminated = {terminated})"
            )),
            Variant::ReusedPid if terminated != 0 || dropped != 1 => violations.push(format!(
                "I8: a reused PID was handled as an orphan (terminated {terminated}, dropped {dropped})"
            )),
            _ => {}
        }
        if let Some(second) = &second_after {
            if second != after {
                violations.push("I10: a second boot changed the state".to_owned());
            }
            for field in [
                "agents_crashed",
                "tasks_reconciled",
                "orphans_terminated",
                "process_records_dropped",
            ] {
                let quiet = second_recovery[field] == json!(0)
                    || second_recovery[field].as_array().is_some_and(Vec::is_empty);
                if !quiet {
                    violations.push(format!("I10: the second recovery still reports {field}"));
                }
            }
        }
    }
    if !alive_after_recovery.is_empty() {
        violations.push(format!(
            "I7: {} process(es) of the killed Cortex are still alive after recovery",
            alive_after_recovery.len()
        ));
    }
    if let Some(alive) = &reused_alive
        && alive.is_empty()
    {
        violations.push("I8: the program that owns a reused PID was ended".to_owned());
    }
    if !stale_after.is_empty() {
        violations.push(format!(
            "I11: {} partial write(s) left by the kill are still in the data directory: {stale_after:?}",
            stale_after.len()
        ));
    }
    if let Some(error) = first_boot_error {
        violations.push(format!("boot error: {error}"));
    }

    let record = json!({
        "scenario": scenario.name(),
        "variant": format!("{variant:?}"),
        "label": label,
        "kill_point": scenario.kill_point(),
        "host_pid": host_pid,
        "before": {
            "persisted": before.json(),
            "processes_launched": known.iter().map(Proc::json).collect::<Vec<_>>(),
            "alive_after_kill": alive_after_kill.iter().map(Proc::json).collect::<Vec<_>>(),
            "planted": planted_json,
        },
        "after": {
            "persisted": after.as_ref().map(Persisted::json),
            "recovery": recovery,
            "alive_after_recovery": alive_after_recovery.iter().map(Proc::json).collect::<Vec<_>>(),
            "alive_after_recovery_detail": alive_detail,
            "planted_alive_after_recovery": reused_alive.map(|alive| alive.iter().map(Proc::json).collect::<Vec<_>>()),
            "second_boot_recovery": second_recovery,
            "partial_writes_left": stale_after,
        },
        "violations": violations,
    });
    fs::write(
        layout.root.join("trial.json"),
        serde_json::to_string_pretty(&record).unwrap(),
    )
    .unwrap();
    record
}

/// Runs the trials of a test, writes their records and fails with every
/// violation of every trial.
fn run_trials(name: &str, trials: Vec<(Scenario, Variant, String)>) {
    let records: Vec<Value> = trials
        .iter()
        .map(|(scenario, variant, label)| trial(*scenario, *variant, label))
        .collect();
    fs::create_dir_all(report_dir()).unwrap();
    fs::write(
        report_dir().join(format!("{name}.json")),
        serde_json::to_string_pretty(&records).unwrap(),
    )
    .unwrap();
    let failures: Vec<String> = records
        .iter()
        .flat_map(|record| {
            let label = text(record, "label");
            record["violations"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(move |violation| format!("{label}: {violation}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The two repetitions of a kill point.
fn kill_trials(scenario: Scenario) {
    let trials = (1..=2)
        .map(|repetition| {
            (
                scenario,
                Variant::Kill,
                format!("{}-{repetition}", scenario.name()),
            )
        })
        .collect();
    run_trials(scenario.name(), trials);
}

/// Where in the first seconds of the churn the kill lands, in milliseconds.
const CHURN_DELAYS: [u64; 8] = [120, 260, 340, 470, 590, 730, 910, 1130];

// ---- The 20 trials at the defined kill points --------------------------------

#[test]
fn killed_while_idle() {
    kill_trials(Scenario::Idle);
}

#[test]
fn killed_while_an_agent_is_starting() {
    kill_trials(Scenario::Starting);
}

#[test]
fn killed_with_an_agent_ready() {
    kill_trials(Scenario::Ready);
}

#[test]
fn killed_with_two_agents_ready() {
    kill_trials(Scenario::ReadyTwo);
}

#[test]
fn killed_with_an_agent_ready_on_a_process_tree() {
    kill_trials(Scenario::ReadyTree);
}

#[test]
fn killed_with_an_agent_busy_on_a_running_task() {
    kill_trials(Scenario::Busy);
}

#[test]
fn killed_with_one_agent_busy_and_one_ready() {
    kill_trials(Scenario::BusyAndReady);
}

#[test]
fn killed_while_an_agent_is_stopping() {
    kill_trials(Scenario::Stopping);
}

#[test]
fn killed_with_an_agent_ready_on_a_pseudoconsole() {
    kill_trials(Scenario::Console);
}

#[test]
fn killed_together_with_the_runtime_process_tree() {
    kill_trials(Scenario::TreeKilledToo);
}

// ---- Beyond the defined points ----------------------------------------------

/// Whether a child created suspended and never put in a job of its own is
/// still alive after its parent, which the scenario says contained itself or
/// not, was killed.
fn suspended_child_outlives_the_kill(scenario: Scenario) -> bool {
    let layout = Layout::create(report_dir().join(scenario.name()));
    let mut child = spawn_host(scenario, &layout.root);
    let host_pid = reach_kill_point(&layout.root, &mut child);
    let suspended = descendants(&process_table(), host_pid);
    assert_eq!(
        suspended.len(),
        1,
        "the child made one process: {suspended:?}"
    );
    child.kill().unwrap();
    child.wait().unwrap();
    let settle = Instant::now() + OS_SETTLE;
    let mut alive = survivors(&suspended);
    while !alive.is_empty() && Instant::now() < settle {
        thread::sleep(Duration::from_millis(250));
        alive = survivors(&suspended);
    }
    clean_up(&alive);
    !alive.is_empty()
}

/// The race that churn finds, without the race: the process of a Cortex killed
/// inside `CreateProcess` is born before `assign` and is in no job of its own.
/// Born in the job of a Cortex that contained itself, it dies with it.
#[test]
fn a_contained_cortex_takes_a_child_still_suspended_with_it() {
    assert!(
        !suspended_child_outlives_the_kill(Scenario::SuspendedContained),
        "a suspended child survived a Cortex that contained itself"
    );
}

/// The control of the test above: without the containment the same child
/// outlives the kill, so the test above can fail.
#[test]
fn without_the_containment_a_child_still_suspended_outlives_the_kill() {
    assert!(
        suspended_child_outlives_the_kill(Scenario::SuspendedUncontained),
        "the control no longer shows the leak: the test above proves nothing"
    );
}

/// Kills at eight moments of a start/run/stop loop: the writes in flight,
/// the transitional states and the processes half made are the oracle's to
/// find, not the scenario's.
#[test]
fn killed_at_random_moments_of_a_start_and_stop_churn() {
    let trials = CHURN_DELAYS
        .iter()
        .enumerate()
        .map(|(index, delay)| {
            (
                Scenario::Churn,
                Variant::Churn(*delay),
                format!("churn-{}", index + 1),
            )
        })
        .collect();
    run_trials("churn", trials);
}

/// The path the Job Object makes unreachable in a real kill, with real
/// processes: a recorded process of the earlier run that is still alive is
/// ended with everything it started.
#[test]
fn a_live_survivor_of_the_earlier_run_is_ended_with_its_tree() {
    run_trials(
        "survivor",
        vec![(Scenario::Ready, Variant::Survivor, "survivor-1".to_owned())],
    );
}

/// A record whose PID belongs to another program now: the program is left
/// alone, the record is dropped, the Agent is crashed.
#[test]
fn a_pid_taken_over_by_another_program_is_never_touched() {
    run_trials(
        "reused_pid",
        vec![(
            Scenario::Ready,
            Variant::ReusedPid,
            "reused_pid-1".to_owned(),
        )],
    );
}
