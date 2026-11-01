//! The Domain's `AgentManager` over the real Infrastructure adapters: Agent
//! state survives a restart and its events reach subscribers through the bus.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use cortex_domain::agent::{AgentConfig, AgentDraft, AgentRole, InteractionMode};
use cortex_domain::agent_manager::{AgentDefinitionUpdate, AgentManager};
use cortex_domain::error::CortexError;
use cortex_domain::event::{Event, Subscription};
use cortex_domain::ids::{CorrelationId, ProjectId, RuntimeId};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::name::DisplayName;
use cortex_domain::ports::{EventBusPort, LogPort, LogRecord, StoragePort};
use cortex_domain::testing::{FakeClock, SequentialIds};
use cortex_domain::time::Timestamp;
use cortex_infrastructure::event_bus::InMemoryEventBus;
use cortex_infrastructure::filesystem::LocalFilesystem;
use cortex_infrastructure::repositories::FileAgentRepository;
use cortex_infrastructure::storage::FileStorage;
use serde_json::json;

struct DiscardLog;

impl LogPort for DiscardLog {
    fn log(&self, _record: LogRecord) {}
}

/// Everything a running Core would hold, built over `data_dir`.
struct Stack {
    manager: AgentManager,
    bus: Arc<InMemoryEventBus>,
    clock: Arc<FakeClock>,
}

impl Stack {
    fn start(data_dir: &Path, clock_millis: i64) -> Self {
        let storage: Arc<dyn StoragePort> = Arc::new(FileStorage::new(
            data_dir.to_path_buf(),
            Arc::new(LocalFilesystem),
        ));
        let bus = Arc::new(InMemoryEventBus::new(Arc::new(DiscardLog)));
        let clock = Arc::new(FakeClock::new(clock_millis));
        let manager = AgentManager::new(
            Arc::new(FileAgentRepository::new(storage)),
            bus.clone(),
            clock.clone(),
            Arc::new(SequentialIds::new("id")),
        );
        Self {
            manager,
            bus,
            clock,
        }
    }

    /// Records every event published until the subscription is dropped.
    fn collect_events(&self) -> (Arc<Mutex<Vec<Event>>>, Subscription) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let subscription = self.bus.subscribe(Arc::new(move |event: &Event| {
            sink.lock().unwrap().push(event.clone());
            Ok::<(), CortexError>(())
        }));
        (events, subscription)
    }
}

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("corr"))
}

fn draft() -> AgentDraft {
    AgentDraft {
        display_name: DisplayName::parse("Reviewer", "name", &cid()).unwrap(),
        project_id: ProjectId::from_string("project-1"),
        runtime_id: RuntimeId::parse("test-runtime", &cid()).unwrap(),
        config: AgentConfig::parse(
            BTreeMap::from([("model".to_owned(), "fast".to_owned())]),
            &cid(),
        )
        .unwrap(),
        interaction: InteractionMode::Structured,
        role: Default::default(),
    }
}

#[test]
fn an_agent_keeps_its_state_definition_and_timestamps_across_a_restart() {
    let dir = tempfile::Builder::new()
        .prefix("cortex data ")
        .tempdir()
        .unwrap();
    let stack = Stack::start(dir.path(), 1_000);
    let (events, subscription) = stack.collect_events();
    let creation = cid();
    let created = stack.manager.create(draft(), &creation).unwrap();
    stack.clock.set(2_000);
    stack
        .manager
        .transition(created.agent_id(), AgentState::Starting, "start", &cid())
        .unwrap();
    stack.clock.set(3_000);
    let ready = stack
        .manager
        .transition(created.agent_id(), AgentState::Ready, "handshake", &cid())
        .unwrap();
    assert_eq!(ready.state(), AgentState::Ready);
    drop(subscription);
    let observed: Vec<_> = events
        .lock()
        .unwrap()
        .iter()
        .map(|event| (event.event_type, event.timestamp))
        .collect();
    drop(stack);

    let restarted = Stack::start(dir.path(), 9_000);
    let listed = restarted.manager.list(&cid()).unwrap();
    let loaded = restarted.manager.get(created.agent_id(), &cid()).unwrap();

    assert_eq!(listed, std::slice::from_ref(&ready));
    assert_eq!(loaded, ready);
    assert_eq!(loaded.state(), AgentState::Ready);
    assert_eq!(loaded.display_name(), created.display_name());
    assert_eq!(loaded.config(), created.config());
    assert_eq!(loaded.created_at(), Timestamp::from_unix_millis(1_000));
    assert_eq!(loaded.updated_at(), Timestamp::from_unix_millis(3_000));
    assert_eq!(
        observed,
        [
            ("agent.created", Timestamp::from_unix_millis(1_000)),
            ("agent.state_changed", Timestamp::from_unix_millis(2_000)),
            ("agent.starting", Timestamp::from_unix_millis(2_000)),
            ("agent.state_changed", Timestamp::from_unix_millis(3_000)),
            ("agent.ready", Timestamp::from_unix_millis(3_000)),
        ]
    );
}

