//! Agents on the installed Codex through the real composition root: real
//! files, Event Bus, Process Manager and Cortex API. Opt-in, because it calls
//! the model of a logged-in Codex (a few tokens):
//! `cargo test -p cortex-bootstrap --test codex -- --ignored`.
//! `codex.exe` is the first one in `PATH`, or `CORTEX_CODEX_EXECUTABLE`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    AgentState, CortexError, CreateAgentRequest, Event, InteractionMode, Subscription,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_runtime_codex::{CodexRuntime, RUNTIME_ID};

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
    /// turns the MCP server off: its port is a shared resource, and this test
    /// is not about it.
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

/// The `result` of the `n`th (from 1) `session.turn_completed` seen, if any.
fn turn_result(events: &Mutex<Vec<Event>>, n: usize) -> Option<String> {
    let events = events.lock().unwrap_or_else(PoisonError::into_inner);
    let completed = events
        .iter()
        .filter(|event| event.event_type == "session.turn_completed")
        .nth(n - 1)?;
    Some(completed.payload["result"].as_str()?.to_owned())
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

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + CLI_TIMEOUT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// Create → start (login check, no model call) → two turns of one
/// conversation (the second resumes the first's thread) → stop. No process is
/// left between turns, nor after the stop.
#[test]
#[ignore = "drives the installed and logged-in Codex CLI; run with --ignored"]
fn real_codex_remembers_across_turns_runs_no_process_between_them_and_stops_clean() {
    let setup = Setup::new();
    let executable = env::var_os("CORTEX_CODEX_EXECUTABLE").map(PathBuf::from);
    let core = start_with(setup.options(), |context| {
        vec![Arc::new(CodexRuntime::new(
            Arc::clone(&context.processes),
            executable,
        )) as Arc<dyn AgentRuntime>]
    })
    .unwrap();
    let (events, _subscription) = record_events(&core);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let agent = core
        .api()
        .create_agent(CreateAgentRequest {
            display_name: "Coder".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME_ID.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    let id = agent.agent_id();

    let ready = core.api().start_agent(id).unwrap();
    assert_eq!(ready.state(), AgentState::Ready);
    assert!(
        core.api().list_processes().unwrap().is_empty(),
        "the login check is gone when the agent is ready"
    );

    core.api()
        .send_to_agent(id, "Remember the word PINEAPPLE. Reply with exactly: NOTED")
        .unwrap();
    // A failed turn ends the wait at once, with what the CLI said (a usage
    // limit, a missing login), instead of a timeout.
    wait_until("the first turn", || {
        assert_eq!(
            count(&events, "session.turn_failed"),
            0,
            "the first turn failed: {}",
            failure_of(&events)
        );
        count(&events, "session.turn_completed") >= 1
    });
    assert!(
        turn_result(&events, 1).unwrap().contains("NOTED"),
        "{:?}",
        turn_result(&events, 1)
    );
    assert!(
        core.api().list_processes().unwrap().is_empty(),
        "no process between turns"
    );

    core.api()
        .send_to_agent(
            id,
            "Which word did I ask you to remember? Reply with that word only.",
        )
        .unwrap();
    wait_until("the second turn", || {
        count(&events, "session.turn_completed") >= 2
    });
    assert!(
        turn_result(&events, 2)
            .unwrap()
            .to_uppercase()
            .contains("PINEAPPLE"),
        "the second turn resumed the conversation: {:?}",
        turn_result(&events, 2)
    );
    let output = core.api().agent_output(id, None).unwrap();
    for answer in ["NOTED", "PINEAPPLE"] {
        assert!(
            output
                .lines
                .iter()
                .any(|line| line.text.to_uppercase().contains(answer)),
            "the output has {answer}: {:?}",
            output.lines
        );
    }
    assert_eq!(count(&events, "session.turn_failed"), 0);
    assert_eq!(
        core.api().get_agent(id).unwrap().state(),
        AgentState::Ready,
        "the session goes on after its turns"
    );
    wait_until("the second turn's process to be gone", || {
        core.api().list_processes().unwrap().is_empty()
    });

    let stopped = core.api().stop_agent(id).unwrap();
    assert_eq!(stopped.state(), AgentState::Stopped);
    assert!(core.api().list_processes().unwrap().is_empty());
    core.shutdown().unwrap();
}
