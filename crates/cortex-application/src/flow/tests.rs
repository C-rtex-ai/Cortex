//! The flow control of an Objective through the real Core components (Agent
//! Manager, Session registry, Orchestrator, dispatcher, Supervisor) over the
//! fake runtimes and the fake clock (S15, ADR 0033): a test moves the clock
//! and runs a Supervisor round itself, after the rounds of its own settle.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::event::Event;
use cortex_domain::hook::HookOrigin;
use cortex_domain::ids::SessionId;
use cortex_domain::lifecycle::AgentState;
use cortex_domain::task::{AttemptEnd, AttemptOutcome, TaskState};
use cortex_domain::testing::{FakeRuntimeSession, FakeTurns, SequentialIds};

use super::*;
use crate::fixture::{Fixture, TURN_RUNTIME};
use crate::{
    Agent, CreateObjectiveRequest, CreateTaskRequest, ObjectiveStatus, ObjectiveView, TaskView,
};

const PATIENCE: Duration = Duration::from_secs(5);

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("test"))
}

fn task(key: &str, depends_on: &[&str]) -> CreateTaskRequest {
    CreateTaskRequest {
        model: None,
        key: key.to_owned(),
        title: format!("Task {key}"),
        description: format!("Do {key}."),
        task_type: None,
        priority: None,
        depends_on: depends_on.iter().map(|d| (*d).to_owned()).collect(),
        assigned_agent_id: None,
        requirements: Vec::new(),
        outputs: Vec::new(),
        paths: Vec::new(),
        timeout_secs: None,
        max_retries: None,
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

fn objective_id(view: &ObjectiveView) -> ObjectiveId {
    view.objective.objective_id().clone()
}

fn view(fixture: &Fixture, task_id: &TaskId) -> TaskView {
    fixture.api.get_task(task_id).unwrap()
}

fn stored(fixture: &Fixture) -> ObjectiveView {
    fixture.api.list_objectives().unwrap().remove(0)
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

fn last_session(fixture: &Fixture) -> Arc<FakeRuntimeSession> {
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .sessions()
        .last()
        .cloned()
        .expect("the agent started a session")
}

/// A started Agent whose turns are held, and its session.
fn start_agent(fixture: &Fixture) -> (Agent, Arc<FakeRuntimeSession>) {
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_turns(FakeTurns::Hold);
    started(fixture)
}

/// A started Agent whose turns complete at once, and its session.
fn start_completing_agent(fixture: &Fixture) -> (Agent, Arc<FakeRuntimeSession>) {
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_turns(FakeTurns::Complete);
    started(fixture)
}

fn started(fixture: &Fixture) -> (Agent, Arc<FakeRuntimeSession>) {
    let created = fixture.agent_on(TURN_RUNTIME);
    let agent = fixture.api.start_agent(created.agent_id()).unwrap();
    (agent, last_session(fixture))
}

fn agent_state(fixture: &Fixture, agent: &Agent) -> AgentState {
    fixture.api.get_agent(agent.agent_id()).unwrap().state()
}

fn wait_agent(fixture: &Fixture, agent: &Agent, state: AgentState) {
    let deadline = Instant::now() + PATIENCE;
    while agent_state(fixture, agent) != state {
        assert!(
            Instant::now() < deadline,
            "the agent never became {state:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

/// Lets the Supervisor's own rounds settle, then moves the clock, so a round
/// of the test is the one that sees the new time.
fn advance(fixture: &Fixture, millis: i64) {
    fixture.api.supervisor.wait_quiet();
    fixture.clock.advance(millis);
}

fn grace_ms() -> i64 {
    i64::try_from(SHUTDOWN_GRACE_SECS * 1_000).unwrap()
}

fn events_of(fixture: &Fixture, kind: &str) -> Vec<Event> {
    fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type == kind)
        .collect()
}

/// What a consumer that kept only the `objective.*` events believes: whether
/// the Objective is paused and its generation. Generations only grow.
fn believed(fixture: &Fixture) -> (bool, u64) {
    let mut state = (false, 0);
    for event in fixture
        .bus
        .published()
        .iter()
        .filter(|event| event.event_type.starts_with("objective."))
    {
        let generation = event.payload["generation"].as_u64().unwrap();
        assert!(generation > state.1, "{event:?}");
        state = (event.event_type == "objective.paused", generation);
    }
    state
}

#[test]
fn a_pause_that_drains_lets_the_running_attempt_end_and_starts_nothing_until_the_resume() {
    let fixture = Fixture::new();
    let (agent, session) = start_agent(&fixture);
    let created = submit(&fixture, vec![task("a", &[]), task("b", &["a"])]);
    let (a, b) = (id_of(&created, 0), id_of(&created, 1));
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);

    let paused = fixture
        .api
        .pause_objective(&objective_id(&created), PausePolicy::Drain, Some("lunch"))
        .unwrap();

    assert_eq!(paused.status, ObjectiveStatus::Paused);
    assert_eq!(paused.tasks[0].task.status(), TaskState::Running);
    assert_eq!(paused.objective.flow().generation(), 1);
    assert_eq!(paused.objective.flow().reason(), Some("lunch"));
    assert_eq!(
        paused.tasks[1].waiting.as_ref().unwrap().code,
        "waiting.objective_paused"
    );
    assert_eq!(
        agent_state(&fixture, &agent),
        AgentState::Busy,
        "a drain leaves the attempt alone"
    );
    assert_eq!(session.interrupts(), 0);

    let announced = events_of(&fixture, "objective.paused").len();
    let again = fixture
        .api
        .pause_objective(&objective_id(&created), PausePolicy::Drain, None)
        .unwrap();
    assert_eq!(again.objective.flow().generation(), 1);
    assert_eq!(events_of(&fixture, "objective.paused").len(), announced);

    // The attempt ends by itself, and what it releases waits.
    session.complete_turn("a done");
    wait_status(&fixture, &a, TaskState::Completed);
    wait_agent(&fixture, &agent, AgentState::Ready);
    fixture.api.dispatcher.wake();
    fixture.api.dispatcher.wait_quiet();
    let waiting = view(&fixture, &b);
    assert_eq!(waiting.task.status(), TaskState::Ready);
    assert!(
        waiting.executions.is_empty(),
        "nothing started while paused"
    );
    assert_eq!(waiting.waiting.unwrap().code, "waiting.objective_paused");
    assert_eq!(stored(&fixture).status, ObjectiveStatus::Paused);
    assert_eq!(believed(&fixture), (true, 1));

    let resumed = fixture
        .api
        .resume_objective(&objective_id(&created), None)
        .unwrap();
    assert_eq!(resumed.objective.flow().generation(), 2);
    wait_attempt(&fixture, &b, 1);
    wait_sent(&session, 2);
    session.complete_turn("b done");
    wait_status(&fixture, &b, TaskState::Completed);
    let snapshot = stored(&fixture);
    assert_eq!(snapshot.status, ObjectiveStatus::Completed);
    assert_eq!(
        believed(&fixture),
        (
            snapshot.objective.flow().is_paused(),
            snapshot.objective.flow().generation()
        ),
        "the events alone rebuild what the snapshot says"
    );
}

#[test]
fn a_pause_that_interrupts_ends_the_turn_frees_the_agent_and_the_resume_runs_the_task_again() {
    let fixture = Fixture::new();
    let (agent, session) = start_agent(&fixture);
    let created = submit(&fixture, vec![task("a", &[])]);
    let a = id_of(&created, 0);
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);

    let paused = fixture
        .api
        .pause_objective(&objective_id(&created), PausePolicy::Interrupt, None)
        .unwrap();

    let waiting = &paused.tasks[0];
    assert_eq!(waiting.task.status(), TaskState::Ready);
    assert_eq!(waiting.task.cause().unwrap().code, "objective.paused");
    assert_eq!(
        waiting.executions[0].outcome(),
        Some(AttemptOutcome::Cancelled)
    );
    assert_eq!(
        waiting.waiting.as_ref().unwrap().code,
        "waiting.objective_paused"
    );
    assert_eq!(session.interrupts(), 1);
    assert!(!session.turn_running(), "the turn was interrupted");
    wait_agent(&fixture, &agent, AgentState::Ready);
    fixture.api.dispatcher.wait_quiet();
    assert_eq!(view(&fixture, &a).executions.len(), 1, "paused, it waits");

    fixture
        .api
        .resume_objective(&objective_id(&created), Some("back"))
        .unwrap();
    let second = wait_attempt(&fixture, &a, 2);
    assert_eq!(second.executions[1].attempt_number(), 2);
    assert_eq!(
        second.executions[1].parent_execution_id(),
        Some(second.executions[0].execution_id())
    );
    wait_sent(&session, 2);
    session.complete_turn("done");
    let done = wait_status(&fixture, &a, TaskState::Completed);
    assert_eq!(
        stored(&fixture).objective.failures(done.task.task_id()),
        0,
        "the interruption spent no retry"
    );
    assert_eq!(believed(&fixture), (false, 2));
}

#[test]
fn a_cancellation_a_runtime_is_too_slow_to_obey_keeps_the_agent_until_the_grace_and_then_stops_it()
{
    let fixture = Fixture::new();
    let (agent, session) = start_agent(&fixture);
    session.ignore_interrupts(true);
    let created = submit(&fixture, vec![task("a", &[]), task("b", &["a"])]);
    let a = id_of(&created, 0);
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);

    let cancelled = fixture
        .api
        .cancel_objective(&objective_id(&created))
        .unwrap();

    assert_eq!(cancelled.status, ObjectiveStatus::Cancelled);
    assert_eq!(cancelled.objective.flow().generation(), 1);
    assert_eq!(session.interrupts(), 1, "it was asked to stop");
    assert!(session.turn_running(), "and did not");
    assert_eq!(
        agent_state(&fixture, &agent),
        AgentState::Busy,
        "the Agent is not released while its turn runs"
    );

    advance(&fixture, grace_ms() - 1);
    assert_eq!(
        fixture.api.supervise_executions(),
        Some(Duration::from_millis(1)),
        "the next look is due at the end of the grace"
    );
    assert_eq!(agent_state(&fixture, &agent), AgentState::Busy);
    assert_eq!(session.stops(), 0);

    fixture.clock.advance(1);
    assert_eq!(fixture.api.supervise_executions(), None);

    assert_eq!(agent_state(&fixture, &agent), AgentState::Stopped);
    assert_eq!(session.stops(), 1, "the process tree ended");
    assert_eq!(fixture.slots.in_use(), 0, "and its slot came back");
    let stopping = events_of(&fixture, "agent.stopping").remove(0);
    assert!(
        stopping.payload["reason"]
            .as_str()
            .unwrap()
            .contains("did not stop within 30 s"),
        "{stopping:?}"
    );
    assert!(
        stored(&fixture)
            .objective
            .executions()
            .iter()
            .all(|execution| !execution.is_running()),
        "no Execution is left running"
    );
    assert_eq!(
        fixture
            .api
            .get_agent(agent.agent_id())
            .unwrap()
            .current_execution_id(),
        None
    );
}

#[test]
fn a_slow_turn_that_ends_within_the_grace_is_released_and_never_stopped() {
    let fixture = Fixture::new();
    let (agent, session) = start_agent(&fixture);
    session.ignore_interrupts(true);
    let created = submit(&fixture, vec![task("a", &[])]);
    let a = id_of(&created, 0);
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);
    fixture.api.cancel_task(&a).unwrap();
    assert_eq!(agent_state(&fixture, &agent), AgentState::Busy);

    // The turn ends by itself, late: nobody's result, and the Agent is free.
    session.complete_turn("too late");
    wait_agent(&fixture, &agent, AgentState::Ready);
    advance(&fixture, grace_ms() + 1);
    assert_eq!(fixture.api.supervise_executions(), None);

    assert_eq!(session.stops(), 0, "there was nothing left to stop");
    assert_eq!(agent_state(&fixture, &agent), AgentState::Ready);
    assert_eq!(view(&fixture, &a).task.status(), TaskState::Cancelled);
}

#[test]
fn a_cancellation_whose_propagation_never_ran_is_finished_by_the_supervisor_after_the_grace() {
    let fixture = Fixture::new();
    let (agent, session) = start_agent(&fixture);
    let created = submit(&fixture, vec![task("a", &[])]);
    let a = id_of(&created, 0);
    wait_attempt(&fixture, &a, 1);
    wait_sent(&session, 1);

    // The decision is written, and the Core fails before it reaches the
    // runtime: no interrupt, no release.
    fixture
        .api
        .orchestrator
        .cancel_objective(&objective_id(&created), "stop", None, &cid())
        .unwrap();
    assert_eq!(session.interrupts(), 0);
    assert_eq!(agent_state(&fixture, &agent), AgentState::Busy);
    assert!(session.turn_running());

    advance(&fixture, grace_ms());
    assert_eq!(fixture.api.supervise_executions(), None);

    assert_eq!(
        agent_state(&fixture, &agent),
        AgentState::Stopped,
        "the state converges without a restart"
    );
    assert_eq!(session.stops(), 1);
    assert_eq!(fixture.slots.in_use(), 0);
    assert_eq!(stored(&fixture).status, ObjectiveStatus::Cancelled);
}

#[test]
fn resuming_after_a_retry_keeps_the_backoff_and_counts_the_next_attempt() {
    let fixture = Fixture::new();
    let (_agent, session) = start_completing_agent(&fixture);
    session.fail_sends(true);
    let created = submit(&fixture, vec![task("a", &[])]);
    let (a, oid) = (id_of(&created, 0), objective_id(&created));
    let failed = wait_for(&fixture, &a, |view| {
        view.task.status() == TaskState::Ready && view.executions.len() == 1
    });
    let until = failed
        .task
        .not_before()
        .expect("a failed attempt backs off");

    // Paused and resumed inside the backoff: it still waits for its end.
    fixture
        .api
        .pause_objective(&oid, PausePolicy::Drain, None)
        .unwrap();
    fixture.clock.advance(1_000);
    fixture.api.resume_objective(&oid, None).unwrap();
    let waiting = view(&fixture, &a);
    assert_eq!(waiting.waiting.unwrap().code, "waiting.retry_backoff");
    assert_eq!(
        waiting.task.not_before(),
        Some(until),
        "the resume resets nothing"
    );

    // Paused when the backoff ends: nothing starts, and the resume starts it.
    fixture
        .api
        .pause_objective(&oid, PausePolicy::Drain, None)
        .unwrap();
    fixture.clock.advance(120_000);
    fixture.api.dispatcher.wake();
    fixture.api.dispatcher.wait_quiet();
    let held = view(&fixture, &a);
    assert_eq!(held.executions.len(), 1);
    assert_eq!(held.waiting.unwrap().code, "waiting.objective_paused");

    session.fail_sends(false);
    fixture.api.resume_objective(&oid, None).unwrap();
    let done = wait_status(&fixture, &a, TaskState::Completed);
    assert_eq!(done.executions.len(), 2);
    assert_eq!(done.executions[1].attempt_number(), 2);
    assert_eq!(
        done.executions[1].parent_execution_id(),
        Some(done.executions[0].execution_id())
    );
    assert_eq!(believed(&fixture), (false, 4));
}

#[test]
fn reassigning_after_the_old_agent_session_ended_moves_the_task_and_the_old_attempt_changes_nothing()
 {
    let fixture = Fixture::new();
    let (old, old_session) = start_agent(&fixture);
    let (new, new_session) = start_agent(&fixture);
    let created = submit(
        &fixture,
        vec![CreateTaskRequest {
            assigned_agent_id: Some(old.agent_id().clone()),
            ..task("a", &[])
        }],
    );
    let a = id_of(&created, 0);
    wait_attempt(&fixture, &a, 1);
    wait_sent(&old_session, 1);

    // The old Agent stops: its session is over and the attempt is cancelled.
    fixture.api.stop_agent(old.agent_id()).unwrap();
    let stranded = wait_status(&fixture, &a, TaskState::Ready);
    assert_eq!(
        stranded.waiting.as_ref().unwrap().code,
        "waiting.agent_unavailable"
    );
    let first = stranded.executions[0].execution_id().clone();
    let old_session_id = stranded.executions[0].session_id().clone();

    let moved = fixture
        .api
        .reassign_task(
            &a,
            Some(new.agent_id()),
            Some(&first),
            Some("it was stopped"),
        )
        .unwrap();

    let record = &moved.task.reassignments()[0];
    assert_eq!(record.from.as_ref(), Some(old.agent_id()));
    assert_eq!(record.to.as_ref(), Some(new.agent_id()));
    assert_eq!(record.execution_id.as_ref(), Some(&first));
    assert_eq!(record.reason.as_deref(), Some("it was stopped"));
    let second = wait_attempt(&fixture, &a, 2);
    wait_sent(&new_session, 1);
    assert_eq!(second.executions[1].agent_id(), new.agent_id());
    assert_ne!(
        second.executions[1].session_id(),
        &old_session_id,
        "the new attempt runs in a session of its own"
    );

    // A fact of the old attempt arrives late: it is nobody's.
    let late = fixture
        .api
        .orchestrator
        .finish_attempt(
            &first,
            AttemptEnd {
                outcome: AttemptOutcome::Completed,
                cause: None,
                failure_class: None,
                result: None,
            },
            &cid(),
        )
        .unwrap();
    assert_eq!(late, None);
    new_session.complete_turn("done");
    let done = wait_status(&fixture, &a, TaskState::Completed);
    assert_eq!(
        done.executions[0].outcome(),
        Some(AttemptOutcome::Cancelled)
    );
    assert_eq!(
        done.executions[1].outcome(),
        Some(AttemptOutcome::Completed)
    );

    // A person who still looks at the old attempt cannot move it again.
    let stale = fixture
        .api
        .reassign_task(&a, Some(old.agent_id()), Some(&first), None)
        .unwrap_err();
    assert_eq!(stale.code(), "task.state_conflict");
    let events = events_of(&fixture, "task.reassigned");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].payload["to"], new.agent_id().as_str());
}

