//! The basic orchestration through the real composition root (TODO S8): file
//! persistence, the dispatcher thread, the event bus and the boot recovery,
//! with the fake runtime that reports the end of each turn.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    Agent, AgentId, AgentState, AttemptOutcome, CreateAgentRequest, CreateObjectiveRequest,
    CreateTaskRequest, InteractionMode, ObjectiveStatus, Project, TaskId, TaskState, TaskView,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::{FakeRuntime, FakeTurns};
use serde_json::{Value, json};

const RUNTIME: &str = "turn-runtime";
/// Longer than the default retry backoff (5 s).
const PATIENCE: Duration = Duration::from_secs(20);

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    /// The data directory, with the MCP server off: these tests are not
    /// about it.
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

    fn project_dir(&self) -> PathBuf {
        let dir = self.root.path().join("My Project");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn boot(&self, fake: &Arc<FakeRuntime>) -> RunningCore {
        let fake = Arc::clone(fake);
        start_with(
            BootOptions {
                data_dir: Some(self.data_dir()),
            },
            move |_| vec![fake as Arc<dyn AgentRuntime>],
        )
        .unwrap()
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

fn agent(core: &RunningCore, project: &Project, name: &str) -> Agent {
    core.api()
        .create_agent(CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
        })
        .unwrap()
}

fn task(key: &str, depends_on: &[&str], agent: &AgentId) -> CreateTaskRequest {
    CreateTaskRequest {
        key: key.to_owned(),
        title: format!("Task {key}"),
        description: format!("Do {key}."),
        task_type: None,
        priority: None,
        depends_on: depends_on.iter().map(|d| (*d).to_owned()).collect(),
        assigned_agent_id: Some(agent.clone()),
        requirements: Vec::new(),
        max_retries: None,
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

fn wait_agent(core: &RunningCore, id: &AgentId, state: AgentState) {
    let deadline = Instant::now() + PATIENCE;
    while core.api().get_agent(id).unwrap().state() != state {
        assert!(
            Instant::now() < deadline,
            "the agent never became {state:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn wait_status(core: &RunningCore, id: &TaskId, status: TaskState) -> TaskView {
    wait_for(core, id, |view| view.task.status() == status)
}

/// TODO S8 validation: an objective of three Tasks, A → B and A → C, on two
/// Agents; B fails once and is retried; in another round a Task is
/// cancelled before it runs.
#[test]
fn an_objective_of_three_tasks_runs_on_two_agents_with_a_retry_and_a_cancellation() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));
    let core = setup.boot(&fake);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let first = agent(&core, &project, "First");
    let second = agent(&core, &project, "Second");
    core.api().start_agent(first.agent_id()).unwrap();
    core.api().start_agent(second.agent_id()).unwrap();
    let second_session = fake.sessions()[1].clone();
    second_session.set_turns(FakeTurns::Fail("flaky".to_owned()));

    let created = core
        .api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Build the feature".to_owned(),
            tasks: vec![
                task("a", &[], first.agent_id()),
                task("b", &["a"], second.agent_id()),
                task("c", &["a"], first.agent_id()),
            ],
        })
        .unwrap();
    let [a, b, c] = [0, 1, 2].map(|index| created.tasks[index].task.task_id().clone());

    wait_status(&core, &a, TaskState::Completed);
    let retrying = wait_for(&core, &b, |view| {
        view.task.attempts().len() == 1 && view.task.status() == TaskState::Ready
    });
    assert_eq!(
        retrying.waiting.as_ref().unwrap().code,
        "waiting.retry_backoff"
    );
    second_session.set_turns(FakeTurns::Complete);
    let b_done = wait_status(&core, &b, TaskState::Completed);
    let c_done = wait_status(&core, &c, TaskState::Completed);

    let attempts = b_done.task.attempts();
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].outcome(), Some(AttemptOutcome::Failed));
    assert_eq!(
        attempts[0].cause().unwrap().code,
        "runtime.turn_runtime_error"
    );
    assert_eq!(attempts[1].outcome(), Some(AttemptOutcome::Completed));
    assert_eq!(attempts[1].attempt_number(), 2);
    assert!(
        b_done
            .task
            .result()
            .unwrap()
            .text
            .as_deref()
            .unwrap()
            .contains("Results of the tasks it depends on"),
        "B received A's result"
    );
    assert_eq!(c_done.task.attempts()[0].agent_id(), first.agent_id());
    let objective = &core.api().list_objectives().unwrap()[0];
    assert_eq!(objective.status, ObjectiveStatus::Completed);
    // The attempt ends first, then its Agent is released.
    for id in [first.agent_id(), second.agent_id()] {
        wait_agent(&core, id, AgentState::Ready);
    }

    // Another round: the assigned Agent is stopped, the Task waits and is
    // cancelled before it ever runs.
    core.api().stop_agent(first.agent_id()).unwrap();
    let waiting = core
        .api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Later".to_owned(),
            tasks: vec![task("c", &[], first.agent_id())],
        })
        .unwrap();
    let late = waiting.tasks[0].task.task_id().clone();
    let view = core.api().get_task(&late).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert_eq!(view.waiting.unwrap().code, "waiting.agent_unavailable");

    let cancelled = core.api().cancel_task(&late).unwrap();

    assert_eq!(cancelled.task.status(), TaskState::Cancelled);
    assert!(cancelled.task.attempts().is_empty());
    core.shutdown().unwrap();

    // Everything is in the objectives record and survives a restart.
    let rebooted = setup.boot(&fake);
    let objectives = rebooted.api().list_objectives().unwrap();
    assert_eq!(objectives.len(), 2);
    assert_eq!(objectives[0].status, ObjectiveStatus::Completed);
    assert_eq!(objectives[1].status, ObjectiveStatus::Cancelled);
    assert_eq!(objectives[0].tasks[1].task.attempts().len(), 2);
    rebooted.shutdown().unwrap();
}

