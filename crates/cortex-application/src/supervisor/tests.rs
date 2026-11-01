//! The Supervisor through the real Core components (Agent Manager, Session
//! registry, Orchestrator, dispatcher) over the fake runtimes and the fake
//! clock: a test moves the clock and runs a round itself, after waiting for
//! the Supervisor's own rounds to settle.

use cortex_domain::agent::{AgentConfig, AgentDraft, InteractionMode};
use cortex_domain::execution::ExecutionState;
use cortex_domain::ids::{ConversationId, ExecutionId, ProjectId, RuntimeId, SessionId, TaskId};
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::name::DisplayName;
use cortex_domain::ports::ClockPort;
use cortex_domain::supervision::HEARTBEAT_WINDOW_SECS;
use cortex_domain::task::{AttemptStart, ObjectiveDraft, RetryPolicy, TaskDraft, TaskPriority};
use cortex_domain::task::{TaskState, TaskType};
use cortex_domain::testing::{
    FakeRuntime, FakeRuntimeRegistry, FakeRuntimeSession, FakeTurns, SequentialIds,
};
use cortex_domain::time::Timestamp;
use cortex_domain::workspace::WORKSPACE_ISOLATION;
use serde_json::json;
use std::time::Instant;

use super::*;
use crate::fixture::{Fixture, RUNTIME, TURN_RUNTIME};
use crate::{Agent, CreateObjectiveRequest, CreateTaskRequest, ObjectiveView, TaskView};

const PATIENCE: Duration = Duration::from_secs(5);
/// A runtime that declares `heartbeat`.
const BEATING_RUNTIME: &str = "beating-runtime";
/// A per-turn one that runs a turn in a worktree.
const ISOLATING_RUNTIME: &str = "isolating-runtime";

fn fixture() -> Fixture {
    Fixture::with_runtimes(
        FakeRuntimeRegistry::with([RUNTIME])
            .with_runtime(FakeRuntime::with_turns(TURN_RUNTIME))
            .with_runtime(FakeRuntime::heartbeating(BEATING_RUNTIME))
            .with_runtime(FakeRuntime::isolating(ISOLATING_RUNTIME)),
    )
}

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("test"))
}

fn task(key: &str, timeout_secs: Option<u32>) -> CreateTaskRequest {
    CreateTaskRequest {
        model: None,
        key: key.to_owned(),
        title: format!("Task {key}"),
        description: format!("Do {key}."),
        task_type: None,
        priority: None,
        depends_on: Vec::new(),
        assigned_agent_id: None,
        requirements: Vec::new(),
        outputs: Vec::new(),
        paths: Vec::new(),
        timeout_secs,
        max_retries: None,
    }
}

/// A Task that writes `paths`, in its project's folder or, with `isolated`,
/// in a worktree of its own.
fn writing(
    key: &str,
    paths: &[&str],
    isolated: bool,
    timeout_secs: Option<u32>,
) -> CreateTaskRequest {
    CreateTaskRequest {
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        requirements: if isolated {
            vec![WORKSPACE_ISOLATION.to_owned()]
        } else {
            Vec::new()
        },
        ..task(key, timeout_secs)
    }
}

fn submit(fixture: &Fixture, tasks: Vec<CreateTaskRequest>) -> ObjectiveView {
    fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: fixture.project().project_id().clone(),
            title: "Ship it".to_owned(),
            tasks,
        })
        .unwrap()
}

fn id_of(view: &ObjectiveView, index: usize) -> TaskId {
    view.tasks[index].task.task_id().clone()
}

fn view(fixture: &Fixture, task_id: &TaskId) -> TaskView {
    fixture.api.get_task(task_id).unwrap()
}