#[test]
fn events_reach_a_subscriber_through_the_real_bus_with_their_correlation_id() {
    let dir = tempfile::tempdir().unwrap();
    let stack = Stack::start(dir.path(), 1_000);
    let (events, _subscription) = stack.collect_events();
    let creation = cid();
    let transition = CorrelationId::generate(&SequentialIds::new("transition"));
    let created = stack.manager.create(draft(), &creation).unwrap();

    stack
        .manager
        .transition(
            created.agent_id(),
            AgentState::Starting,
            "start",
            &transition,
        )
        .unwrap();

    let events = events.lock().unwrap();
    let summary: Vec<_> = events
        .iter()
        .map(|event| (event.event_type, event.correlation_id.clone()))
        .collect();
    assert_eq!(
        summary,
        [
            ("agent.created", creation),
            ("agent.state_changed", transition.clone()),
            ("agent.starting", transition),
        ]
    );
    assert_eq!(
        events[2].payload,
        json!({
            "agent_id": created.agent_id().as_str(),
            "from": "CREATED",
            "to": "STARTING",
            "reason": "start",
        })
    );
}

/// ADR 0035: the role is part of the Agent's record, so it survives a restart
/// and an edit, a Worker's file is what it always was, and a file written
/// before the role existed reads as Workers.
#[test]
fn the_orchestrator_role_survives_a_restart_and_a_workers_record_carries_no_role() {
    let dir = tempfile::tempdir().unwrap();
    let stack = Stack::start(dir.path(), 1_000);
    let conductor = stack
        .manager
        .create(
            AgentDraft {
                role: AgentRole::Orchestrator,
                ..draft()
            },
            &cid(),
        )
        .unwrap();
    let worker = stack.manager.create(draft(), &cid()).unwrap();
    let promoted = stack
        .manager
        .update_definition(
            worker.agent_id(),
            AgentDefinitionUpdate {
                display_name: None,
                config: None,
                interaction: None,
                role: Some(AgentRole::Orchestrator),
            },
            &cid(),
        )
        .unwrap();
    drop(stack);

    // On disk: only an Orchestrator names its role.
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("agents.json")).unwrap())
            .unwrap();
    let records = stored["agents"].as_array().unwrap();
    assert_eq!(records[0]["role"], "orchestrator");
    assert_eq!(records[1]["role"], "orchestrator", "the edit was written");

    let restarted = Stack::start(dir.path(), 9_000);
    assert_eq!(
        restarted
            .manager
            .get(conductor.agent_id(), &cid())
            .unwrap()
            .role(),
        AgentRole::Orchestrator
    );
    let reloaded = restarted.manager.get(worker.agent_id(), &cid()).unwrap();
    assert_eq!(reloaded, promoted);
    // And back: demoting writes a Worker's record again, with no role.
    restarted
        .manager
        .update_definition(
            worker.agent_id(),
            AgentDefinitionUpdate {
                display_name: None,
                config: None,
                interaction: None,
                role: Some(AgentRole::Worker),
            },
            &cid(),
        )
        .unwrap();
    drop(restarted);
    let stored: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("agents.json")).unwrap())
            .unwrap();
    assert!(stored["agents"][1].get("role").is_none());
    assert_eq!(
        stored["schema_version"], 1,
        "the schema version is unchanged"
    );
}

#[test]
fn an_agents_file_written_before_the_role_existed_loads_as_workers_and_a_paused_agent_persists() {
    let dir = tempfile::tempdir().unwrap();
    let stack = Stack::start(dir.path(), 1_000);
    let created = stack.manager.create(draft(), &cid()).unwrap();
    for state in [AgentState::Starting, AgentState::Ready, AgentState::Paused] {
        stack
            .manager
            .transition(created.agent_id(), state, "seed", &cid())
            .unwrap();
    }
    drop(stack);

    // The file as an older Cortex wrote it: no `role` anywhere.
    let path = dir.path().join("agents.json");
    let stored = std::fs::read_to_string(&path).unwrap();
    assert!(!stored.contains("\"role\""));

    let restarted = Stack::start(dir.path(), 9_000);
    let loaded = restarted.manager.get(created.agent_id(), &cid()).unwrap();
    assert_eq!(loaded.role(), AgentRole::Worker);
    assert_eq!(
        loaded.state(),
        AgentState::Paused,
        "PAUSED is a persisted state"
    );
}