/// TODO 8.9: a Cortex that did not shut down left a Task `RUNNING`. The boot
/// ends its attempt once (`CRASHED`), the Task waits `READY`, and it runs
/// again only when an Agent is started: no attempt or Process is duplicated.
#[test]
fn a_restart_requeues_a_running_task_without_duplicating_its_attempt() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));
    fake.set_turns(FakeTurns::Hold);
    let core = setup.boot(&fake);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let worker = agent(&core, &project, "Worker");
    core.api().start_agent(worker.agent_id()).unwrap();
    let created = core
        .api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Interrupted by a crash".to_owned(),
            tasks: vec![task("a", &[], worker.agent_id())],
        })
        .unwrap();
    let id = created.tasks[0].task.task_id().clone();
    wait_status(&core, &id, TaskState::Running);
    assert_eq!(
        core.api().get_agent(worker.agent_id()).unwrap().state(),
        AgentState::Busy
    );
    // A crash: nothing is stopped, only the states are persisted.
    drop(core);

    let rebooted = setup.boot(&fake);

    let view = rebooted.api().get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert_eq!(view.task.attempts().len(), 1);
    assert_eq!(
        view.task.attempts()[0].outcome(),
        Some(AttemptOutcome::Crashed)
    );
    assert_eq!(
        view.task.attempts()[0].cause().unwrap().code,
        "recovery.cortex_restart"
    );
    let crashed = rebooted.api().get_agent(worker.agent_id()).unwrap();
    assert_eq!(crashed.state(), AgentState::Crashed);
    assert_eq!(crashed.current_execution_id(), None);
    let reconciled: Vec<_> = setup
        .logged("recovery.completed")
        .iter()
        .map(|record| record["fields"]["tasks_reconciled"].clone())
        .collect();
    assert_eq!(reconciled, [json!(0), json!(1)]);

    fake.set_turns(FakeTurns::Complete);
    rebooted.api().start_agent(worker.agent_id()).unwrap();
    let done = wait_status(&rebooted, &id, TaskState::Completed);

    assert_eq!(done.task.attempts().len(), 2, "one new attempt, never more");
    rebooted.shutdown().unwrap();
}

/// The shutdown with a Task running: its attempt is cancelled with the stop
/// of its Agent and the Task waits for the next run; nothing runs after.
#[test]
fn a_shutdown_during_an_attempt_leaves_the_task_ready_for_the_next_run() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));
    fake.set_turns(FakeTurns::Hold);
    let core = setup.boot(&fake);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let worker = agent(&core, &project, "Worker");
    core.api().start_agent(worker.agent_id()).unwrap();
    let created = core
        .api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Interrupted by the shutdown".to_owned(),
            tasks: vec![task("a", &[], worker.agent_id())],
        })
        .unwrap();
    let id = created.tasks[0].task.task_id().clone();
    wait_status(&core, &id, TaskState::Running);

    core.shutdown().unwrap();

    assert_eq!(fake.running(), 0, "no runtime process outlives the Core");
    let rebooted = setup.boot(&fake);
    let view = rebooted.api().get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert_eq!(
        view.task.attempts()[0].outcome(),
        Some(AttemptOutcome::Cancelled)
    );
    assert_eq!(
        view.task.attempts()[0].cause().unwrap().code,
        "agent.stopped"
    );
    assert_eq!(
        rebooted.api().get_agent(worker.agent_id()).unwrap().state(),
        AgentState::Stopped
    );
    rebooted.shutdown().unwrap();
}