fn wait_for(fixture: &Fixture, task_id: &TaskId, done: impl Fn(&TaskView) -> bool) -> TaskView {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let current = view(fixture, task_id);
        if done(&current) {
            return current;
        }
        assert!(
            Instant::now() < deadline,
            "the task never got there: {current:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_status(fixture: &Fixture, task_id: &TaskId, status: TaskState) -> TaskView {
    wait_for(fixture, task_id, |view| view.task.status() == status)
}

/// Waits until the Task runs its `attempt`th Execution (1 for the first).
fn wait_attempt(fixture: &Fixture, task_id: &TaskId, attempt: usize) -> TaskView {
    wait_for(fixture, task_id, |view| {
        view.task.status() == TaskState::Running && view.executions.len() == attempt
    })
}

/// Waits until `session` was sent `count` inputs: its turn is held then.
fn wait_sent(session: &FakeRuntimeSession, count: usize) {
    let deadline = Instant::now() + PATIENCE;
    while session.inputs().len() < count {
        assert!(Instant::now() < deadline, "the turn was never sent");
        thread::sleep(Duration::from_millis(5));
    }
}

/// A started Agent of `runtime_id` whose turns are held, and its session.
fn start_agent(fixture: &Fixture, runtime_id: &str) -> (Agent, Arc<FakeRuntimeSession>) {
    fixture.runtimes.fake(runtime_id).set_turns(FakeTurns::Hold);
    let created = fixture.agent_on(runtime_id);
    let agent = fixture.api.start_agent(created.agent_id()).unwrap();
    (agent, last_session(fixture, runtime_id))
}

/// The Agent stopped by the Supervisor starts again: a new session.
fn restart(fixture: &Fixture, agent: &Agent, runtime_id: &str) -> Arc<FakeRuntimeSession> {
    fixture.api.start_agent(agent.agent_id()).unwrap();
    last_session(fixture, runtime_id)
}

fn last_session(fixture: &Fixture, runtime_id: &str) -> Arc<FakeRuntimeSession> {
    fixture
        .runtimes
        .fake(runtime_id)
        .sessions()
        .last()
        .cloned()
        .expect("the agent started a session")
}

fn agent_state(fixture: &Fixture, agent: &Agent) -> AgentState {
    fixture.api.get_agent(agent.agent_id()).unwrap().state()
}

/// Lets the Supervisor's own rounds settle, then moves the clock, so a round
/// of the test is the one that sees the new time.
fn advance(fixture: &Fixture, millis: i64) {
    fixture.api.supervisor.wait_quiet();
    fixture.clock.advance(millis);
}

/// `millis` after the fake clock's now.
fn after(fixture: &Fixture, millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(fixture.clock.now().as_unix_millis() + millis)
}

fn events_of(fixture: &Fixture, kind: &str) -> Vec<cortex_domain::event::Event> {
    fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type == kind)
        .collect()
}

#[test]
fn an_attempt_past_the_deadline_its_task_declares_ends_then_and_its_agent_is_stopped() {
    let fixture = fixture();
    let (agent, session) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(&fixture, vec![task("a", Some(600))]);
    let a = id_of(&created, 0);
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);
    advance(&fixture, 599_999);
    fixture.bus.clear();

    assert_eq!(
        fixture.api.supervise_executions(),
        Some(Duration::from_millis(1)),
        "the next round is due exactly at the deadline"
    );
    assert_eq!(view(&fixture, &a).task.status(), TaskState::Running);
    assert!(
        events_of(&fixture, "task.ready").is_empty(),
        "nothing before it"
    );
    assert!(events_of(&fixture, "agent.stopping").is_empty());

    fixture.clock.advance(1);
    assert_eq!(fixture.api.supervise_executions(), None);

    let ended = view(&fixture, &a);
    let execution = &ended.executions[0];
    assert_eq!(execution.state(), ExecutionState::Failed);
    assert_eq!(
        execution.cause().unwrap().code,
        "supervisor.deadline_exceeded"
    );
    assert_eq!(execution.failure_class(), Some(FailureClass::Retryable));
    assert_eq!(
        ended.task.status(),
        TaskState::Ready,
        "the ceiling allows a retry"
    );
    assert_eq!(agent_state(&fixture, &agent), AgentState::Stopped);
    assert_eq!(session.stops(), 1, "the process tree ended");
    assert_eq!(fixture.slots.in_use(), 0, "and its slot came back");

    // One decision: the same correlation id in the events and in the log,
    // with the cause, and nothing of the task's text.
    let ready = events_of(&fixture, "task.ready").remove(0);
    assert_eq!(ready.payload["cause_code"], "supervisor.deadline_exceeded");
    assert_eq!(
        ready.payload["execution_id"],
        execution.execution_id().as_str()
    );
    let stopping = events_of(&fixture, "agent.stopping").remove(0);
    assert_eq!(stopping.correlation_id, ready.correlation_id);
    assert!(
        stopping.payload["reason"]
            .as_str()
            .unwrap()
            .contains("deadline")
    );
    let record = fixture
        .log
        .records()
        .into_iter()
        .find(|record| record.event == "supervisor.execution_ended")
        .unwrap();
    assert_eq!(record.correlation_id, ready.correlation_id);
    assert!(!format!("{record:?}").contains("Do a."));
}

