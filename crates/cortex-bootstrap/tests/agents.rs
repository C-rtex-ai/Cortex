//! Starts the real Core (real files, Event Bus and Cortex API) and manages
//! Projects and Agents across restarts of the same data directory.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::slice;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;

use cortex_application::{
    AgentState, CortexError, CreateAgentRequest, Event, InteractionMode, Project, Subscription,
    UpdateAgentRequest,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_isolated, start_with};
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::FakeRuntime;
use serde_json::Value;

const RUNTIME: &str = "test-runtime";

fn data_dir(root: &tempfile::TempDir) -> PathBuf {
    // Spaces in paths are the norm on Windows (Plan §47.3).
    root.path().join("Cortex Data")
}

fn project_dir(root: &tempfile::TempDir) -> PathBuf {
    let dir = root.path().join("My Project");
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes a configuration that turns the MCP server off, unless there is one:
/// its port is a shared resource, and these tests are not about it.
fn without_mcp(data_dir: &Path) {
    let config = data_dir.join("config.json");
    if !config.exists() {
        fs::create_dir_all(data_dir).unwrap();
        fs::write(
            &config,
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
    }
}

fn boot(data_dir: &Path) -> RunningCore {
    without_mcp(data_dir);
    start_with(
        BootOptions {
            data_dir: Some(data_dir.to_path_buf()),
        },
        |_| vec![Arc::new(FakeRuntime::new(RUNTIME)) as Arc<dyn AgentRuntime>],
    )
    .expect("core starts")
}

fn config<const N: usize>(entries: [(&str, &str); N]) -> BTreeMap<String, String> {
    entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

fn create_request(
    name: &str,
    project: &Project,
    runtime_id: &str,
    entries: BTreeMap<String, String>,
) -> CreateAgentRequest {
    CreateAgentRequest {
        display_name: name.to_owned(),
        project_id: project.project_id().clone(),
        runtime_id: runtime_id.to_owned(),
        config: entries,
        interaction: InteractionMode::Structured,
        role: Default::default(),
    }
}

/// Everything the Core publishes from now on, in publication order.
fn record_events(core: &RunningCore) -> (Arc<Mutex<Vec<Event>>>, Subscription) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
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

/// The events of the commands under test. The health checks the boot starts
/// in the background (`runtime.health_changed`, ADR 0009) land at any moment
/// and are not theirs.
fn published(events: &Mutex<Vec<Event>>) -> Vec<Event> {
    events
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|event| event.event_type != "runtime.health_changed")
        .cloned()
        .collect()
}

fn event_types(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|event| event.event_type).collect()
}

fn logged(data_dir: &Path) -> Vec<Value> {
    fs::read_to_string(data_dir.join("logs").join("cortex.log"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn projects_and_agents_persist_across_restarts() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    let project_dir = project_dir(&root);

    let core = boot(&data_dir);
    let (events, _subscription) = record_events(&core);
    let project = core.api().create_project("Demo", &project_dir).unwrap();
    let reviewer = core
        .api()
        .create_agent(create_request(
            "Reviewer",
            &project,
            RUNTIME,
            config([("model", "fast")]),
        ))
        .unwrap();
    let writer = core
        .api()
        .create_agent(create_request("Writer", &project, RUNTIME, config([])))
        .unwrap();

    assert_eq!(
        core.api().list_projects().unwrap(),
        slice::from_ref(&project)
    );
    assert_eq!(
        core.api().list_agents().unwrap(),
        [reviewer.clone(), writer.clone()]
    );
    let created = published(&events);
    assert_eq!(event_types(&created), ["agent.created", "agent.created"]);
    assert_eq!(created[0].payload["agent_id"], reviewer.agent_id().as_str());
    assert_eq!(created[1].payload["agent_id"], writer.agent_id().as_str());
    assert_ne!(created[0].correlation_id, created[1].correlation_id);

    let reviewer = core
        .api()
        .update_agent_config(
            reviewer.agent_id(),
            UpdateAgentRequest {
                display_name: None,
                config: Some(config([("model", "deep")])),
                interaction: None,
                role: None,
            },
        )
        .unwrap();
    assert_eq!(reviewer.config().get("model"), Some("deep"));
    let agents = core.api().list_agents().unwrap();
    assert_eq!(agents, [reviewer.clone(), writer.clone()]);
    core.shutdown().unwrap();

    let core = boot(&data_dir);
    assert_eq!(
        core.api().list_projects().unwrap(),
        slice::from_ref(&project)
    );
    assert_eq!(core.api().list_agents().unwrap(), agents);

    let (events, _subscription) = record_events(&core);
    core.api().remove_agent(writer.agent_id()).unwrap();
    let removed = published(&events);
    assert_eq!(event_types(&removed), ["agent.removed"]);
    assert_eq!(removed[0].payload["agent_id"], writer.agent_id().as_str());
    let error = core.api().get_agent(writer.agent_id()).unwrap_err();
    assert_eq!(error.code(), "agent.not_found");
    core.shutdown().unwrap();

    let core = boot(&data_dir);
    assert_eq!(core.api().list_agents().unwrap(), [reviewer]);
    core.shutdown().unwrap();
}

#[test]
fn rejected_commands_persist_nothing_and_are_logged_once() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    let project_dir = project_dir(&root);

    let core = boot(&data_dir);
    let (events, _subscription) = record_events(&core);
    let project = core.api().create_project("Demo", &project_dir).unwrap();
    let missing_folder = core
        .api()
        .create_project("Demo", &root.path().join("Missing Folder"))
        .unwrap_err();
    let relative_folder = core
        .api()
        .create_project("Demo", Path::new("relative folder"))
        .unwrap_err();
    let unknown_runtime = core
        .api()
        .create_agent(create_request(
            "Agent",
            &project,
            "other-runtime",
            config([]),
        ))
        .unwrap_err();
    let blank_name = core
        .api()
        .create_agent(create_request("   ", &project, RUNTIME, config([])))
        .unwrap_err();

    let rejected = [
        (missing_folder, "project.invalid_root"),
        (relative_folder, "project.invalid_root"),
        (unknown_runtime, "agent.runtime_not_registered"),
        (blank_name, "validation.invalid_name"),
    ];
    for (error, code) in &rejected {
        assert_eq!(error.code(), *code);
    }
    assert_eq!(
        core.api().list_projects().unwrap(),
        slice::from_ref(&project)
    );
    assert!(core.api().list_agents().unwrap().is_empty());
    assert!(published(&events).is_empty());
    core.shutdown().unwrap();

    let failures: Vec<Value> = logged(&data_dir)
        .into_iter()
        .filter(|record| record["event"] == "api.command_failed")
        .collect();
    assert_eq!(failures.len(), rejected.len());
    for ((error, code), record) in rejected.iter().zip(&failures) {
        assert_eq!(record["fields"]["code"], *code);
        assert_eq!(record["correlation_id"], error.correlation_id().as_str());
    }

    let core = boot(&data_dir);
    assert_eq!(core.api().list_projects().unwrap(), [project]);
    assert!(core.api().list_agents().unwrap().is_empty());
    core.shutdown().unwrap();
}

#[test]
fn a_shut_down_core_refuses_commands_so_it_cannot_write_into_a_data_dir_it_released() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    let project_dir = project_dir(&root);
    let core = boot(&data_dir);
    let project = core.api().create_project("Demo", &project_dir).unwrap();
    core.shutdown().unwrap();
    let log_after_shutdown = logged(&data_dir);

    let late_write = core
        .api()
        .create_agent(create_request("Late", &project, RUNTIME, config([])))
        .unwrap_err();
    let late_read = core.api().list_agents().unwrap_err();

    assert_eq!(late_write.code(), "core.not_ready");
    assert_eq!(late_read.code(), "core.not_ready");
    assert_eq!(logged(&data_dir), log_after_shutdown);
    let second = boot(&data_dir);
    assert!(second.api().list_agents().unwrap().is_empty());
    assert_eq!(second.api().list_projects().unwrap(), [project]);
    second.shutdown().unwrap();
}

/// A command admitted before the shutdown finishes before the data directory
/// is released, and no new command is admitted meanwhile (I-L3).
#[test]
fn shutdown_waits_for_the_command_in_flight_and_refuses_new_ones() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    let project_dir = project_dir(&root);
    let core = boot(&data_dir);
    let project = core.api().create_project("Demo", &project_dir).unwrap();
    // Subscribers run inside the publishing command, so blocking this one on
    // `agent.created` keeps `create_agent` in flight; `core.shutdown_started`
    // must go through.
    let (entered, wait_entered) = mpsc::channel();
    let (release, wait_release) = mpsc::channel::<()>();
    let wait_release = Mutex::new(wait_release);
    let _subscription =
        core.api()
            .subscribe_events(Arc::new(move |event: &Event| -> Result<(), CortexError> {
                if event.event_type == "agent.created" {
                    entered.send(()).unwrap();
                    wait_release.lock().unwrap().recv().unwrap();
                }
                Ok(())
            }));

    let slow = thread::scope(|scope| {
        let command = scope.spawn(|| {
            core.api()
                .create_agent(create_request("Slow", &project, RUNTIME, config([])))
        });
        wait_entered.recv().unwrap();
        let shutdown = scope.spawn(|| core.shutdown());
        while core.api().phase() != CorePhase::Draining {
            thread::yield_now();
        }

        let late = core
            .api()
            .create_agent(create_request("Late", &project, RUNTIME, config([])))
            .unwrap_err();
        assert_eq!(late.code(), "core.not_ready");
        assert!(!shutdown.is_finished());
        assert_eq!(core.api().phase(), CorePhase::Draining);

        release.send(()).unwrap();
        let slow = command.join().unwrap().unwrap();
        shutdown.join().unwrap().unwrap();
        slow
    });

    assert_eq!(core.api().phase(), CorePhase::Stopped);
    let second = boot(&data_dir);
    assert_eq!(second.api().list_agents().unwrap(), [slow]);
    second.shutdown().unwrap();
}

/// Production registers Claude Code whether or not it is installed (I-L5):
/// creating an Agent for it starts nothing.
#[test]
fn production_start_registers_only_claude_code() {
    let root = tempfile::tempdir().unwrap();
    let project_dir = project_dir(&root);
    without_mcp(&data_dir(&root));
    let core = start_isolated(BootOptions {
        data_dir: Some(data_dir(&root)),
    })
    .expect("core starts");
    let project = core.api().create_project("Demo", &project_dir).unwrap();

    let created = core
        .api()
        .create_agent(create_request("Agent", &project, "claude-code", config([])))
        .unwrap();
    let error = core
        .api()
        .create_agent(create_request("Agent", &project, RUNTIME, config([])))
        .unwrap_err();

    assert_eq!(created.state(), AgentState::Created);
    assert_eq!(error.code(), "agent.runtime_not_registered");
    core.shutdown().unwrap();
}
