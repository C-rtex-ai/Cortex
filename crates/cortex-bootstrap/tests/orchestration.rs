//! The basic orchestration through the real composition root (TODO S8): file
//! persistence, the dispatcher thread, the event bus and the boot recovery,
//! with the fake runtime that reports the end of each turn.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    Agent, AgentId, AgentState, AttemptOutcome, CreateAgentRequest, CreateObjectiveRequest,
    CreateTaskRequest, InteractionMode, ObjectiveStatus, PausePolicy, Project, TaskId, TaskState,
    TaskView,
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
        common::seed_verified_project(&dir, &self.project_dir());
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
            role: Default::default(),
        })
        .unwrap()
}

fn task(key: &str, depends_on: &[&str], agent: &AgentId) -> CreateTaskRequest {
    CreateTaskRequest {
        model: None,
        key: key.to_owned(),
        title: format!("Task {key}"),
        description: format!("Do {key}."),
        task_type: None,
        priority: None,
        depends_on: depends_on.iter().map(|d| (*d).to_owned()).collect(),
        assigned_agent_id: Some(agent.clone()),
        requirements: Vec::new(),
        outputs: Vec::new(),
        paths: Vec::new(),
        timeout_secs: None,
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
    let project = core.api().list_projects().unwrap().remove(0);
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
        view.executions.len() == 1 && view.task.status() == TaskState::Ready
    });
    assert_eq!(
        retrying.waiting.as_ref().unwrap().code,
        "waiting.retry_backoff"
    );
    second_session.set_turns(FakeTurns::Complete);
    let b_done = wait_status(&core, &b, TaskState::Completed);
    let c_done = wait_status(&core, &c, TaskState::Completed);

    let attempts = &b_done.executions;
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
            .contains("Handoffs from the tasks it depends on"),
        "B received A's result"
    );
    assert_eq!(c_done.executions[0].agent_id(), first.agent_id());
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
    assert!(cancelled.executions.is_empty());
    core.shutdown().unwrap();

    // Everything is in the objectives record and survives a restart.
    let rebooted = setup.boot(&fake);
    let objectives = rebooted.api().list_objectives().unwrap();
    assert_eq!(objectives.len(), 2);
    assert_eq!(objectives[0].status, ObjectiveStatus::Completed);
    assert_eq!(objectives[1].status, ObjectiveStatus::Cancelled);
    assert_eq!(objectives[0].tasks[1].executions.len(), 2);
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
    let project = core.api().list_projects().unwrap().remove(0);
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
    assert_eq!(view.executions.len(), 1);
    assert_eq!(view.executions[0].outcome(), Some(AttemptOutcome::Crashed));
    assert_eq!(
        view.executions[0].cause().unwrap().code,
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

    assert_eq!(done.executions.len(), 2, "one new attempt, never more");
    rebooted.shutdown().unwrap();
}