#[test]
fn each_retry_is_a_new_execution_after_a_longer_jittered_backoff_and_the_ceiling_ends_the_loop() {
    let fixture = fixture();
    fixture.jitter.set(1_000);
    let (agent, mut session) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(
        &fixture,
        vec![
            CreateTaskRequest {
                max_retries: Some(2),
                ..task("a", Some(60))
            },
            CreateTaskRequest {
                depends_on: vec!["a".to_owned()],
                ..task("b", None)
            },
        ],
    );
    let (a, b) = (id_of(&created, 0), id_of(&created, 1));

    // The backoff doubles (5 s, 10 s) and the jitter takes half off each.
    for (attempt, backoff_ms) in [(1, 2_500), (2, 5_000)] {
        wait_attempt(&fixture, &a, attempt);
        wait_sent(&session, 1);
        advance(&fixture, 60_000);
        fixture.api.supervise_executions();
        let waiting = wait_status(&fixture, &a, TaskState::Ready);
        assert_eq!(
            waiting.task.not_before(),
            Some(after(&fixture, backoff_ms)),
            "attempt {attempt}"
        );
        assert_eq!(waiting.waiting.unwrap().code, "waiting.retry_backoff");
        assert_eq!(waiting.executions.len(), attempt);
        assert_eq!(agent_state(&fixture, &agent), AgentState::Stopped);

        session = restart(&fixture, &agent, TURN_RUNTIME);
        fixture.clock.advance(backoff_ms);
        fixture.api.dispatcher.wake();
    }
    wait_attempt(&fixture, &a, 3);
    wait_sent(&session, 1);
    advance(&fixture, 60_000);
    fixture.api.supervise_executions();

    let failed = wait_status(&fixture, &a, TaskState::Failed);
    assert_eq!(
        failed.task.cause().unwrap().code,
        "task.retries_exhausted",
        "the ceiling is max_retries"
    );
    assert_eq!(
        wait_status(&fixture, &b, TaskState::Failed)
            .task
            .cause()
            .unwrap()
            .code,
        "task.dependency_failed"
    );
    let executions = &failed.executions;
    assert_eq!(executions.len(), 3, "the original and two retries");
    for (index, execution) in executions.iter().enumerate() {
        assert_eq!(execution.state(), ExecutionState::Failed);
        assert_eq!(
            execution.parent_execution_id(),
            index
                .checked_sub(1)
                .map(|before| executions[before].execution_id())
        );
    }
    // Nothing starts a fourth: not another round, not the agent coming back,
    // not a day.
    restart(&fixture, &agent, TURN_RUNTIME);
    advance(&fixture, 86_400_000);
    assert_eq!(fixture.api.supervise_executions(), None);
    fixture.api.dispatcher.wake();
    fixture.api.dispatcher.wait_quiet();
    assert_eq!(view(&fixture, &a).executions.len(), 3);
}

