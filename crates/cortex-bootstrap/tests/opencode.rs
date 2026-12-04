//! Agents on the installed OpenCode (ACP, ADR 0009) through the real
//! composition root: real files, Event Bus, Process Manager and Cortex API.
//! Both tests are opt-in, they call a free model of the OpenCode Zen tier:
//! `cargo test -p cortex-bootstrap --test opencode -- --ignored`.
//!
//! The executable is found the way the adapter finds it (`PATH`, then the
//! native binary beside the npm shim); set `OPENCODE_EXE` to the full path of
//! `opencode.exe` to use another one.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    AgentState, CortexError, CreateAgentRequest, Event, InteractionMode, OutputStream, Project,
    Subscription,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_runtime_opencode::OpenCodeRuntime;

const RUNTIME: &str = "opencode";
/// A model of the free tier: no key, no cost.
const MODEL: &str = "opencode/big-pickle";
const CLI_TIMEOUT: Duration = Duration::from_secs(180);

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    /// The options of a Core whose data directory has a configuration that
    /// turns the MCP server off: its port is a shared resource, and these
    /// tests are not about it.
    fn options(&self) -> BootOptions {
        let data_dir = self.root.path().join("Cortex Data");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(
            data_dir.join("config.json"),
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
        BootOptions {
            data_dir: Some(data_dir),
        }
    }

    fn project_dir(&self) -> PathBuf {
        let dir = self.root.path().join("My Project");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A Core with only OpenCode registered, a Project and an Agent on `MODEL`.
    fn boot(&self) -> (RunningCore, Project, cortex_application::Agent) {
        let executable = env::var_os("OPENCODE_EXE").map(PathBuf::from);
        let core = start_with(self.options(), move |context| {
            vec![Arc::new(OpenCodeRuntime::new(
                Arc::clone(&context.processes),
                executable,
            )) as Arc<dyn AgentRuntime>]
        })
        .unwrap();
        let project = core
            .api()
            .create_project("Demo", &self.project_dir())
            .unwrap();
        let agent = core
            .api()
            .create_agent(CreateAgentRequest {
                display_name: "Coder".to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: RUNTIME.to_owned(),
                config: BTreeMap::from([("model".to_owned(), MODEL.to_owned())]),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap();
        (core, project, agent)
    }
}

fn record_events(core: &RunningCore) -> (Arc<Mutex<Vec<Event>>>, Subscription) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let subscription =
        core.api()
            .subscribe_events(Arc::new(move |event: &Event| -> Result<(), CortexError> {
                sink.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(event.clone());
                Ok(())
            }));
    (events, subscription)
}

fn count(events: &Mutex<Vec<Event>>, event_type: &str) -> usize {
    events
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|event| event.event_type == event_type)
        .count()
}

fn started_pid(events: &Mutex<Vec<Event>>) -> u32 {
    let events = events.lock().unwrap_or_else(PoisonError::into_inner);
    let started = events
        .iter()
        .rev()
        .find(|event| event.event_type == "process.started")
        .expect("process.started was published");
    u32::try_from(started.payload["pid"].as_u64().unwrap()).unwrap()
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + CLI_TIMEOUT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until `turns` turns of the agent completed; a failed turn is a failure
/// of the test.
fn wait_for_turns(events: &Mutex<Vec<Event>>, turns: usize) {
    wait_until("a turn to complete", || {
        assert_eq!(
            count(events, "session.turn_failed"),
            0,
            "a turn failed: {}",
            failure_of(events)
        );
        count(events, "session.turn_completed") >= turns
    });
}

/// What the first `session.turn_failed` says: its cause and message.
fn failure_of(events: &Mutex<Vec<Event>>) -> String {
    let events = events.lock().unwrap_or_else(PoisonError::into_inner);
    events
        .iter()
        .find(|event| event.event_type == "session.turn_failed")
        .map(|event| format!("{} - {}", event.payload["cause"], event.payload["message"]))
        .unwrap_or_default()
}

fn stdout_lines(core: &RunningCore, agent: &cortex_application::Agent) -> Vec<String> {
    core.api()
        .agent_output(agent.agent_id(), None)
        .unwrap()
        .lines
        .into_iter()
        .filter(|line| line.stream == OutputStream::Stdout)
        .map(|line| line.text)
        .collect()
}

/// Whether a process with this PID runs, asked of the OS without Cortex.
fn pid_is_running(pid: u32) -> bool {
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ 'running' }}"),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).contains("running")
}

/// Create → start (handshake and model, no model call) → two turns on the one
/// session → stop, with no process left.
#[test]
#[ignore = "drives the installed OpenCode CLI; run with --ignored"]
fn real_opencode_answers_two_turns_on_one_session_and_stops_without_leftovers() {
    let setup = Setup::new();
    let (core, _project, agent) = setup.boot();
    let (events, _subscription) = record_events(&core);
    let id = agent.agent_id();

    let ready = core.api().start_agent(id).unwrap();
    assert_eq!(ready.state(), AgentState::Ready);
    let pid = started_pid(&events);
    assert!(pid_is_running(pid));

    core.api()
        .send_to_agent(id, "Reply with exactly the word OK and nothing else.")
        .unwrap();
    wait_for_turns(&events, 1);
    assert!(
        stdout_lines(&core, &agent)
            .iter()
            .any(|line| line.contains("OK")),
        "the answer reached the agent output: {:?}",
        stdout_lines(&core, &agent)
    );

    core.api()
        .send_to_agent(id, "Now reply with exactly the word DONE and nothing else.")
        .unwrap();
    wait_for_turns(&events, 2);
    assert!(
        stdout_lines(&core, &agent)
            .iter()
            .any(|line| line.contains("DONE")),
        "the second answer reached the agent output: {:?}",
        stdout_lines(&core, &agent)
    );
    assert_eq!(
        count(&events, "process.started"),
        1,
        "one process, two turns"
    );

    let stopped = core.api().stop_agent(id).unwrap();
    assert_eq!(stopped.state(), AgentState::Stopped);
    assert!(!pid_is_running(pid), "opencode.exe outlived its session");
    assert!(core.api().list_processes().unwrap().is_empty());
    assert!(count(&events, "process.exited") >= 1);
    core.shutdown().unwrap();
}

/// OpenCode's build mode edits files without asking; the adapter makes it ask
/// and rejects the request, so the file is never written and the turn ends
/// normally (Cortex has no Permission System yet).
#[test]
#[ignore = "drives the installed OpenCode CLI; run with --ignored"]
fn real_opencode_is_denied_a_file_edit_and_the_turn_still_completes() {
    let setup = Setup::new();
    let (core, project, agent) = setup.boot();
    let (events, _subscription) = record_events(&core);
    let id = agent.agent_id();
    core.api().start_agent(id).unwrap();

    core.api()
        .send_to_agent(
            id,
            "Create a file named hello.txt in the current directory containing the word hi. \
             Use the write tool, not bash.",
        )
        .unwrap();
    wait_for_turns(&events, 1);

    let root = project.root_path().to_path_buf();
    assert!(
        !root.join("hello.txt").exists(),
        "the edit was made although it needs approval"
    );
    assert!(
        stdout_lines(&core, &agent)
            .iter()
            .any(|line| line.starts_with("Denied")),
        "the user is told what was denied (the model did not even try the edit, so the test proved nothing): {:?}",
        stdout_lines(&core, &agent)
    );
    let stopped = core.api().stop_agent(id).unwrap();
    assert_eq!(stopped.state(), AgentState::Stopped);
    assert!(core.api().list_processes().unwrap().is_empty());
    core.shutdown().unwrap();
}
