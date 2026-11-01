//! The Supervisor through the real composition root (S12, ADR 0028): the
//! system clock and its own thread, the file stores, the boot and the
//! shutdown, over the fake runtime that holds a turn. The unit tests of the
//! Application move a fake clock; this one waits for a real deadline, the
//! shortest a Task may declare.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    AgentState, CreateAgentRequest, CreateObjectiveRequest, CreateTaskRequest, InteractionMode,
    TaskId, TaskState, TaskView,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::{FakeRuntime, FakeTurns};
use serde_json::Value;

const RUNTIME: &str = "turn-runtime";
/// The deadline of the Task: the shortest the Core accepts.
const DEADLINE: Duration = Duration::from_secs(10);
const PATIENCE: Duration = Duration::from_secs(40);

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    /// The data directory, with the MCP server off: this test is not about it.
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
        let project = self.root.path().join("My Project");
        fs::create_dir_all(&project).unwrap();
        common::seed_verified_project(&dir, &project);
        dir
    }

    fn logged(&self, event: &str) -> Vec<Value> {
        fs::read_to_string(self.data_dir().join("logs").join("cortex.log"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|record| record["event"] == event)
            .collect()
    }
}

fn wait_for(core: &RunningCore, id: &TaskId, done: impl Fn(&TaskView) -> bool) -> TaskView {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let view = core.api().get_task(id).unwrap();
        if done(&view) {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "the task never got there: {view:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_held_turn_is_ended_at_its_declared_deadline_and_the_core_still_shuts_down_at_once() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));
    fake.set_turns(FakeTurns::Hold);
    let runtime = Arc::clone(&fake);
    let core = start_with(
        BootOptions {
            data_dir: Some(setup.data_dir()),
        },
        move |_| vec![runtime as Arc<dyn AgentRuntime>],
    )
    .unwrap();
    let project = core.api().list_projects().unwrap().remove(0);
    let agent = core
        .api()
        .create_agent(CreateAgentRequest {
            display_name: "Held".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    core.api().start_agent(agent.agent_id()).unwrap();
    let created = core
        .api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Never ends".to_owned(),
            tasks: vec![CreateTaskRequest {
                model: None,
                key: "a".to_owned(),
                title: "Task a".to_owned(),
                description: "Do a, and never say you did.".to_owned(),
                task_type: None,
                priority: None,
                depends_on: Vec::new(),
                assigned_agent_id: Some(agent.agent_id().clone()),
                requirements: Vec::new(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: Some(u32::try_from(DEADLINE.as_secs()).unwrap()),
                max_retries: Some(0),
            }],
        })
        .unwrap();
    let a = created.tasks[0].task.task_id().clone();

    wait_for(&core, &a, |view| view.task.status() == TaskState::Running);
    let running_since = Instant::now();
    let failed = wait_for(&core, &a, |view| view.task.status() == TaskState::Failed);

    assert!(
        running_since.elapsed() >= DEADLINE - Duration::from_secs(1),
        "not before its deadline: {:?}",
        running_since.elapsed()
    );
    assert_eq!(
        failed.task.cause().unwrap().code,
        "task.retries_exhausted",
        "no retry was allowed, so the failure is final"
    );
    let attempt = &failed.executions[0];
    assert_eq!(
        attempt.cause().unwrap().code,
        "supervisor.deadline_exceeded"
    );
    let deadline_events = setup.logged("supervisor.execution_ended");
    assert_eq!(
        deadline_events.len(),
        1,
        "one decision: {deadline_events:?}"
    );
    assert_eq!(
        deadline_events[0]["fields"]["cause"],
        "supervisor.deadline_exceeded"
    );
    assert!(
        !deadline_events[0].to_string().contains("Do a"),
        "nothing of the task's text in the record"
    );
    let patience_until = Instant::now() + PATIENCE;
    while core.api().get_agent(agent.agent_id()).unwrap().state() != AgentState::Stopped {
        assert!(
            Instant::now() < patience_until,
            "the agent was never stopped"
        );
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fake.sessions()[0].stops(), 1, "its process tree ended");
    let stored: Value = serde_json::from_str(
        &fs::read_to_string(setup.data_dir().join("objectives.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(stored["objectives"][0]["tasks"][0]["timeout_secs"], 10);
    assert_eq!(stored["objectives"][0]["executions"][0]["state"], "FAILED");

    let shutting_down = Instant::now();
    core.shutdown().unwrap();
    assert!(
        shutting_down.elapsed() < Duration::from_secs(10),
        "the Supervisor sleeps without a limit and still ends with the Core: {:?}",
        shutting_down.elapsed()
    );
}