#[test]
fn a_runtime_that_declares_a_heartbeat_is_ended_when_the_beats_stop_and_one_that_does_not_is_left_alone()
 {
    let fixture = fixture();
    let (beating, beats) = start_agent(&fixture, BEATING_RUNTIME);
    let (silent, quiet) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(
        &fixture,
        vec![
            CreateTaskRequest {
                assigned_agent_id: Some(beating.agent_id().clone()),
                ..task("beats", None)
            },
            CreateTaskRequest {
                assigned_agent_id: Some(silent.agent_id().clone()),
                ..task("quiet", None)
            },
        ],
    );
    let (beats_task, quiet_task) = (id_of(&created, 0), id_of(&created, 1));
    wait_attempt(&fixture, &beats_task, 1);
    wait_attempt(&fixture, &quiet_task, 1);
    wait_sent(&beats, 1);
    wait_sent(&quiet, 1);
    let window = i64::try_from(HEARTBEAT_WINDOW_SECS * 1_000).unwrap();

    advance(&fixture, window - 1);
    assert_eq!(
        fixture.api.supervise_executions(),
        Some(Duration::from_millis(1)),
        "a silent start is a stall once the window passes"
    );
    beats.emit_heartbeat();
    fixture.clock.advance(window - 1);
    assert_eq!(
        fixture.api.supervise_executions(),
        Some(Duration::from_millis(1)),
        "a beat starts the window again"
    );
    assert_eq!(
        view(&fixture, &beats_task).task.status(),
        TaskState::Running
    );

    fixture.clock.advance(1);
    fixture.api.supervise_executions();
    let lost = wait_status(&fixture, &beats_task, TaskState::Ready);
    let execution = &lost.executions[0];
    assert_eq!(execution.state(), ExecutionState::Crashed);
    assert_eq!(execution.cause().unwrap().code, "supervisor.heartbeat_lost");
    assert_eq!(agent_state(&fixture, &beating), AgentState::Stopped);
    assert_eq!(beats.stops(), 1);

    // Not measurable is not failing: a day later the other one still runs.
    fixture.clock.advance(86_400_000);
    assert_eq!(fixture.api.supervise_executions(), None);
    assert_eq!(
        view(&fixture, &quiet_task).task.status(),
        TaskState::Running
    );
    assert_eq!(agent_state(&fixture, &silent), AgentState::Busy);
    assert_eq!(quiet.stops(), 0);

    // A beat that comes after the end resurrects nothing.
    beats.emit_heartbeat();
    assert_eq!(
        fixture
            .sessions
            .heartbeat_of(beating.agent_id(), execution.execution_id()),
        None
    );
    assert_eq!(view(&fixture, &beats_task).task.status(), TaskState::Ready);
    assert_eq!(view(&fixture, &beats_task).executions.len(), 1);
}

#[test]
fn a_verdict_on_an_attempt_another_fact_ended_changes_nothing_and_spares_the_agent_that_moved_on() {
    let fixture = fixture();
    let (agent, session) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(&fixture, vec![task("a", Some(600)), task("b", None)]);
    let (a, b) = (id_of(&created, 0), id_of(&created, 1));
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);
    // The Supervisor read `a` as running...
    let objective = fixture.api.orchestrator.objective_of(&a, &cid()).unwrap();
    let stale_task = objective.task(&a).unwrap().clone();
    let stale = objective.running_execution(&a).unwrap().clone();

    // ...the user cancels it, its Agent is released, and `b` takes the Agent.
    fixture.api.cancel_task(&a).unwrap();
    wait_attempt(&fixture, &b, 1);
    wait_sent(&session, 2);
    advance(&fixture, 600_000);
    fixture.bus.clear();

    let done = fixture
        .api
        .end_overdue(&stale, &stale_task, Breach::Deadline, Liveness::Unknown);

    assert!(done, "an Execution already ended is nobody's to end again");
    assert_eq!(view(&fixture, &a).task.status(), TaskState::Cancelled);
    assert_eq!(
        view(&fixture, &a).executions[0].state(),
        ExecutionState::Cancelled
    );
    assert_eq!(view(&fixture, &b).task.status(), TaskState::Running);
    assert_eq!(agent_state(&fixture, &agent), AgentState::Busy, "b's Agent");
    assert_eq!(session.stops(), 0);
    assert!(events_of(&fixture, "agent.stopping").is_empty());
    assert!(events_of(&fixture, "task.ready").is_empty());
    assert_eq!(
        fixture.api.supervise_executions(),
        None,
        "b declares no timeout"
    );
}