#[test]
fn a_task_cannot_move_while_the_attempt_that_was_cancelled_still_ends_on_its_agent() {
    let fixture = Fixture::new();
    let (slow, slow_session) = start_agent(&fixture);
    slow_session.ignore_interrupts(true);
    let (other, _other_session) = start_agent(&fixture);
    let created = submit(
        &fixture,
        vec![CreateTaskRequest {
            assigned_agent_id: Some(slow.agent_id().clone()),
            ..task("a", &[])
        }],
    );
    let (a, oid) = (id_of(&created, 0), objective_id(&created));
    wait_attempt(&fixture, &a, 1);
    wait_sent(&slow_session, 1);
    fixture
        .api
        .pause_objective(&oid, PausePolicy::Interrupt, None)
        .unwrap();
    assert_eq!(view(&fixture, &a).task.status(), TaskState::Ready);
    assert_eq!(agent_state(&fixture, &slow), AgentState::Busy);

    let refused = fixture
        .api
        .reassign_task(&a, Some(other.agent_id()), None, None)
        .unwrap_err();

    assert_eq!(refused.code(), "task.state_conflict");
    assert!(
        refused.message().contains("still ending"),
        "{}",
        refused.message()
    );
    assert!(view(&fixture, &a).task.reassignments().is_empty());

    // Once the Supervisor has stopped the slow Agent, its hold is gone.
    advance(&fixture, grace_ms());
    fixture.api.supervise_executions();
    assert_eq!(agent_state(&fixture, &slow), AgentState::Stopped);
    fixture
        .api
        .reassign_task(&a, Some(other.agent_id()), None, None)
        .unwrap();
    fixture.api.resume_objective(&oid, None).unwrap();
    let second = wait_attempt(&fixture, &a, 2);
    assert_eq!(second.executions[1].agent_id(), other.agent_id());
}