/// Sprint S06: an `objectives.json` written before Executions were an entity
/// (schema 2) is migrated at boot, before the recovery. Every attempt is
/// still there, as the Tasks screen and MCP read it, with the same states
/// and result; the one that ran when Cortex stopped ends `CRASHED`, once.
#[test]
fn objectives_written_before_executions_existed_load_with_the_same_state_after_a_boot() {
    let setup = Setup::new();
    let data_dir = setup.data_dir();
    let task = |id: &str, status: &str, attempts: Value, result: Value| {
        json!({
            "task_id": id, "objective_id": "o-1", "project_id": common::VERIFIED_PROJECT,
            "title": format!("Task {id}"), "description": "", "type": "implementation",
            "status": status, "priority": "normal", "dependencies": [],
            "requirements": [], "owner": "user", "parent_task_id": null,
            "assigned_agent_id": null,
            "retry_policy": {"max_retries": 1, "backoff_ms": 5000, "max_backoff_ms": 60000},
            "result": result, "attempts": attempts, "not_before": null, "cause": null,
            "created_at": 1_000, "updated_at": 4_000, "started_at": 2_000,
            "finished_at": null, "correlation_id": "c-1"
        })
    };
    let attempt = |id: &str, number: u32, outcome: Value| {
        json!({
            "execution_id": id, "attempt_number": number, "agent_id": "agent-gone",
            "runtime_id": RUNTIME, "session_id": "session-1", "process_refs": [],
            "started_at": 2_000,
            "finished_at": if outcome.is_null() { Value::Null } else { json!(3_000) },
            "outcome": outcome, "cause": null, "failure_class": null
        })
    };
    let mut failed = attempt("e-1", 1, json!("FAILED"));
    failed["cause"] = json!({"code": "runtime.turn_failed", "message": "no"});
    failed["failure_class"] = json!("retryable");
    let v2 = json!({
        "schema_version": 2,
        "objectives": [{
            "objective_id": "o-1", "project_id": common::VERIFIED_PROJECT,
            "title": "Legacy", "created_at": 1_000, "correlation_id": "c-1",
            "tasks": [
                task("t-1", "COMPLETED", json!([failed, attempt("e-2", 2, json!("COMPLETED"))]),
                     json!({"execution_id": "e-2", "text": "ok", "truncated": false})),
                task("t-2", "RUNNING", json!([attempt("e-3", 1, Value::Null)]), Value::Null),
            ]
        }]
    });
    let original = serde_json::to_vec(&v2).unwrap();
    fs::write(data_dir.join("objectives.json"), &original).unwrap();
    let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));

    let core = setup.boot(&fake);

    let objectives = core.api().list_objectives().unwrap();
    assert_eq!(objectives.len(), 1);
    let [done, recovered] = &objectives[0].tasks[..] else {
        panic!("two tasks: {objectives:?}");
    };
    assert_eq!(done.task.status(), TaskState::Completed);
    let result = done.task.result().unwrap();
    assert_eq!(
        (result.execution_id.as_str(), result.text.as_deref()),
        ("e-2", Some("ok"))
    );
    let outcomes =
        |view: &TaskView| -> Vec<_> { view.executions.iter().map(|e| e.outcome()).collect() };
    assert_eq!(
        outcomes(done),
        [
            Some(AttemptOutcome::Failed),
            Some(AttemptOutcome::Completed)
        ]
    );
    assert_eq!(done.executions[1].attempt_number(), 2);
    assert_eq!(recovered.task.status(), TaskState::Ready);
    assert_eq!(outcomes(recovered), [Some(AttemptOutcome::Crashed)]);
    assert_eq!(
        recovered.executions[0].cause().unwrap().code,
        "recovery.cortex_restart"
    );
    assert_eq!(
        fs::read(data_dir.join("objectives.v2.json.bak")).unwrap(),
        original,
        "the v2 file is kept, byte for byte"
    );
    let migrated = setup.logged("storage.objectives_migrated");
    assert_eq!(migrated.len(), 1);
    assert_eq!(migrated[0]["fields"]["from_schema_version"], 2);
    assert_eq!(migrated[0]["fields"]["to_schema_version"], 3);
    core.shutdown().unwrap();

    let again = setup.boot(&fake);
    assert_eq!(
        again.api().list_objectives().unwrap()[0].tasks[1]
            .executions
            .len(),
        1,
        "a second boot neither migrates nor ends anything again"
    );
    assert_eq!(setup.logged("storage.objectives_migrated").len(), 1);
    again.shutdown().unwrap();
}

/// The shutdown with a Task running: its attempt is cancelled with the stop
/// of its Agent and the Task waits for the next run; nothing runs after.
#[test]
fn a_shutdown_during_an_attempt_leaves_the_task_ready_for_the_next_run() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));
    fake.set_turns(FakeTurns::Hold);
    let core = setup.boot(&fake);
    let project = core.api().list_projects().unwrap().remove(0);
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
        view.executions[0].outcome(),
        Some(AttemptOutcome::Cancelled)
    );
    assert_eq!(view.executions[0].cause().unwrap().code, "agent.stopped");
    assert_eq!(
        rebooted.api().get_agent(worker.agent_id()).unwrap().state(),
        AgentState::Stopped
    );
    rebooted.shutdown().unwrap();
}