#[test]
fn a_late_end_of_the_turn_does_not_bring_back_an_attempt_the_supervisor_ended() {
    let fixture = fixture();
    let (agent, session) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(&fixture, vec![task("a", Some(60))]);
    let a = id_of(&created, 0);
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);
    advance(&fixture, 60_000);
    fixture.api.supervise_executions();
    let ended = wait_status(&fixture, &a, TaskState::Ready);
    let execution_id = ended.executions[0].execution_id().clone();
    fixture.bus.clear();

    // The turn "ends" after all: its last words reach the Core late.
    fixture.api.publish(
        event_types::SESSION_TURN_COMPLETED,
        "Session",
        &cid(),
        json!({
            "execution_id": execution_id.as_str(),
            "agent_id": agent.agent_id().as_str(),
            "result": "done after all",
        }),
    );
    session.complete_turn("done after all");

    let after = view(&fixture, &a);
    assert_eq!(after.task.status(), TaskState::Ready, "no state came back");
    assert_eq!(after.executions.len(), 1);
    assert_eq!(after.executions[0].state(), ExecutionState::Failed);
    assert!(after.executions[0].result().is_none());
    assert!(events_of(&fixture, "task.completed").is_empty());
    assert!(events_of(&fixture, "verification.started").is_empty());
    assert_eq!(agent_state(&fixture, &agent), AgentState::Stopped);
}

#[test]
fn rounds_that_overlap_end_an_attempt_once() {
    let fixture = fixture();
    let (_agent, session) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(&fixture, vec![task("a", Some(60))]);
    let a = id_of(&created, 0);
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);
    advance(&fixture, 60_000);
    fixture.bus.clear();

    let rounds: Vec<_> = (0..8)
        .map(|_| {
            let api = Arc::clone(&fixture.api);
            thread::spawn(move || api.supervise_executions())
        })
        .collect();
    for round in rounds {
        round.join().unwrap();
    }

    let after = view(&fixture, &a);
    assert_eq!(after.task.status(), TaskState::Ready);
    assert_eq!(after.executions.len(), 1);
    assert_eq!(events_of(&fixture, "task.ready").len(), 1, "one decision");
    let ended = fixture
        .log
        .records()
        .into_iter()
        .filter(|record| record.event == "supervisor.execution_ended")
        .count();
    assert_eq!(ended, 1);
    assert_eq!(session.stops(), 1);
}

#[test]
fn a_task_that_writes_the_project_folder_is_blocked_for_a_person_and_never_looped() {
    let fixture = fixture();
    let (agent, mut session) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(&fixture, vec![writing("w", &["src"], false, Some(60))]);
    let w = id_of(&created, 0);
    wait_attempt(&fixture, &w, 1);
    wait_sent(&session, 1);
    advance(&fixture, 60_000);
    fixture.api.supervise_executions();

    let blocked = wait_status(&fixture, &w, TaskState::Blocked);

    assert_eq!(
        blocked.task.cause().unwrap().code,
        "supervisor.deadline_exceeded"
    );
    assert_eq!(blocked.executions.len(), 1);
    assert_eq!(blocked.task.not_before(), None, "no retry is scheduled");
    assert_eq!(agent_state(&fixture, &agent), AgentState::Stopped);
    assert_eq!(
        events_of(&fixture, "task.blocked").remove(0).payload["reason"],
        "the supervisor ended an attempt that may have changed the project folder"
    );
    // The Agent is back and a day passes: nothing is dispatched by itself.
    session = restart(&fixture, &agent, TURN_RUNTIME);
    advance(&fixture, 86_400_000);
    fixture.api.dispatcher.wake();
    fixture.api.dispatcher.wait_quiet();
    assert_eq!(view(&fixture, &w).executions.len(), 1);
    assert_eq!(session.inputs().len(), 0);

    // A person decides, and decides again if it stalls again.
    fixture.api.retry_task(&w, None, None).unwrap();
    wait_attempt(&fixture, &w, 2);
    wait_sent(&session, 1);
    advance(&fixture, 60_000);
    fixture.api.supervise_executions();
    let again = wait_status(&fixture, &w, TaskState::Blocked);
    assert_eq!(again.executions.len(), 2);
}