#[test]
fn only_a_person_pauses_resumes_or_reassigns_and_a_note_is_checked() {
    let fixture = Fixture::new();
    let created = submit(&fixture, vec![task("a", &[])]);
    let (a, oid) = (id_of(&created, 0), objective_id(&created));
    let agent = fixture.agent_on(TURN_RUNTIME);
    let as_agent = CallContext::new(
        crate::Origin::Mcp,
        crate::Caller::Agent {
            agent_id: agent.agent_id().clone(),
            session_id: SessionId::from_string("session"),
        },
    );
    let as_hook = CallContext::hook(HookOrigin::new(vec!["h".to_owned()]));

    for context in [&as_agent, &as_hook] {
        let denied = [
            fixture
                .api
                .pause_objective_as(context, &oid, PausePolicy::Interrupt, None)
                .map(drop),
            fixture
                .api
                .resume_objective_as(context, &oid, None)
                .map(drop),
            fixture
                .api
                .reassign_task_as(context, &a, Some(agent.agent_id()), None, None)
                .map(drop),
        ];
        for result in denied {
            assert_eq!(result.unwrap_err().code(), "permission.denied");
        }
    }
    let invalid = fixture
        .api
        .pause_objective(&oid, PausePolicy::Drain, Some("a\u{1b}b"))
        .unwrap_err();
    assert_eq!(invalid.code(), "validation.invalid_arguments");
    let snapshot = stored(&fixture);
    assert!(snapshot.objective.flow().is_default(), "nothing changed");
    assert!(snapshot.tasks[0].task.reassignments().is_empty());
    assert!(events_of(&fixture, "objective.paused").is_empty());
}