/// Sprint S15: the boot rebuilds the control state from the file. A pause and
/// a move made before a crash are still there, the attempt that ran when
/// Cortex ended is crashed once, and nothing starts, even with every Agent
/// started again, until a person resumes the Objective.
#[test]
fn a_pause_and_a_move_survive_a_crash_and_nothing_starts_until_the_resume() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));
    fake.set_turns(FakeTurns::Hold);
    let core = setup.boot(&fake);
    let project = core.api().list_projects().unwrap().remove(0);
    let worker = agent(&core, &project, "Worker");
    let spare = agent(&core, &project, "Spare");
    core.api().start_agent(worker.agent_id()).unwrap();
    let created = core
        .api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Paused by a person".to_owned(),
            tasks: vec![
                task("a", &[], worker.agent_id()),
                task("b", &["a"], worker.agent_id()),
            ],
        })
        .unwrap();
    let (a, b) = (
        created.tasks[0].task.task_id().clone(),
        created.tasks[1].task.task_id().clone(),
    );
    let objective_id = created.objective.objective_id().clone();
    wait_status(&core, &a, TaskState::Running);
    core.api()
        .pause_objective(&objective_id, PausePolicy::Drain, Some("lunch"))
        .unwrap();
    core.api()
        .reassign_task(&b, Some(spare.agent_id()), None, Some("spare is idle"))
        .unwrap();
    // A crash: nothing is stopped, only the states are persisted.
    drop(core);

    let rebooted = setup.boot(&fake);

    let objective = rebooted.api().list_objectives().unwrap().remove(0);
    assert_eq!(objective.status, ObjectiveStatus::Paused);
    let flow = objective.objective.flow();
    assert_eq!((flow.generation(), flow.reason()), (1, Some("lunch")));
    assert_eq!(flow.policy(), Some(PausePolicy::Drain));
    let ran = rebooted.api().get_task(&a).unwrap();
    assert_eq!(ran.task.status(), TaskState::Ready);
    assert_eq!(ran.executions.len(), 1);
    assert_eq!(ran.executions[0].outcome(), Some(AttemptOutcome::Crashed));
    assert_eq!(
        ran.executions[0].cause().unwrap().code,
        "recovery.cortex_restart",
        "the attempt that ran is ended once, by the boot"
    );
    let moved = rebooted.api().get_task(&b).unwrap();
    assert_eq!(moved.task.assigned_agent_id(), Some(spare.agent_id()));
    assert_eq!(moved.task.reassignments().len(), 1);
    assert_eq!(
        moved.task.reassignments()[0].reason.as_deref(),
        Some("spare is idle")
    );

    // Every Agent is back, and the paused Objective still starts nothing.
    fake.set_turns(FakeTurns::Complete);
    rebooted.api().start_agent(worker.agent_id()).unwrap();
    rebooted.api().start_agent(spare.agent_id()).unwrap();
    thread::sleep(Duration::from_millis(300));
    let held = rebooted.api().get_task(&a).unwrap();
    assert_eq!(held.executions.len(), 1, "no new attempt while paused");
    assert_eq!(held.waiting.unwrap().code, "waiting.objective_paused");

    rebooted
        .api()
        .resume_objective(&objective_id, None)
        .unwrap();
    let done = wait_status(&rebooted, &a, TaskState::Completed);
    assert_eq!(done.executions.len(), 2, "one new attempt, never more");
    let last = wait_status(&rebooted, &b, TaskState::Completed);
    assert_eq!(last.executions[0].agent_id(), spare.agent_id());
    assert_eq!(
        rebooted.api().list_objectives().unwrap()[0].status,
        ObjectiveStatus::Completed
    );
    rebooted.shutdown().unwrap();
}