#[test]
fn the_end_of_an_isolated_attempt_frees_its_lease_and_slot_and_its_retry_reuses_the_worktree() {
    let fixture = fixture();
    let (isolating, mut session) = start_agent(&fixture, ISOLATING_RUNTIME);
    let (plain, plain_session) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(
        &fixture,
        vec![
            CreateTaskRequest {
                assigned_agent_id: Some(isolating.agent_id().clone()),
                ..writing("a", &["src"], true, Some(60))
            },
            CreateTaskRequest {
                assigned_agent_id: Some(plain.agent_id().clone()),
                ..writing("b", &["src/x.rs"], false, None)
            },
        ],
    );
    let (a, b) = (id_of(&created, 0), id_of(&created, 1));
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);
    let waiting = view(&fixture, &b);
    assert_eq!(waiting.waiting.unwrap().code, "waiting.paths_leased");
    let slots_in_use = fixture.slots.in_use();

    advance(&fixture, 60_000);
    fixture.api.supervise_executions();

    // Isolated, so the retry is safe: its work is in its worktree.
    let retried = wait_status(&fixture, &a, TaskState::Ready);
    assert_eq!(retried.executions[0].state(), ExecutionState::Failed);
    assert_eq!(agent_state(&fixture, &isolating), AgentState::Stopped);
    assert_eq!(
        fixture.slots.in_use(),
        slots_in_use - 1,
        "its slot came back"
    );
    assert_eq!(fixture.runtimes.fake(ISOLATING_RUNTIME).running(), 0);
    wait_attempt(&fixture, &b, 1);
    wait_sent(&plain_session, 1);
    assert!(
        fixture.workspaces.removed().is_empty(),
        "the worktree is kept"
    );
    // The lease is `b`'s now, until it ends.
    plain_session.complete_turn("done");
    wait_status(&fixture, &b, TaskState::Completed);

    session = restart(&fixture, &isolating, ISOLATING_RUNTIME);
    fixture.clock.advance(120_000);
    fixture.api.dispatcher.wake();
    wait_attempt(&fixture, &a, 2);
    wait_sent(&session, 1);
    let worktree = retried.executions[0].workspace().unwrap().clone();
    assert_eq!(
        fixture.workspaces.prepared(),
        [(a.clone(), None), (a.clone(), Some(worktree.clone()))],
        "the retry reopens the worktree the first attempt left"
    );
    assert_eq!(session.dirs(), [Some(worktree.path)]);
}

#[test]
fn an_attempt_the_supervisor_ended_and_could_not_stop_is_stopped_by_the_next_round() {
    let fixture = fixture();
    let (agent, session) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(&fixture, vec![task("a", Some(60))]);
    let a = id_of(&created, 0);
    let running = wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);
    advance(&fixture, 60_000);
    // The verdict was recorded and the process stopped before the stop.
    let objective = fixture.api.orchestrator.objective_of(&a, &cid()).unwrap();
    fixture
        .api
        .orchestrator
        .finish_attempt(
            running.executions[0].execution_id(),
            overdue_end(Breach::Deadline, objective.task(&a).unwrap(), 60),
            &cid(),
        )
        .unwrap();
    assert_eq!(agent_state(&fixture, &agent), AgentState::Busy);

    fixture.api.supervise_executions();

    assert_eq!(agent_state(&fixture, &agent), AgentState::Stopped);
    assert_eq!(session.stops(), 1);
    assert_eq!(view(&fixture, &a).executions.len(), 1, "no second verdict");
    fixture.api.supervise_executions();
    assert_eq!(session.stops(), 1, "and no second stop");
}

#[test]
fn after_a_restart_the_recovery_ends_the_attempt_once_and_the_supervisor_has_nothing_to_end() {
    let fixture = Fixture::starting();
    let startup = cid();
    let agent = fixture
        .agents
        .create(
            AgentDraft {
                display_name: DisplayName::parse("Left busy", "display_name", &startup).unwrap(),
                project_id: ProjectId::from_string("project"),
                runtime_id: RuntimeId::parse(TURN_RUNTIME, &startup).unwrap(),
                config: AgentConfig::default(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            },
            &startup,
        )
        .unwrap();
    for next in [AgentState::Starting, AgentState::Ready, AgentState::Busy] {
        fixture
            .agents
            .transition(agent.agent_id(), next, "earlier run", &startup)
            .unwrap();
    }
    let objective = fixture
        .api
        .orchestrator
        .create(
            ObjectiveDraft {
                project_id: ProjectId::from_string("project"),
                title: "Earlier".to_owned(),
                tasks: vec![TaskDraft {
                    key: "a".to_owned(),
                    title: "A".to_owned(),
                    description: String::new(),
                    task_type: TaskType::default(),
                    priority: TaskPriority::default(),
                    depends_on: Vec::new(),
                    assigned_agent_id: None,
                    requirements: Vec::new(),
                    outputs: Vec::new(),
                    paths: Vec::new(),
                    timeout_secs: Some(600),
                    model: None,
                    retry_policy: RetryPolicy::default(),
                }],
                origin: None,
            },
            &ConversationId::from_string("conversation-1"),
            &startup,
        )
        .unwrap();
    let a = objective.tasks()[0].task_id().clone();
    fixture
        .api
        .orchestrator
        .start_attempt(
            &a,
            AttemptStart {
                execution_id: ExecutionId::from_string("before-the-restart"),
                agent_id: agent.agent_id().clone(),
                runtime_id: agent.runtime_id().clone(),
                session_id: SessionId::from_string("old-session"),
                process_refs: Vec::new(),
                routing: None,
            },
            &startup,
        )
        .unwrap()
        .unwrap();
    // The Core was down well past the deadline.
    fixture.clock.advance(3_600_000);

    fixture.api.recover(&startup).unwrap();
    fixture
        .api
        .advance_lifecycle(CorePhase::Ready, &startup)
        .unwrap();
    fixture.api.supervisor.wait_quiet();
    fixture.bus.clear();

    assert_eq!(fixture.api.supervise_executions(), None);
    fixture.clock.advance(3_600_000);
    assert_eq!(fixture.api.supervise_executions(), None);
    let after = fixture.api.orchestrator.objective_of(&a, &startup).unwrap();
    let executions = after.executions_of(&a);
    assert_eq!(executions.len(), 1, "no attempt is duplicated");
    assert_eq!(
        executions[0].cause().unwrap().code,
        "recovery.cortex_restart",
        "the restart ended it, not the supervisor"
    );
    assert_eq!(
        after.failures(&a),
        1,
        "and it counts once toward the ceiling"
    );
    assert!(events_of(&fixture, "task.ready").is_empty());
    assert!(
        fixture
            .log
            .records()
            .iter()
            .all(|record| record.event != "supervisor.execution_ended")
    );
}

#[test]
fn the_supervisor_ends_an_overdue_attempt_on_its_own_thread_and_ends_with_the_core() {
    let fixture = fixture();
    let (agent, session) = start_agent(&fixture, TURN_RUNTIME);
    let created = submit(&fixture, vec![task("a", Some(60))]);
    let a = id_of(&created, 0);
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);
    advance(&fixture, 60_000);

    fixture.api.supervisor.wake();

    wait_status(&fixture, &a, TaskState::Ready);
    assert_eq!(
        view(&fixture, &a).executions[0].cause().unwrap().code,
        "supervisor.deadline_exceeded"
    );
    assert_eq!(agent_state(&fixture, &agent), AgentState::Stopped);

    let shutdown = cid();
    fixture
        .api
        .advance_lifecycle(CorePhase::Draining, &shutdown)
        .unwrap();
    assert!(!fixture.api.supervisor.ended(), "draining only pauses it");
    fixture
        .api
        .advance_lifecycle(CorePhase::Stopped, &shutdown)
        .unwrap();
    assert!(fixture.api.supervisor.ended(), "stopped, and joined");
    fixture.api.supervisor.stop();
}
