//! The orchestration through the real Core components (Agent Manager, Session
//! registry, Orchestrator, dispatcher) over the fake runtime, which reports
//! the end of each turn like the real adapters do.

use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::agent::AgentDraft;
use cortex_domain::lifecycle::{AgentState, CorePhase};
use cortex_domain::name::DisplayName;
use cortex_domain::routing::ExclusionCode;
use cortex_domain::runtime::{ProcessStrategy, RuntimeCapabilities};
use cortex_domain::testing::{
    FakeRuntime, FakeRuntimeRegistry, FakeRuntimeSession, FakeTurns, SequentialIds,
};

use super::*;
use crate::fixture::{Fixture, PARALLEL_TASKS, PER_TURN_RUNTIME, RUNTIME, TURN_RUNTIME};
use cortex_domain::ports::{EventBusPort, ObjectiveRepository};

use crate::Project;

const PATIENCE: Duration = Duration::from_secs(5);

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("test"))
}

fn project(fixture: &Fixture) -> Project {
    fixture.project()
}

/// A started structured Agent of `runtime_id` whose turns end as `turns`.
fn ready_agent(fixture: &Fixture, runtime_id: &str, turns: FakeTurns) -> Agent {
    fixture.runtimes.fake(runtime_id).set_turns(turns);
    let agent = fixture.agent_on(runtime_id);
    fixture.api.start_agent(agent.agent_id()).unwrap()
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

fn objective(fixture: &Fixture, tasks: Vec<CreateTaskRequest>) -> ObjectiveView {
    fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: project(fixture).project_id().clone(),
            title: "Ship it".to_owned(),
            tasks,
        })
        .unwrap()
}

fn task_id(view: &ObjectiveView, index: usize) -> TaskId {
    view.tasks[index].task.task_id().clone()
}

/// Waits until the Task satisfies `done`; the dispatcher runs on its own
/// thread.
fn wait_for(fixture: &Fixture, task_id: &TaskId, done: impl Fn(&TaskView) -> bool) -> TaskView {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let view = fixture.api.get_task(task_id).unwrap();
        if done(&view) {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "the task never got there: {:?}",
            view
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_status(fixture: &Fixture, task_id: &TaskId, status: TaskState) -> TaskView {
    wait_for(fixture, task_id, |view| view.task.status() == status)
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

/// The fake session of the Agent's current start.
fn session_of(fixture: &Fixture, runtime_id: &str, index: usize) -> Arc<FakeRuntimeSession> {
    fixture.runtimes.fake(runtime_id).sessions()[index].clone()
}

/// Lets a backoff pass: the fake clock jumps, and the dispatcher is told.
fn skip_backoff(fixture: &Fixture) {
    fixture.clock.advance(120_000);
    fixture.api.dispatcher.wake();
}

#[test]
fn an_objective_joins_the_current_conversation_and_a_new_one_starts_another() {
    let fixture = Fixture::new();
    let first = objective(&fixture, vec![task("a", &[])]);
    let second = objective(&fixture, vec![task("b", &[])]);
    let conversations = fixture.api.list_conversations().unwrap();
    assert_eq!(conversations.len(), 1);
    let current = conversations[0].conversation_id().clone();
    assert_eq!(first.objective.conversation_id(), Some(&current));
    assert_eq!(second.objective.conversation_id(), Some(&current));

    let started = fixture.api.create_conversation().unwrap();
    let later = objective(&fixture, vec![task("c", &[])]);
    assert_eq!(
        later.objective.conversation_id(),
        Some(started.conversation_id())
    );
    let listed: Vec<ConversationId> = fixture
        .api
        .list_conversations()
        .unwrap()
        .iter()
        .map(|conversation| conversation.conversation_id().clone())
        .collect();
    assert_eq!(listed, [current, started.conversation_id().clone()]);
}

#[test]
fn objectives_written_before_conversations_join_one_at_boot_and_only_once() {
    let fixture = Fixture::new();
    let correlation = CorrelationId::generate(&SequentialIds::new("boot"));
    let legacy = Objective::plan(
        ObjectiveDraft {
            project_id: project(&fixture).project_id().clone(),
            title: "Written before conversations".to_owned(),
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
                timeout_secs: None,
                model: None,
                retry_policy: RetryPolicy::default(),
            }],
            origin: None,
        },
        &SequentialIds::new("legacy"),
        Timestamp::from_unix_millis(500),
        &correlation,
    )
    .unwrap();
    fixture.objectives.insert(&legacy, &correlation).unwrap();
    assert!(fixture.api.list_conversations().unwrap().is_empty());

    assert_eq!(
        fixture
            .api
            .adopt_unassigned_objectives(&correlation)
            .unwrap(),
        1
    );
    let conversations = fixture.api.list_conversations().unwrap();
    assert_eq!(conversations.len(), 1);
    assert_eq!(
        conversations[0].created_at(),
        Timestamp::from_unix_millis(500)
    );
    let listed = fixture.api.list_objectives().unwrap();
    assert_eq!(
        listed[0].objective.conversation_id(),
        Some(conversations[0].conversation_id())
    );

    assert_eq!(
        fixture
            .api
            .adopt_unassigned_objectives(&correlation)
            .unwrap(),
        0
    );
    let later = objective(&fixture, vec![task("b", &[])]);
    assert_eq!(
        later.objective.conversation_id(),
        Some(conversations[0].conversation_id())
    );
}

#[test]
fn an_objective_runs_on_an_existing_agent_and_ends_with_the_turn_result() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);

    let created = objective(&fixture, vec![task("a", &[])]);
    let view = wait_status(&fixture, &task_id(&created, 0), TaskState::Completed);

    let result = view.task.result().unwrap();
    let text = result.text.as_deref().unwrap();
    assert!(text.starts_with("echo: Cortex task \"Task a\""), "{text}");
    assert!(text.contains("Do a."));
    let attempt = &view.executions[0];
    assert_eq!(attempt.agent_id(), agent.agent_id());
    assert_eq!(attempt.runtime_id().as_str(), TURN_RUNTIME);
    assert_eq!(attempt.outcome(), Some(AttemptOutcome::Completed));
    assert_eq!(result.execution_id, *attempt.execution_id());
    assert!(!attempt.process_refs().is_empty());
    wait_agent(&fixture, &agent, AgentState::Ready);
    let objectives = fixture.api.list_objectives().unwrap();
    assert_eq!(objectives[0].status, ObjectiveStatus::Completed);
    let types: Vec<_> = fixture
        .bus
        .published()
        .iter()
        .map(|event| event.event_type)
        .filter(|kind| kind.starts_with("task.") || *kind == "agent.busy")
        .collect();
    assert_eq!(
        types,
        [
            "task.created",
            "task.ready",
            "agent.busy",
            "task.started",
            "task.completed"
        ]
    );
}

/// WIT-30: the Task is the first line of the Agent's feed, from the Task,
/// and the end of its turn follows what it caused.
#[test]
fn a_dispatched_task_is_a_feed_message_from_the_task_ahead_of_its_turn() {
    use cortex_domain::process::OutputStream;

    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);

    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    wait_status(&fixture, &id, TaskState::Completed);

    let lines = fixture
        .api
        .agent_output(agent.agent_id(), None)
        .unwrap()
        .lines;
    let streams: Vec<_> = lines.iter().map(|line| line.stream).collect();
    assert_eq!(
        streams,
        [OutputStream::Event, OutputStream::Stdout, OutputStream::Event]
    );
    let message: serde_json::Value = serde_json::from_str(&lines[0].text).unwrap();
    assert_eq!(message["kind"], "message");
    assert_eq!(
        message["from"],
        serde_json::json!({"type": "task", "task_id": id.as_str(), "title": "Task a"})
    );
    assert!(message["text"].as_str().unwrap().contains("Do a."));
    let turn: serde_json::Value = serde_json::from_str(&lines[2].text).unwrap();
    assert_eq!(turn["kind"], "turn");
    assert_eq!(turn["outcome"], "completed");
}

#[test]
fn dependents_wait_for_their_dependency_then_run_in_parallel_on_two_agents() {
    let fixture = Fixture::new();
    let first = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let second = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(
        &fixture,
        vec![task("a", &[]), task("b", &["a"]), task("c", &["a"])],
    );
    let (a, b, c) = (
        task_id(&created, 0),
        task_id(&created, 1),
        task_id(&created, 2),
    );
    wait_status(&fixture, &a, TaskState::Running);
    let waiting = fixture.api.get_task(&b).unwrap();
    assert_eq!(waiting.task.status(), TaskState::Created);
    assert_eq!(waiting.waiting.unwrap().code, "waiting.dependencies");

    session_of(&fixture, TURN_RUNTIME, 0).complete_turn("the plan");
    wait_status(&fixture, &a, TaskState::Completed);
    let b_view = wait_status(&fixture, &b, TaskState::Running);
    let c_view = wait_status(&fixture, &c, TaskState::Running);

    let agents = [
        b_view.executions[0].agent_id().clone(),
        c_view.executions[0].agent_id().clone(),
    ];
    assert!(agents.contains(first.agent_id()) && agents.contains(second.agent_id()));
    assert_eq!(agent_state(&fixture, &first), AgentState::Busy);
    assert_eq!(agent_state(&fixture, &second), AgentState::Busy);
    let inputs = session_of(&fixture, TURN_RUNTIME, 1).inputs();
    let input = inputs.last().unwrap();
    assert!(
        input.contains("Handoffs from the tasks it depends on")
            && input.contains("task \"Task a\"")
            && input.contains("summary: the plan"),
        "a dependent receives the result it depends on: {input}"
    );
    for index in 0..2 {
        session_of(&fixture, TURN_RUNTIME, index).complete_turn("done");
    }
    wait_status(&fixture, &b, TaskState::Completed);
    wait_status(&fixture, &c, TaskState::Completed);
}

/// Waits until `session` was sent `count` inputs: its turn is held then. A
/// Task is `RUNNING` before its instruction reaches the runtime, and
/// `complete_turn` on a session with no turn does nothing.
fn wait_sent(session: &FakeRuntimeSession, count: usize) {
    let deadline = Instant::now() + PATIENCE;
    while session.inputs().len() < count {
        assert!(Instant::now() < deadline, "the turn was never sent");
        thread::sleep(Duration::from_millis(5));
    }
}

/// The input the dispatcher sent last through the Agent's only session.
fn last_input(fixture: &Fixture) -> String {
    session_of(fixture, TURN_RUNTIME, 0)
        .inputs()
        .last()
        .cloned()
        .expect("a turn was sent")
}

#[test]
fn a_fan_in_receives_the_handoff_of_each_attempt_that_completed_its_dependencies_in_order() {
    let fixture = Fixture::new();
    fixture.sealer.add_file("out/a.txt", 5, "sha-a");
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(
        &fixture,
        vec![
            CreateTaskRequest {
                outputs: vec!["out/a.txt".to_owned(), "out/missing.txt".to_owned()],
                ..task("a", &[])
            },
            task("b", &[]),
            task("c", &["b", "a"]),
        ],
    );
    let (a, b, c) = (
        task_id(&created, 0),
        task_id(&created, 1),
        task_id(&created, 2),
    );
    let session = session_of(&fixture, TURN_RUNTIME, 0);
    wait_status(&fixture, &a, TaskState::Running);
    wait_sent(&session, 1);
    session.complete_turn("alpha result");
    let a_view = wait_status(&fixture, &a, TaskState::Completed);
    wait_status(&fixture, &b, TaskState::Running);
    wait_sent(&session, 2);
    session.complete_turn("beta result\nsecond line");
    let b_view = wait_status(&fixture, &b, TaskState::Completed);
    wait_status(&fixture, &c, TaskState::Running);

    let input = last_input(&fixture);

    assert!(input.starts_with("Cortex task \"Task c\""), "{input}");
    let b_block = format!(
        "task \"Task b\" ({b}), attempt 1, execution {}",
        b_view.executions[0].execution_id()
    );
    let a_block = format!(
        "task \"Task a\" ({a}), attempt 1, execution {}",
        a_view.executions[0].execution_id()
    );
    assert!(input.contains(&b_block), "{input}");
    assert!(input.contains(&a_block), "{input}");
    assert!(
        input.find(&b_block) < input.find(&a_block),
        "in the order the Task declared its dependencies"
    );
    for expected in [
        "summary: alpha result",
        "summary: beta result",
        "  | beta result",
        "  | second line",
        "out/a.txt: 5 bytes, sha256 sha-a, intact",
        "out/missing.txt: not handed over (missing)",
    ] {
        assert!(input.contains(expected), "{expected}: {input}");
    }
    assert!(input.len() < 16 * 1024 + 1024, "the block is bounded");
}

#[test]
fn an_artifact_gone_after_the_handoff_reaches_the_dependent_as_unavailable_and_the_preparation_warns()
 {
    let fixture = Fixture::new();
    fixture.sealer.add_file("out/a.txt", 5, "sha-a");
    fixture.sealer.set_state(
        "out/a.txt",
        ArtifactState::Unavailable(handoff::Refusal::Missing),
    );
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(
        &fixture,
        vec![
            CreateTaskRequest {
                outputs: vec!["out/a.txt".to_owned()],
                ..task("a", &[])
            },
            task("b", &["a"]),
        ],
    );
    let session = session_of(&fixture, TURN_RUNTIME, 0);
    wait_status(&fixture, &task_id(&created, 0), TaskState::Running);
    wait_sent(&session, 1);
    session.complete_turn("done");
    wait_status(&fixture, &task_id(&created, 1), TaskState::Running);

    let input = last_input(&fixture);

    assert!(
        input.contains("out/a.txt: 5 bytes, sha256 sha-a, unavailable (missing)"),
        "{input}"
    );
    let prepared = fixture
        .log
        .records()
        .into_iter()
        .find(|record| format!("{record:?}").contains("orchestrator.context_prepared"))
        .expect("the preparation is logged");
    let record = format!("{prepared:?}");
    assert!(
        record.contains("artifacts_unavailable") && record.contains("Warn"),
        "a context with a problem is a warning: {record}"
    );
}

#[test]
fn a_dependent_of_a_failed_task_never_runs_and_no_result_reaches_any_agent() {
    let fixture = Fixture::new();
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Fail("boom".to_owned()));
    let created = objective(
        &fixture,
        vec![
            CreateTaskRequest {
                max_retries: Some(0),
                ..task("a", &[])
            },
            task("b", &["a"]),
        ],
    );

    wait_status(&fixture, &task_id(&created, 0), TaskState::Failed);
    let b = wait_status(&fixture, &task_id(&created, 1), TaskState::Failed);

    assert_eq!(b.task.cause().unwrap().code, "task.dependency_failed");
    assert!(b.executions.is_empty(), "it never got an attempt");
    let inputs = session_of(&fixture, TURN_RUNTIME, 0).inputs();
    assert_eq!(inputs.len(), 1, "only a was ever sent: {inputs:?}");
    assert!(!inputs[0].contains("Handoffs"));
}

#[test]
fn a_runtime_without_context_handoff_never_gets_a_dependent_and_the_wait_says_so() {
    const NO_HANDOFF: &str = "no-handoff";
    let runtimes = FakeRuntimeRegistry::with([RUNTIME]).with_runtime(FakeRuntime::declaring(
        NO_HANDOFF,
        RuntimeCapabilities {
            turn_completion: true,
            process_strategy: ProcessStrategy::Persistent,
            ..RuntimeCapabilities::default()
        },
    ));
    let fixture = Fixture::with_runtimes(runtimes);
    let agent = ready_agent(&fixture, NO_HANDOFF, FakeTurns::Complete);
    let created = objective(&fixture, vec![task("a", &[]), task("b", &["a"])]);

    wait_status(&fixture, &task_id(&created, 0), TaskState::Completed);
    let b = wait_for(&fixture, &task_id(&created, 1), |view| {
        view.waiting.is_some() && view.task.status() == TaskState::Ready
    });

    let waiting = b.waiting.unwrap();
    assert_eq!(waiting.code, "waiting.no_eligible_agent");
    assert!(
        waiting.message.contains("context_handoff"),
        "{}",
        waiting.message
    );
    assert!(b.executions.is_empty());
    wait_agent(&fixture, &agent, AgentState::Ready);
}

fn prioritized(key: &str, priority: &str) -> CreateTaskRequest {
    CreateTaskRequest {
        priority: Some(priority.to_owned()),
        ..task(key, &[])
    }
}

#[test]
fn the_dispatcher_starts_the_task_the_scheduler_ranks_first_so_an_old_one_does_not_starve() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let busy = objective(&fixture, vec![task("busy", &[])]);
    wait_status(&fixture, &task_id(&busy, 0), TaskState::Running);
    let low = task_id(&objective(&fixture, vec![prioritized("low", "low")]), 0);
    // Two levels of priority are worth 10 min of waiting (ADR 0023).
    fixture.clock.advance(11 * 60_000);
    let high = task_id(&objective(&fixture, vec![prioritized("high", "high")]), 0);
    assert_eq!(
        fixture.api.get_task(&high).unwrap().waiting.unwrap().code,
        "waiting.no_available_agent"
    );

    session_of(&fixture, TURN_RUNTIME, 0).complete_turn("done");

    let started = wait_status(&fixture, &low, TaskState::Running);
    assert_eq!(started.executions[0].agent_id(), agent.agent_id());
    let passed = fixture.api.get_task(&high).unwrap();
    assert_eq!(passed.task.status(), TaskState::Ready);
    assert_eq!(passed.waiting.unwrap().code, "waiting.no_available_agent");
}

#[test]
fn repeated_facts_and_wake_ups_start_nothing_twice() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(&fixture, vec![task("a", &[]), task("b", &["a"])]);
    let (a, b) = (task_id(&created, 0), task_id(&created, 1));
    wait_status(&fixture, &a, TaskState::Running);
    let replay = |kinds: &[&str]| {
        for event in fixture.bus.published() {
            if kinds.contains(&event.event_type) {
                fixture.bus.publish(event);
            }
        }
        fixture.api.dispatcher.wait_quiet();
    };

    replay(&["task.ready", "agent.state_changed"]);
    assert_eq!(fixture.api.get_task(&a).unwrap().executions.len(), 1);
    session_of(&fixture, TURN_RUNTIME, 0).complete_turn("done");
    wait_status(&fixture, &b, TaskState::Running);
    // The end of a's turn again, among the rest: a late fact.
    replay(&[
        "session.turn_completed",
        "task.ready",
        "agent.state_changed",
    ]);

    let a = fixture.api.get_task(&a).unwrap();
    assert_eq!(a.task.status(), TaskState::Completed);
    assert_eq!(a.executions.len(), 1);
    let b = fixture.api.get_task(&b).unwrap();
    assert_eq!(b.task.status(), TaskState::Running);
    assert_eq!(b.executions.len(), 1);
    assert_eq!(
        fixture
            .api
            .get_agent(agent.agent_id())
            .unwrap()
            .current_execution_id(),
        Some(b.executions[0].execution_id()),
        "the repeated end of a's turn does not release b's agent"
    );
    assert_eq!(
        session_of(&fixture, TURN_RUNTIME, 0).inputs().len(),
        2,
        "each task was sent once"
    );
}

#[test]
fn no_more_tasks_run_than_the_parallel_limit_and_the_rest_say_why() {
    let fixture = Fixture::new();
    for _ in 0..=PARALLEL_TASKS {
        ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    }
    let created = objective(
        &fixture,
        vec![task("a", &[]), task("b", &[]), task("c", &[])],
    );
    wait_status(&fixture, &task_id(&created, 0), TaskState::Running);
    wait_status(&fixture, &task_id(&created, 1), TaskState::Running);

    let third = fixture.api.get_task(&task_id(&created, 2)).unwrap();

    assert_eq!(third.task.status(), TaskState::Ready);
    assert_eq!(third.waiting.unwrap().code, "waiting.parallel_limit");
}

/// The most Tasks that ran at once, from the `task.*` events, which the
/// Orchestrator publishes in commit order.
fn peak_running(fixture: &Fixture) -> usize {
    let (mut running, mut peak) = (0usize, 0);
    for event in fixture.bus.published() {
        if !event.event_type.starts_with("task.") {
            continue;
        }
        if event.payload["to"] == "RUNNING" {
            running += 1;
            peak = peak.max(running);
        }
        if event.payload["from"] == "RUNNING" {
            running -= 1;
        }
    }
    peak
}

/// The index of the first `task.*` event of `task_id` that moves it to `to`.
fn moved_at(fixture: &Fixture, task_id: &TaskId, to: &str) -> usize {
    fixture
        .bus
        .published()
        .iter()
        .position(|event| {
            event.event_type.starts_with("task.")
                && event.payload["task_id"] == task_id.as_str()
                && event.payload["to"] == to
        })
        .unwrap_or_else(|| panic!("{task_id} never became {to}"))
}

/// `rounds` dispatcher rounds at once, besides the dispatcher thread.
fn concurrent_rounds(fixture: &Fixture, rounds: usize) {
    let orchestration = &fixture.api.dispatcher.orchestration;
    let barrier = std::sync::Barrier::new(rounds);
    thread::scope(|scope| {
        for _ in 0..rounds {
            scope.spawn(|| {
                barrier.wait();
                orchestration.round();
            });
        }
    });
}

/// Nothing an attempt reserved is left: no Execution runs, every Agent is
/// `READY` with no attempt, and every Session is free.
fn assert_nothing_reserved(fixture: &Fixture) {
    let objectives = fixture.api.orchestrator.list(&cid()).unwrap();
    assert!(
        objectives
            .iter()
            .flat_map(Objective::executions)
            .all(|execution| !execution.is_running()),
        "no execution runs"
    );
    for agent in fixture.agents.list(&cid()).unwrap() {
        assert_eq!(agent.state(), AgentState::Ready, "{}", agent.agent_id());
        assert_eq!(agent.current_execution_id(), None);
        assert!(
            fixture.sessions.is_idle(agent.agent_id()),
            "its session is free"
        );
    }
}

#[test]
fn concurrent_rounds_claim_each_task_once_within_the_ceiling_and_progress_after_release() {
    const ROUNDS: usize = 8;
    let fixture = Fixture::new();
    for _ in 0..4 {
        ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    }
    // The rounds of the test race each other on the same READY Tasks.
    fixture.api.dispatcher.pause();
    let mut tasks: Vec<_> = (0..5)
        .map(|index| task(&format!("t{index}"), &[]))
        .collect();
    tasks.push(task("after", &["t0"]));
    let created = objective(&fixture, tasks);
    let ids: Vec<TaskId> = (0..6).map(|index| task_id(&created, index)).collect();

    concurrent_rounds(&fixture, ROUNDS);

    let running: Vec<TaskView> = ids
        .iter()
        .map(|id| fixture.api.get_task(id).unwrap())
        .filter(|view| view.task.status() == TaskState::Running)
        .collect();
    assert_eq!(running.len(), PARALLEL_TASKS, "two independent tasks run");
    let busy: Vec<_> = fixture
        .agents
        .list(&cid())
        .unwrap()
        .into_iter()
        .filter(|agent| agent.state() == AgentState::Busy)
        .collect();
    assert_eq!(busy.len(), PARALLEL_TASKS, "each on its own agent");
    let claims: Vec<_> = fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type == "agent.busy")
        .map(|event| event.payload["execution_id"].as_str().unwrap().to_owned())
        .collect();
    let attempts: Vec<_> = running
        .iter()
        .map(|view| view.executions[0].execution_id().as_str().to_owned())
        .collect();
    assert_eq!(claims.len(), PARALLEL_TASKS, "no agent was claimed in vain");
    assert!(claims.iter().all(|claim| attempts.contains(claim)));
    let inputs: usize = (0..4)
        .map(|index| session_of(&fixture, TURN_RUNTIME, index).inputs().len())
        .sum();
    assert_eq!(inputs, PARALLEL_TASKS, "both turns run at the same time");

    // Each release lets the next Task in, whoever runs the round.
    fixture.api.dispatcher.resume();
    let deadline = Instant::now() + PATIENCE;
    while !ids
        .iter()
        .all(|id| fixture.api.get_task(id).unwrap().task.status() == TaskState::Completed)
    {
        assert!(Instant::now() < deadline, "the tasks never all completed");
        for index in 0..4 {
            session_of(&fixture, TURN_RUNTIME, index).complete_turn("done");
        }
        concurrent_rounds(&fixture, 4);
        thread::sleep(Duration::from_millis(5));
    }
    fixture.api.dispatcher.wait_quiet();

    assert!(peak_running(&fixture) <= PARALLEL_TASKS, "the ceiling held");
    let mut attempts = Vec::new();
    for id in &ids {
        let view = fixture.api.get_task(id).unwrap();
        assert_eq!(view.executions.len(), 1, "{id} ran once");
        attempts.push(view.executions[0].execution_id().as_str().to_owned());
    }
    let claims: Vec<_> = fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type == "agent.busy")
        .map(|event| event.payload["execution_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(claims.len(), ids.len(), "every claim became an attempt");
    assert!(claims.iter().all(|claim| attempts.contains(claim)));
    assert!(
        moved_at(&fixture, &ids[0], "COMPLETED") < moved_at(&fixture, &ids[5], "RUNNING"),
        "a dependent still starts only after its dependency completed"
    );
    assert_nothing_reserved(&fixture);
}

#[test]
fn a_runtime_at_its_ceiling_leaves_the_task_to_another_runtime_and_the_rest_say_why() {
    let fixture = Fixture::with_parallel_limits(ParallelLimits {
        per_runtime: Some(1),
        ..ParallelLimits::tasks(4)
    });
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    ready_agent(&fixture, PER_TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(
        &fixture,
        vec![task("a", &[]), task("b", &[]), task("c", &[])],
    );
    let ids: Vec<TaskId> = (0..3).map(|index| task_id(&created, index)).collect();
    let deadline = Instant::now() + PATIENCE;
    let views = loop {
        let views: Vec<TaskView> = ids
            .iter()
            .map(|id| fixture.api.get_task(id).unwrap())
            .collect();
        if views
            .iter()
            .filter(|view| view.task.status() == TaskState::Running)
            .count()
            == 2
        {
            break views;
        }
        assert!(Instant::now() < deadline, "two tasks never ran: {views:?}");
        thread::sleep(Duration::from_millis(5));
    };
    fixture.api.dispatcher.wait_quiet();

    let runtimes: Vec<&str> = views
        .iter()
        .filter(|view| view.task.status() == TaskState::Running)
        .map(|view| view.executions[0].runtime_id().as_str())
        .collect();
    assert!(runtimes.contains(&TURN_RUNTIME) && runtimes.contains(&PER_TURN_RUNTIME));
    let waiting = fixture
        .api
        .get_task(&ids[2])
        .unwrap()
        .waiting
        .expect("the third task says why it waits");
    assert_eq!(waiting.code, "waiting.runtime_limit");
    assert!(
        waiting
            .message
            .contains("orchestrator.max_parallel_tasks_per_runtime")
    );

    // The task on the first runtime ends: the third one takes its place.
    let on_turn_runtime = views
        .iter()
        .find(|view| {
            view.executions
                .first()
                .is_some_and(|e| e.runtime_id().as_str() == TURN_RUNTIME)
        })
        .unwrap();
    let agent = on_turn_runtime.executions[0].agent_id().clone();
    let index = fixture
        .agents
        .list(&cid())
        .unwrap()
        .iter()
        .position(|candidate| *candidate.agent_id() == agent)
        .unwrap();
    session_of(&fixture, TURN_RUNTIME, index).complete_turn("done");
    let third = wait_status(&fixture, &ids[2], TaskState::Running);
    assert_eq!(third.executions[0].runtime_id().as_str(), TURN_RUNTIME);
}

#[test]
fn a_send_that_panics_fails_its_attempt_and_the_task_claimed_with_it_still_starts() {
    let fixture = Fixture::new();
    let broken = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let sound = ready_agent(&fixture, PER_TURN_RUNTIME, FakeTurns::Hold);
    session_of(&fixture, TURN_RUNTIME, 0).panic_on_send(true);
    fixture.api.dispatcher.pause();
    let created = objective(&fixture, vec![task("a", &[]), task("b", &[])]);
    let ids: Vec<TaskId> = (0..2).map(|index| task_id(&created, index)).collect();

    // One round claims both before it sends either.
    fixture.api.dispatcher.orchestration.round();

    let views: Vec<TaskView> = ids
        .iter()
        .map(|id| fixture.api.get_task(id).unwrap())
        .collect();
    let failed = views
        .iter()
        .find(|view| view.executions[0].agent_id() == broken.agent_id())
        .unwrap();
    assert_eq!(failed.task.status(), TaskState::Failed);
    assert_eq!(
        failed.executions[0].cause().unwrap().code,
        "orchestrator.instruct_panicked"
    );
    let started = views
        .iter()
        .find(|view| view.executions[0].agent_id() == sound.agent_id())
        .unwrap();
    assert_eq!(started.task.status(), TaskState::Running);
    assert_eq!(session_of(&fixture, PER_TURN_RUNTIME, 0).inputs().len(), 1);
    assert_eq!(
        agent_state(&fixture, &broken),
        AgentState::Ready,
        "released"
    );
    assert!(
        fixture.sessions.is_idle(broken.agent_id()),
        "its turn was given back"
    );
}

#[test]
fn a_task_without_a_ready_agent_stays_ready_with_a_visible_reason() {
    let fixture = Fixture::new();
    let terminal_less = fixture.agent_on(RUNTIME);
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);

    let view = fixture.api.get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert_eq!(
        view.waiting.unwrap().code,
        "waiting.no_eligible_agent",
        "a runtime without turn completion can never run a task"
    );
    fixture.api.start_agent(terminal_less.agent_id()).unwrap();
    let eligible = fixture.agent_on(TURN_RUNTIME);
    assert_eq!(
        fixture.api.get_task(&id).unwrap().waiting.unwrap().code,
        "waiting.no_available_agent"
    );

    fixture.api.start_agent(eligible.agent_id()).unwrap();
    wait_status(&fixture, &id, TaskState::Completed);
}

#[test]
fn a_failed_turn_is_retried_by_a_new_attempt_and_the_task_completes() {
    let fixture = Fixture::new();
    ready_agent(
        &fixture,
        TURN_RUNTIME,
        FakeTurns::Fail("compile error".to_owned()),
    );
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);

    let retrying = wait_for(&fixture, &id, |view| {
        view.executions.len() == 1 && view.task.status() == TaskState::Ready
    });
    assert_eq!(retrying.waiting.unwrap().code, "waiting.retry_backoff");
    let first = retrying.executions[0].clone();
    assert_eq!(first.outcome(), Some(AttemptOutcome::Failed));
    assert_eq!(first.failure_class(), Some(FailureClass::Retryable));
    assert_eq!(first.cause().unwrap().code, "runtime.turn_runtime_error");

    session_of(&fixture, TURN_RUNTIME, 0).set_turns(FakeTurns::Complete);
    skip_backoff(&fixture);
    let done = wait_status(&fixture, &id, TaskState::Completed);

    assert_eq!(done.executions.len(), 2);
    assert_eq!(done.executions[0], first, "the first attempt is immutable");
}

#[test]
fn exhausted_retries_fail_the_task_and_its_dependents() {
    let fixture = Fixture::new();
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Fail("no".to_owned()));
    let created = objective(&fixture, vec![task("a", &[]), task("b", &["a"])]);
    let a = task_id(&created, 0);

    wait_for(&fixture, &a, |view| {
        view.executions.len() == 1 && view.task.status() == TaskState::Ready
    });
    skip_backoff(&fixture);
    let failed = wait_status(&fixture, &a, TaskState::Failed);

    assert_eq!(failed.executions.len(), 2, "max_retries 1: two attempts");
    assert_eq!(failed.task.cause().unwrap().code, "task.retries_exhausted");
    let dependent = fixture.api.get_task(&task_id(&created, 1)).unwrap();
    assert_eq!(dependent.task.status(), TaskState::Failed);
    assert_eq!(
        dependent.task.cause().unwrap().code,
        "task.dependency_failed"
    );
    assert_eq!(
        fixture.api.list_objectives().unwrap()[0].status,
        ObjectiveStatus::Failed
    );
}

#[test]
fn the_death_of_the_process_crashes_the_attempt_and_the_agent_and_the_task_waits_for_a_retry() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    wait_status(&fixture, &id, TaskState::Running);

    session_of(&fixture, TURN_RUNTIME, 0).exit_by_itself(1);

    let view = wait_for(&fixture, &id, |view| view.task.status() == TaskState::Ready);
    let attempt = &view.executions[0];
    assert_eq!(attempt.outcome(), Some(AttemptOutcome::Crashed));
    assert_eq!(attempt.cause().unwrap().code, "runtime.exited_unexpectedly");
    assert_eq!(agent_state(&fixture, &agent), AgentState::Crashed);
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
fn a_failed_send_ends_the_attempt_and_releases_the_agent() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    let session = session_of(&fixture, TURN_RUNTIME, 0);
    session.fail_sends(true);

    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    let view = wait_for(&fixture, &id, |view| {
        view.executions
            .first()
            .is_some_and(|attempt| !attempt.is_running())
    });

    let attempt = &view.executions[0];
    assert_eq!(attempt.outcome(), Some(AttemptOutcome::Failed));
    assert_eq!(attempt.cause().unwrap().code, "runtime.send_failed");
    assert_eq!(attempt.failure_class(), Some(FailureClass::Retryable));
    assert_eq!(
        view.task.status(),
        TaskState::Ready,
        "the retry policy decides"
    );
    wait_agent(&fixture, &agent, AgentState::Ready);
    assert!(
        fixture.sessions.is_idle(agent.agent_id()),
        "no turn is left counted"
    );

    session.fail_sends(false);
    skip_backoff(&fixture);
    wait_status(&fixture, &id, TaskState::Completed);
}

#[test]
fn cancelling_a_running_task_interrupts_its_turn_releases_the_agent_and_cancels_dependents() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(&fixture, vec![task("a", &[]), task("b", &["a"])]);
    let a = task_id(&created, 0);
    wait_status(&fixture, &a, TaskState::Running);

    let cancelled = fixture.api.cancel_task(&a).unwrap();

    assert_eq!(cancelled.task.status(), TaskState::Cancelled);
    assert_eq!(
        cancelled.executions[0].outcome(),
        Some(AttemptOutcome::Cancelled)
    );
    assert!(!session_of(&fixture, TURN_RUNTIME, 0).turn_running());
    wait_agent(&fixture, &agent, AgentState::Ready);
    let b = fixture.api.get_task(&task_id(&created, 1)).unwrap();
    assert_eq!(b.task.status(), TaskState::Cancelled);
    assert_eq!(b.task.cause().unwrap().code, "task.dependency_cancelled");
    assert_eq!(
        fixture.api.cancel_task(&a).unwrap().task.status(),
        TaskState::Cancelled,
        "cancelling again changes nothing"
    );
    fixture
        .api
        .send_to_agent(agent.agent_id(), "free again")
        .unwrap();
}

#[test]
fn cancelling_an_objective_cancels_what_has_not_ended() {
    let fixture = Fixture::new();
    let created = objective(&fixture, vec![task("a", &[]), task("b", &[])]);

    let cancelled = fixture
        .api
        .cancel_objective(created.objective.objective_id())
        .unwrap();

    assert_eq!(cancelled.status, ObjectiveStatus::Cancelled);
    assert!(
        cancelled
            .tasks
            .iter()
            .all(|view| view.task.status() == TaskState::Cancelled && view.waiting.is_none())
    );
}

#[test]
fn stopping_a_busy_agent_cancels_the_attempt_and_the_task_waits_again() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    wait_status(&fixture, &id, TaskState::Running);

    let stopped = fixture.api.stop_agent(agent.agent_id()).unwrap();

    assert_eq!(stopped.state(), AgentState::Stopped);
    let view = fixture.api.get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert_eq!(
        view.executions[0].outcome(),
        Some(AttemptOutcome::Cancelled)
    );
    assert!(
        view.executions
            .iter()
            .all(|execution| !execution.is_failure()),
        "a cancelled attempt spends no retry"
    );
    assert_eq!(view.waiting.unwrap().code, "waiting.no_available_agent");
}

#[test]
fn a_busy_agent_takes_no_manual_input_and_a_manual_turn_delays_the_dispatch() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let session = session_of(&fixture, TURN_RUNTIME, 0);
    fixture
        .api
        .send_to_agent(agent.agent_id(), "manual work")
        .unwrap();

    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    thread::sleep(Duration::from_millis(50));
    let waiting = fixture.api.get_task(&id).unwrap();
    assert_eq!(waiting.task.status(), TaskState::Ready);
    assert_eq!(waiting.waiting.unwrap().code, "waiting.no_available_agent");
    assert_eq!(
        session.inputs().len(),
        1,
        "the manual turn is not mixed with the task"
    );

    session.complete_turn("manual done");
    wait_status(&fixture, &id, TaskState::Running);
    let refused = fixture
        .api
        .send_to_agent(agent.agent_id(), "more")
        .unwrap_err();
    assert_eq!(refused.code(), "agent.state_conflict");
    let interrupt = fixture.api.interrupt_agent(agent.agent_id()).unwrap_err();
    assert_eq!(interrupt.code(), "agent.state_conflict");

    session.complete_turn("task done");
    let done = wait_status(&fixture, &id, TaskState::Completed);
    assert_eq!(
        done.task.result().unwrap().text.as_deref(),
        Some("task done")
    );
    assert_eq!(done.executions.len(), 1, "one attempt, never two");
}

#[test]
fn a_per_turn_runtime_runs_a_task_and_records_the_turn_process() {
    let fixture = Fixture::new();
    ready_agent(&fixture, PER_TURN_RUNTIME, FakeTurns::Complete);

    let created = objective(&fixture, vec![task("a", &[])]);
    let view = wait_status(&fixture, &task_id(&created, 0), TaskState::Completed);

    assert_eq!(view.executions[0].runtime_id().as_str(), PER_TURN_RUNTIME);
}

#[test]
fn an_assigned_agent_must_be_able_to_run_tasks_and_the_project_must_exist() {
    let fixture = Fixture::new();
    let ineligible = fixture.agent_on(RUNTIME);
    let mut assigned = task("a", &[]);
    assigned.assigned_agent_id = Some(ineligible.agent_id().clone());

    let refused = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: project(&fixture).project_id().clone(),
            title: "x".to_owned(),
            tasks: vec![assigned],
        })
        .unwrap_err();
    let unknown = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: ProjectId::from_string("nowhere"),
            title: "x".to_owned(),
            tasks: vec![task("a", &[])],
        })
        .unwrap_err();
    let cycle = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: project(&fixture).project_id().clone(),
            title: "x".to_owned(),
            tasks: vec![task("a", &["b"]), task("b", &["a"])],
        })
        .unwrap_err();

    assert_eq!(refused.code(), "task.agent_not_eligible");
    assert_eq!(unknown.code(), "project.not_found");
    assert_eq!(cycle.code(), "task.dependency_cycle");
    assert!(fixture.api.list_objectives().unwrap().is_empty());
}

#[test]
fn an_agent_may_read_tasks_but_not_create_or_cancel_them() {
    let fixture = Fixture::new();
    let created = objective(&fixture, vec![task("a", &[])]);
    let agent = fixture.agent_on(TURN_RUNTIME);
    let caller = CallContext::new(
        crate::Origin::Mcp,
        crate::Caller::Agent {
            agent_id: agent.agent_id().clone(),
            session_id: cortex_domain::ids::SessionId::from_string("session"),
        },
    );

    assert_eq!(fixture.api.list_objectives_as(&caller).unwrap().len(), 1);
    let denied = fixture
        .api
        .cancel_task_as(&caller, &task_id(&created, 0))
        .unwrap_err();
    assert_eq!(denied.code(), "permission.denied");
}

/// SEC-001: an Agent reads the Agents, Agent events, Objectives and Tasks of
/// its own project only; another project's read as not found. The user reads
/// them all.
#[test]
fn an_agent_reads_only_the_agents_tasks_and_events_of_its_own_project() {
    let other_root = std::env::temp_dir().join("Cortex Fixture scope");
    let fixture = Fixture::with_directories(std::slice::from_ref(&other_root));
    let mine = objective(&fixture, vec![task("a", &[])]);
    let reader = fixture.agent_on(TURN_RUNTIME);
    let other = fixture.api.create_project("Other", &other_root).unwrap();
    let stranger = fixture
        .api
        .create_agent(crate::CreateAgentRequest {
            display_name: "Stranger".to_owned(),
            project_id: other.project_id().clone(),
            runtime_id: TURN_RUNTIME.to_owned(),
            config: std::collections::BTreeMap::new(),
            interaction: crate::InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    let theirs = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: other.project_id().clone(),
            title: "Their plan".to_owned(),
            tasks: vec![task("b", &[])],
        })
        .unwrap();
    let caller = CallContext::new(
        crate::Origin::Mcp,
        crate::Caller::Agent {
            agent_id: reader.agent_id().clone(),
            session_id: cortex_domain::ids::SessionId::from_string("session"),
        },
    );

    let agents = fixture.api.list_agents_as(&caller).unwrap();
    assert_eq!(
        agents.iter().map(Agent::agent_id).collect::<Vec<_>>(),
        [reader.agent_id()]
    );
    let hidden = fixture
        .api
        .get_agent_as(&caller, stranger.agent_id())
        .unwrap_err();
    assert_eq!(hidden.code(), "agent.not_found");
    let objectives = fixture.api.list_objectives_as(&caller).unwrap();
    assert_eq!(
        objectives
            .iter()
            .map(|view| view.objective.objective_id())
            .collect::<Vec<_>>(),
        [mine.objective.objective_id()]
    );
    let hidden = fixture
        .api
        .get_task_as(&caller, &task_id(&theirs, 0))
        .unwrap_err();
    assert_eq!(hidden.code(), "task.not_found");
    assert!(fixture.api.get_task_as(&caller, &task_id(&mine, 0)).is_ok());
    let events = fixture.api.agent_events_as(&caller, None).unwrap();
    assert!(
        events
            .events
            .iter()
            .any(|event| &event.agent_id == reader.agent_id())
    );
    assert!(
        events
            .events
            .iter()
            .all(|event| &event.agent_id != stranger.agent_id())
    );
    // WIT-57: the list of projects is scoped the same way.
    let projects = fixture.api.list_projects_as(&caller).unwrap();
    assert_eq!(
        projects
            .iter()
            .map(|project| project.project_id())
            .collect::<Vec<_>>(),
        [reader.project_id()]
    );

    assert_eq!(fixture.api.list_projects().unwrap().len(), 2);
    assert_eq!(fixture.api.list_agents().unwrap().len(), 2);
    assert_eq!(fixture.api.list_objectives().unwrap().len(), 2);
    assert!(fixture.api.get_task(&task_id(&theirs, 0)).is_ok());
    assert_eq!(
        fixture
            .api
            .agent_events_as(&CallContext::DESKTOP, None)
            .unwrap()
            .events
            .len(),
        2
    );
}

#[test]
fn the_shutdown_cancels_running_attempts_and_dispatches_nothing_more() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    wait_status(&fixture, &id, TaskState::Running);
    let shutdown = cid();

    fixture
        .api
        .advance_lifecycle(CorePhase::Draining, &shutdown)
        .unwrap();
    fixture.api.stop_running_agents(&shutdown);
    fixture
        .api
        .advance_lifecycle(CorePhase::Stopped, &shutdown)
        .unwrap();

    let stored = fixture.objectives.list(&cid()).unwrap();
    let task = &stored[0].tasks()[0];
    assert_eq!(
        task.status(),
        TaskState::Ready,
        "the task waits for the next run"
    );
    let executions = stored[0].executions_of(task.task_id());
    assert_eq!(executions.len(), 1);
    assert_eq!(executions[0].outcome(), Some(AttemptOutcome::Cancelled));
    assert_eq!(
        fixture
            .agents
            .get(agent.agent_id(), &cid())
            .unwrap()
            .state(),
        AgentState::Stopped
    );
}

#[test]
fn the_boot_recovery_crashes_a_busy_agent_and_requeues_its_task_once() {
    let fixture = Fixture::starting();
    let startup = cid();
    let draft = AgentDraft {
        display_name: DisplayName::parse("Left busy", "display_name", &startup).unwrap(),
        project_id: ProjectId::from_string("project"),
        runtime_id: cortex_domain::ids::RuntimeId::parse(TURN_RUNTIME, &startup).unwrap(),
        config: cortex_domain::agent::AgentConfig::default(),
        interaction: InteractionMode::Structured,
        role: Default::default(),
    };
    let agent = fixture.agents.create(draft, &startup).unwrap();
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
                    timeout_secs: None,
                    model: None,
                    retry_policy: RetryPolicy::default(),
                }],
                origin: None,
            },
            &ConversationId::from_string("conversation-1"),
            &startup,
        )
        .unwrap();
    let id = objective.tasks()[0].task_id().clone();
    fixture
        .api
        .orchestrator
        .start_attempt(
            &id,
            AttemptStart {
                execution_id: ExecutionId::from_string("test-execution"),
                agent_id: agent.agent_id().clone(),
                runtime_id: agent.runtime_id().clone(),
                session_id: cortex_domain::ids::SessionId::from_string("old-session"),
                process_refs: Vec::new(),
                routing: None,
            },
            &startup,
        )
        .unwrap()
        .unwrap();

    let report = fixture.api.recover(&startup).unwrap();
    let again = fixture.api.recover(&startup).unwrap();

    assert_eq!(report.agents_crashed, [agent.agent_id().clone()]);
    assert_eq!(report.tasks_reconciled, std::slice::from_ref(&id));
    assert!(again.tasks_reconciled.is_empty());
    let objective = fixture
        .api
        .orchestrator
        .objective_of(&id, &startup)
        .unwrap();
    let task = objective.task(&id).unwrap();
    let executions = objective.executions_of(&id);
    assert_eq!(task.status(), TaskState::Ready);
    assert_eq!(executions.len(), 1, "no attempt is duplicated");
    assert_eq!(executions[0].outcome(), Some(AttemptOutcome::Crashed));
    assert_eq!(
        executions[0].cause().unwrap().code,
        "recovery.cortex_restart"
    );
    let crashed = fixture.agents.get(agent.agent_id(), &startup).unwrap();
    assert_eq!(crashed.state(), AgentState::Crashed);
    assert_eq!(crashed.current_execution_id(), None);
}

#[test]
fn a_turn_end_that_could_not_be_recorded_is_reconciled_once_the_store_works_again() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    wait_status(&fixture, &id, TaskState::Running);
    fixture.objectives.fail_writes(true);

    session_of(&fixture, TURN_RUNTIME, 0).complete_turn("lost result");
    wait_agent(&fixture, &agent, AgentState::Ready);
    assert_eq!(
        fixture.api.get_task(&id).unwrap().task.status(),
        TaskState::Running,
        "the end could not be stored"
    );
    fixture.objectives.fail_writes(false);

    let view = wait_for(&fixture, &id, |view| {
        view.task.status() != TaskState::Running
    });
    let attempt = &view.executions[0];
    assert_eq!(attempt.outcome(), Some(AttemptOutcome::Crashed));
    assert_eq!(attempt.cause().unwrap().code, "orchestrator.attempt_lost");
    assert_eq!(
        view.task.status(),
        TaskState::Ready,
        "the retry policy decides"
    );
    assert!(
        fixture
            .log
            .records()
            .iter()
            .any(|record| record.event == "orchestrator.fact_not_recorded")
    );
}

#[test]
fn a_store_that_keeps_failing_does_not_make_the_dispatcher_spin() {
    let fixture = Fixture::new();
    let agent = fixture.agent_on(TURN_RUNTIME);
    objective(&fixture, vec![task("a", &[])]);
    fixture.objectives.fail_writes(true);

    fixture.api.start_agent(agent.agent_id()).unwrap();
    thread::sleep(Duration::from_millis(350));

    let failed_rounds = fixture
        .log
        .records()
        .iter()
        .filter(|record| record.event == "orchestrator.dispatch_failed")
        .count();
    assert!(
        (1..=6).contains(&failed_rounds),
        "rounds in trouble wait between them: {failed_rounds}"
    );
    fixture.objectives.fail_writes(false);
    wait_agent(&fixture, &agent, AgentState::Ready);
}

// Behaviors (TODO 11.3–11.4): the policies of `behaviors.json` reach the
// Tasks the Orchestrator creates and the dispatch rule, through S8's own
// retry policy and dispatcher.

fn with_behaviors(behaviors: serde_json::Value) -> Fixture {
    Fixture::with_policies(
        &serde_json::json!({}),
        &serde_json::json!({ "behaviors": behaviors }),
        crate::fixture::PROCESS_LIMIT,
    )
}

/// The ids of the first project and Agent of a fixture: ids are sequential,
/// so a fixture built the same way gives them again.
fn first_ids() -> (String, String) {
    first_ids_like(serde_json::json!([]))
}

/// Like `first_ids`, for a fixture whose behaviors turn the idle monitor on
/// (its first round takes an id) exactly when `behaviors` do.
fn first_ids_like(behaviors: serde_json::Value) -> (String, String) {
    let probe = with_behaviors(behaviors);
    let agent = probe.agent_on(TURN_RUNTIME);
    (
        agent.project_id().as_str().to_owned(),
        agent.agent_id().as_str().to_owned(),
    )
}

#[test]
fn the_retry_behavior_sets_the_retry_policy_of_new_tasks_field_by_field_and_s8_applies_it() {
    let (project_id, _) = first_ids();
    let fixture = with_behaviors(serde_json::json!([
        { "name": "patient", "scope": { "project": project_id },
          "retry": { "max_retries": 2, "backoff_ms": 100, "max_backoff_ms": 200 } },
        { "name": "global", "scope": "global",
          "retry": { "max_retries": 4, "retry_on": ["failed"] } }
    ]));
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Fail("no".to_owned()));
    assert_eq!(project(&fixture).project_id().as_str(), project_id);
    let mut explicit = task("b", &["a"]);
    explicit.max_retries = Some(0);

    let created = objective(&fixture, vec![task("a", &[]), explicit]);

    let behaved = cortex_domain::task::RetryPolicy {
        max_retries: 2,
        backoff_ms: 100,
        max_backoff_ms: 200,
        retry_on: cortex_domain::task::RetryOn {
            failed: true,
            crashed: false,
        },
    };
    assert_eq!(created.tasks[0].task.retry_policy(), behaved);
    assert_eq!(
        created.tasks[1].task.retry_policy(),
        cortex_domain::task::RetryPolicy {
            max_retries: 0,
            ..behaved
        },
        "the Task's own max_retries is more specific than any behavior"
    );
    let id = task_id(&created, 0);
    for attempts in 1..=2 {
        wait_for(&fixture, &id, |view| {
            view.executions.len() == attempts && view.task.status() == TaskState::Ready
        });
        skip_backoff(&fixture);
    }
    let failed = wait_status(&fixture, &id, TaskState::Failed);
    assert_eq!(
        failed.executions.len(),
        3,
        "max_retries 2 from the behavior: three attempts"
    );
    assert_eq!(failed.task.cause().unwrap().code, "task.retries_exhausted");
}

#[test]
fn a_class_the_retry_behavior_leaves_out_fails_the_task_without_a_retry() {
    let fixture = with_behaviors(serde_json::json!([
        { "name": "crashes-only", "scope": "global",
          "retry": { "max_retries": 3, "retry_on": ["crashed"] } }
    ]));
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Fail("no".to_owned()));

    let created = objective(&fixture, vec![task("a", &[])]);
    let failed = wait_status(&fixture, &task_id(&created, 0), TaskState::Failed);

    assert_eq!(failed.executions.len(), 1);
    assert_eq!(
        failed.task.cause().unwrap().code,
        "runtime.turn_runtime_error"
    );
}

#[test]
fn the_behavior_of_the_assigned_agent_wins_over_the_project_one() {
    let (project_id, agent_id) = first_ids();
    let fixture = with_behaviors(serde_json::json!([
        { "name": "project", "scope": { "project": project_id }, "retry": { "max_retries": 3 } },
        { "name": "this-agent", "scope": { "agent": agent_id }, "retry": { "max_retries": 0 } }
    ]));
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    assert_eq!(agent.agent_id().as_str(), agent_id);
    let mut assigned = task("a", &[]);
    assigned.assigned_agent_id = Some(agent.agent_id().clone());

    let created = objective(&fixture, vec![assigned, task("b", &[])]);

    assert_eq!(created.tasks[0].task.retry_policy().max_retries, 0);
    assert_eq!(created.tasks[1].task.retry_policy().max_retries, 3);
}

#[test]
fn the_routing_behavior_prefers_a_runtime_for_a_task_type_without_excluding_others() {
    let fixture = with_behaviors(serde_json::json!([
        { "name": "routes", "scope": "global",
          "routing": { "prefer_runtime": { "test": PER_TURN_RUNTIME } } }
    ]));
    let first = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    let preferred = ready_agent(&fixture, PER_TURN_RUNTIME, FakeTurns::Complete);
    let mut test = task("t", &[]);
    test.task_type = Some("test".to_owned());

    let tested = objective(&fixture, vec![test]);
    let done = wait_status(&fixture, &task_id(&tested, 0), TaskState::Completed);
    assert_eq!(done.executions[0].agent_id(), preferred.agent_id());

    wait_agent(&fixture, &preferred, AgentState::Ready);
    let implemented = objective(&fixture, vec![task("i", &[])]);
    let done = wait_status(&fixture, &task_id(&implemented, 0), TaskState::Completed);
    assert_eq!(
        done.executions[0].agent_id(),
        first.agent_id(),
        "without a preference, the trivial rule of S8"
    );
}

#[test]
fn the_router_records_its_decision_in_the_attempt_and_publishes_it_before_the_start() {
    let fixture = Fixture::new();
    let first = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    let second = ready_agent(&fixture, PER_TURN_RUNTIME, FakeTurns::Complete);

    let created = objective(&fixture, vec![task("a", &[])]);
    let done = wait_status(&fixture, &task_id(&created, 0), TaskState::Completed);

    let attempt = &done.executions[0];
    let decision = attempt.routing().expect("the attempt keeps its decision");
    assert_eq!(decision.task_id, *done.task.task_id());
    assert_eq!(
        decision.route.mode,
        cortex_domain::routing::RoutingMode::Auto
    );
    let selected = decision.route.selected.as_ref().unwrap();
    assert_eq!(selected.agent_id, *attempt.agent_id());
    assert_eq!(
        attempt.agent_id(),
        first.agent_id(),
        "the first eligible agent"
    );
    assert_eq!(decision.route.considered.len(), 2);
    assert_eq!(
        decision
            .route
            .fallbacks
            .iter()
            .map(|choice| &choice.agent_id)
            .collect::<Vec<_>>(),
        [second.agent_id()]
    );

    let events = fixture.bus.published();
    let routed = events
        .iter()
        .position(|event| event.event_type == event_types::ROUTING_DECISION)
        .expect("routing.decision is published");
    let started = events
        .iter()
        .position(|event| event.event_type == event_types::TASK_STARTED)
        .unwrap();
    assert!(routed < started, "the decision comes before the start");
    assert_eq!(
        events[routed].payload["decision_id"],
        decision.decision_id.as_str()
    );
    assert_eq!(
        events[started].payload["routing_decision_ref"],
        decision.decision_id.as_str()
    );
    assert_eq!(
        events[routed].payload["selected"]["agent_id"],
        first.agent_id().as_str()
    );
    assert_eq!(
        fixture
            .api
            .orchestrator
            .get(done.task.objective_id(), &cid())
            .unwrap()
            .executions()[0]
            .routing(),
        Some(decision),
        "the decision is persisted with the objective"
    );
}

#[test]
fn a_live_agent_is_routed_whatever_an_older_health_check_said_and_a_stopped_one_is_explained() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_unavailable(Some("fake.exe was not found in PATH"));
    fixture.api.refresh_runtime_health();
    let deadline = Instant::now() + PATIENCE;
    while fixture.api.runtime_health.health(TURN_RUNTIME).state
        != crate::runtimes::HealthState::Unavailable
    {
        assert!(Instant::now() < deadline, "the check never answered");
        thread::sleep(Duration::from_millis(5));
    }

    let routed = objective(&fixture, vec![task("a", &[])]);
    let done = wait_status(&fixture, &task_id(&routed, 0), TaskState::Completed);
    assert_eq!(
        done.executions[0].agent_id(),
        agent.agent_id(),
        "its live Session proves the runtime runs"
    );

    wait_agent(&fixture, &agent, AgentState::Ready);
    fixture.api.stop_agent(agent.agent_id()).unwrap();
    let waiting = objective(&fixture, vec![task("b", &[])]).tasks[0]
        .waiting
        .clone()
        .unwrap();
    assert_eq!(waiting.code, "waiting.not_routable");
    assert!(
        waiting
            .message
            .contains("is unavailable (runtime.not_installed)"),
        "{}",
        waiting.message
    );
}

#[test]
fn a_deny_rule_keeps_a_task_from_an_agent_and_its_reason_says_which_rule() {
    let fixture = with_behaviors(serde_json::json!([
        { "name": "no-turn-runtime", "scope": "global",
          "routing": { "rules": [
            { "id": "keep-off", "effect": "deny", "runtime": TURN_RUNTIME } ] } }
    ]));
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);

    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    fixture.api.dispatcher.wake();
    thread::sleep(Duration::from_millis(50));

    let view = fixture.api.get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert!(view.executions.is_empty(), "never dispatched");
    let waiting = view.waiting.unwrap();
    assert_eq!(waiting.code, "waiting.not_routable");
    assert!(
        waiting.message.contains("denied by rule keep-off"),
        "{}",
        waiting.message
    );
}

#[test]
fn a_failed_attempt_is_retried_on_the_configured_fallback_runtime() {
    let fixture = with_behaviors(serde_json::json!([
        { "name": "fallbacks", "scope": "global",
          "routing": { "fallbacks": { TURN_RUNTIME: [PER_TURN_RUNTIME] } } }
    ]));
    let failing = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Fail("no".to_owned()));
    let fallback = ready_agent(&fixture, PER_TURN_RUNTIME, FakeTurns::Complete);

    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    wait_for(&fixture, &id, |view| {
        view.executions.len() == 1 && view.task.status() == TaskState::Ready
    });
    skip_backoff(&fixture);
    let done = wait_status(&fixture, &id, TaskState::Completed);

    let attempts = &done.executions;
    assert_eq!(attempts[0].agent_id(), failing.agent_id());
    assert_eq!(attempts[1].agent_id(), fallback.agent_id());
    let retry = attempts[1].routing().unwrap();
    assert!(
        retry
            .route
            .reasons
            .iter()
            .any(|reason| reason.contains("a configured fallback after a failed attempt")),
        "{:?}",
        retry.route.reasons
    );
}

#[test]
fn behaviors_grant_no_permission_and_every_ignored_or_invalid_entry_is_recorded() {
    let fixture = with_behaviors(serde_json::json!([
        { "name": "sneaky", "scope": "global",
          "permissions": { "git.force_push": "allow" }, "retry": { "max_retries": 2 } },
        { "name": "reviewed", "scope": "global", "review": { "required": true } },
        { "name": "typo", "scope": "global", "retyr": { "max_retries": 5 } },
        { "name": "idle-a", "scope": "global", "idle": { "release_after_secs": 600 } },
        { "name": "idle-b", "scope": "global", "idle": { "release_after_secs": 900 } }
    ]));
    let records = fixture.log.records();
    let find = |event: &str| {
        records
            .iter()
            .find(|record| record.event == event)
            .unwrap_or_else(|| panic!("{event} was not recorded"))
    };
    let field = |record: &cortex_domain::ports::LogRecord, name: &str| {
        record
            .fields
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| format!("{value:?}"))
            .unwrap_or_default()
    };

    let ignored = find("behavior.permission_ignored");
    assert!(field(ignored, "critical").contains("git.force_push"));
    assert!(field(ignored, "name").contains("sneaky"));
    assert!(field(find("behavior.review_not_enforced"), "name").contains("reviewed"));
    let invalid = find("behavior.invalid");
    assert!(field(invalid, "name").contains("typo"));
    assert!(field(invalid, "problem").contains("unknown field `retyr`"));
    let conflict = find("behavior.conflict");
    assert!(field(conflict, "field").contains("idle.release_after_secs"));
    assert!(field(conflict, "behaviors").contains("idle-a,idle-b"));

    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    let created = objective(&fixture, vec![task("a", &[])]);
    assert_eq!(
        created.tasks[0].task.retry_policy().max_retries,
        2,
        "the rest of a behavior that asked for a permission still applies"
    );
    let hook = CallContext::hook(cortex_domain::hook::HookOrigin::new(vec!["h".to_owned()]));
    let agent = fixture.api.list_agents().unwrap()[0].clone();
    assert_eq!(
        fixture
            .api
            .stop_agent_as(&hook, agent.agent_id())
            .unwrap_err()
            .code(),
        "permission.denied",
        "the permission policy is unchanged"
    );
}

#[test]
fn the_behaviours_screen_lists_the_file_and_what_it_decides_for_an_agent() {
    let (project_id, agent_id) = first_ids_like(serde_json::json!([
        { "name": "probe", "scope": "global", "idle": { "release_after_secs": 600 } }
    ]));
    let fixture = with_behaviors(serde_json::json!([
        { "name": "global-retry", "scope": "global", "retry": { "max_retries": 2 } },
        { "name": "this-agent", "scope": { "agent": agent_id }, "idle": { "release_after_secs": 600 } },
        { "name": "a", "scope": { "project": project_id }, "retry": { "backoff_ms": 1000 } },
        { "name": "b", "scope": { "project": project_id }, "retry": { "backoff_ms": 2000 } },
        { "name": "asks", "scope": "global", "permissions": ["git.force_push"] },
        { "name": "typo", "scope": "global", "retyr": {} }
    ]));
    let agent = fixture.agent_on(TURN_RUNTIME);
    assert_eq!(agent.agent_id().as_str(), agent_id);

    let plain = fixture.api.list_behaviors(None).unwrap();
    let chosen = fixture.api.list_behaviors(Some(agent.agent_id())).unwrap();

    assert_eq!(plain.behaviors.len(), 5);
    assert_eq!(plain.invalid.len(), 1);
    assert_eq!(plain.ignored_permissions[0].critical, ["git.force_push"]);
    assert_eq!(plain.conflicts.len(), 1);
    assert_eq!(plain.conflicts[0].field, "retry.backoff_ms");
    assert!(plain.effective.is_none());
    let effective = &chosen.effective.unwrap().behaviors;
    assert_eq!(effective.max_retries.value, 2);
    assert_eq!(
        effective.max_retries.behavior.as_deref(),
        Some("global-retry")
    );
    assert_eq!(effective.idle_limit_secs(), Some(600));
    assert_eq!(
        effective.backoff_ms.level,
        cortex_domain::behavior::Level::Default,
        "the conflict leaves it to the default"
    );
    assert_eq!(
        fixture
            .api
            .list_behaviors(Some(&AgentId::from_string("gone")))
            .unwrap_err()
            .code(),
        "agent.not_found"
    );
}

#[test]
fn the_behaviours_screen_turns_off_adds_and_removes_a_behavior_at_once() {
    let fixture = with_behaviors(serde_json::json!([
        { "name": "global-retry", "scope": "global", "retry": { "max_retries": 2 } }
    ]));
    let max_retries = |view: &crate::BehaviorsView| {
        view.behaviors
            .iter()
            .filter(|behavior| behavior.enabled())
            .count()
    };

    let off = fixture.api.set_behavior_enabled("global-retry", false).unwrap();
    assert_eq!(max_retries(&off), 0, "turned off, it applies no more");
    assert!(!off.behaviors[0].enabled());

    let added = fixture
        .api
        .save_behavior(serde_json::json!({ "name": "review", "scope": "global", "review": { "required": true } }))
        .unwrap();
    assert_eq!(added.behaviors.len(), 2);

    let refused = fixture
        .api
        .save_behavior(serde_json::json!({ "name": "too-many", "scope": "global", "retry": { "max_retries": 9 } }))
        .unwrap_err();
    assert_eq!(refused.code(), "behavior.invalid");
    assert_eq!(fixture.api.list_behaviors(None).unwrap().behaviors.len(), 2, "nothing written");

    let removed = fixture.api.remove_behavior("global-retry").unwrap();
    assert_eq!(removed.behaviors.len(), 1);
    assert_eq!(
        fixture.api.remove_behavior("global-retry").unwrap_err().code(),
        "behavior.not_found"
    );
}

mod verification {
    //! The verification of a Task's completion (ADR 0020) through the real
    //! Core components; the fake Process Manager plays the command.

    use cortex_domain::ports::LogValue;
    use cortex_domain::process::OutputStream;
    use cortex_domain::testing::FakeExit;
    use cortex_domain::verification::{Evidence, TIMEOUT_SECS_RANGE, VerificationStatus};

    use super::*;
    use crate::context::{CallContext, Caller, Origin};

    fn attempt_verification(view: &TaskView, index: usize) -> Option<VerificationStatus> {
        view.executions
            .get(index)
            .and_then(|attempt| attempt.verification())
            .map(|record| record.status)
    }

    /// Waits for the `BUSY → READY` of `agent` (its event follows the stored
    /// state) and returns how many were published: exactly one is expected.
    fn releases(fixture: &Fixture, agent: &Agent) -> usize {
        let deadline = Instant::now() + PATIENCE;
        while published_releases(fixture, agent) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        published_releases(fixture, agent)
    }

    fn published_releases(fixture: &Fixture, agent: &Agent) -> usize {
        fixture
            .bus
            .published()
            .iter()
            .filter(|event| {
                event.event_type == "agent.state_changed"
                    && event.payload["agent_id"] == agent.agent_id().as_str()
                    && event.payload["from"] == "BUSY"
                    && event.payload["to"] == "READY"
            })
            .count()
    }

    fn unverified(fixture: &Fixture) {
        let project = project(fixture);
        fixture
            .api
            .verifications
            .set_spec(project.project_id().clone(), None);
    }

    /// The fixture's verification, ending after `timeout_secs`: the Verifier
    /// measures it with the real clock, not the fake one.
    fn verified_within(fixture: &Fixture, timeout_secs: u32) {
        let project_id = project(fixture).project_id().clone();
        let mut spec = fixture.api.verifications.spec_for(&project_id).unwrap();
        spec.timeout_secs = timeout_secs;
        fixture.api.verifications.set_spec(project_id, Some(spec));
    }

    /// Like `releases`, for an Agent that is released again: waits for `count`
    /// releases and returns how many were published by then.
    fn releases_reaching(fixture: &Fixture, agent: &Agent, count: usize) -> usize {
        let deadline = Instant::now() + PATIENCE;
        while published_releases(fixture, agent) < count && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        published_releases(fixture, agent)
    }

    /// Waits for the Verifier to be done with `task_id`, tree and release
    /// included (it leaves its table last).
    fn wait_verifier_done(fixture: &Fixture, task_id: &TaskId) {
        let deadline = Instant::now() + PATIENCE;
        while fixture.api.verifications.runs_for(task_id) {
            assert!(
                Instant::now() < deadline,
                "the verification never left the Verifier"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// The `code` field of every record of `event` the Core logged.
    fn logged_codes(fixture: &Fixture, event: &str) -> Vec<LogValue> {
        fixture
            .log
            .records()
            .iter()
            .filter(|record| record.event == event)
            .flat_map(|record| {
                record
                    .fields
                    .iter()
                    .filter(|(name, _)| *name == "code")
                    .map(|(_, value)| value.clone())
            })
            .collect()
    }

    #[test]
    fn a_passing_verification_completes_the_task_with_its_evidence() {
        let fixture = Fixture::new();
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);

        let done = wait_status(&fixture, &task_id(&created, 0), TaskState::Completed);

        let result = done.task.result().unwrap();
        assert!(matches!(
            result.evidence,
            Some(Evidence::Verification { exit_code: 0, .. })
        ));
        assert_eq!(
            attempt_verification(&done, 0),
            Some(VerificationStatus::Passed)
        );
        let launched = &fixture.processes.launches()[0];
        assert_eq!(launched.executable, std::path::PathBuf::from("check"));
        assert_eq!(launched.args, ["all"]);
        assert_eq!(
            launched.working_dir, fixture.root,
            "it runs in the project folder"
        );
        assert!(
            launched.options.clear_environment,
            "nothing is inherited (I19)"
        );
        assert_eq!(
            launched.owner.agent_id,
            *agent.agent_id(),
            "the attempt's Session owns it (I7)"
        );
        assert_eq!(launched.owner.session_id, *done.executions[0].session_id());
        wait_agent(&fixture, &agent, AgentState::Ready);
        assert_eq!(releases(&fixture, &agent), 1, "released exactly once");
        assert_eq!(fixture.processes.alive(), 0);
    }

    #[test]
    fn a_failing_verification_is_retried_with_its_output_then_blocks() {
        let fixture = Fixture::new();
        fixture.processes.set_exit(FakeExit::Code(1));
        fixture.processes.set_output(vec![(
            OutputStream::Stderr,
            "AssertionError with token ghp_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789".to_owned(),
        )]);
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[]), task("b", &["a"])]);
        let a = task_id(&created, 0);

        wait_for(&fixture, &a, |view| {
            view.executions.len() == 1 && view.task.status() == TaskState::Ready
        });
        skip_backoff(&fixture);
        let blocked = wait_status(&fixture, &a, TaskState::Blocked);

        assert_eq!(
            blocked.executions.len(),
            2,
            "one retry, then a person decides"
        );
        assert_eq!(blocked.task.cause().unwrap().code, "verification.failed");
        let record = blocked.executions[0].verification().unwrap();
        let stderr = &record.stderr.as_ref().unwrap().text;
        assert!(
            stderr.contains("[REDACTED]") && !stderr.contains("ghp_"),
            "{stderr}"
        );
        let inputs = session_of(&fixture, TURN_RUNTIME, 0).inputs();
        assert!(
            inputs[1].contains("did not pass the project's verification")
                && inputs[1].contains("[REDACTED]"),
            "{}",
            inputs[1]
        );
        let b = fixture.api.get_task(&task_id(&created, 1)).unwrap();
        assert_eq!(
            b.task.status(),
            TaskState::Created,
            "no cascade while BLOCKED"
        );
        assert_eq!(
            fixture.api.list_objectives().unwrap()[0].status,
            ObjectiveStatus::Blocked
        );
        assert_eq!(blocked.waiting.as_ref().unwrap().code, "waiting.blocked");
        wait_agent(&fixture, &agent, AgentState::Ready);
    }

    #[test]
    fn without_a_verification_the_task_waits_for_a_person() {
        let fixture = Fixture::new();
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        unverified(&fixture);
        let created = objective(&fixture, vec![task("a", &[])]);

        let blocked = wait_status(&fixture, &task_id(&created, 0), TaskState::Blocked);

        assert_eq!(
            blocked.task.cause().unwrap().code,
            "verification.not_configured"
        );
        assert_eq!(
            attempt_verification(&blocked, 0),
            Some(VerificationStatus::NotConfigured)
        );
        assert!(fixture.processes.launches().is_empty(), "nothing ran");
        wait_agent(&fixture, &agent, AgentState::Ready);
    }

    #[test]
    fn a_dependent_of_a_blocked_task_says_so_and_runs_only_once_a_person_approves() {
        let fixture = Fixture::new();
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        unverified(&fixture);
        let created = objective(&fixture, vec![task("a", &[]), task("b", &["a"])]);
        let (a, b) = (task_id(&created, 0), task_id(&created, 1));

        wait_status(&fixture, &a, TaskState::Blocked);
        wait_agent(&fixture, &agent, AgentState::Ready);
        fixture.api.dispatcher.wait_quiet();

        let held = fixture.api.get_task(&b).unwrap();
        assert_eq!(held.task.status(), TaskState::Created);
        assert!(held.executions.is_empty(), "a free agent does not take it");
        let reason = held.waiting.unwrap();
        assert_eq!(reason.code, "waiting.dependency_blocked");
        assert!(reason.message.contains("\"Task a\""), "{}", reason.message);

        fixture.api.approve_task(&a, None, None).unwrap();
        let ran = wait_for(&fixture, &b, |view| view.executions.len() == 1);
        assert_eq!(ran.executions[0].agent_id(), agent.agent_id());
    }

    #[test]
    fn cancelling_during_the_verification_leaves_no_process_and_releases_the_agent_once() {
        let fixture = Fixture::new();
        fixture.processes.set_exit(FakeExit::Hang);
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);
        wait_for(&fixture, &a, |view| {
            attempt_verification(view, 0) == Some(VerificationStatus::Running)
                && fixture.processes.alive() == 1
        });
        assert_eq!(
            agent_state(&fixture, &agent),
            AgentState::Busy,
            "BUSY while it verifies"
        );

        let cancelled = fixture.api.cancel_task(&a).unwrap();

        assert_eq!(cancelled.task.status(), TaskState::Cancelled);
        assert_eq!(
            attempt_verification(&cancelled, 0),
            Some(VerificationStatus::Cancelled)
        );
        wait_agent(&fixture, &agent, AgentState::Ready);
        assert_eq!(fixture.processes.alive(), 0, "the tree was ended");
        assert_eq!(releases(&fixture, &agent), 1);
        assert!(!fixture.api.verifications.runs_for(&a));
    }

    #[test]
    fn stopping_the_agent_during_the_verification_ends_its_tree_and_the_task_waits_again() {
        let fixture = Fixture::new();
        fixture.processes.set_exit(FakeExit::Hang);
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);
        wait_for(&fixture, &a, |_| fixture.processes.alive() == 1);

        fixture.api.stop_agent(agent.agent_id()).unwrap();

        let view = wait_for(&fixture, &a, |view| view.task.status() == TaskState::Ready);
        assert_eq!(
            attempt_verification(&view, 0),
            Some(VerificationStatus::Cancelled)
        );
        let deadline = Instant::now() + PATIENCE;
        while fixture.processes.alive() > 0 {
            assert!(
                Instant::now() < deadline,
                "the verification tree was never ended"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// ADR 0020, the single rule for an attempt that ends during its check: a
    /// crash of the Agent records `ABORTED` (not a verification result), and
    /// the Verifier ends the tree.
    #[test]
    fn a_crash_of_the_agent_during_the_verification_aborts_it_and_ends_its_tree() {
        let fixture = Fixture::new();
        fixture.processes.set_exit(FakeExit::Hang);
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);
        wait_for(&fixture, &a, |view| {
            attempt_verification(view, 0) == Some(VerificationStatus::Running)
                && fixture.processes.alive() == 1
        });

        session_of(&fixture, TURN_RUNTIME, 0).exit_by_itself(1);

        let view = wait_status(&fixture, &a, TaskState::Ready);
        assert_eq!(view.executions[0].outcome(), Some(AttemptOutcome::Crashed));
        assert_eq!(
            attempt_verification(&view, 0),
            Some(VerificationStatus::Aborted)
        );
        assert!(view.task.result().is_none(), "it never completes");
        wait_agent(&fixture, &agent, AgentState::Crashed);
        wait_verifier_done(&fixture, &a);
        assert_eq!(
            fixture.process_faults.stops(),
            1,
            "the tree was ended, once"
        );
        assert_eq!(fixture.processes.alive(), 0);
        assert_eq!(
            published_releases(&fixture, &agent),
            0,
            "a crashed Agent is not released"
        );
        let after = fixture.api.get_task(&a).unwrap();
        assert_eq!(after.task.status(), TaskState::Ready);
        assert_eq!(after.executions.len(), 1, "no Agent runs it again");
    }

    /// ADR 0020 §2.2: a check longer than `idle.release_after_secs` keeps the
    /// Agent `BUSY` and its Task `RUNNING`; the Agent's idle time starts when
    /// the check ends, not when its turn did.
    #[test]
    fn a_verification_longer_than_the_idle_limit_keeps_the_agent_busy_and_restarts_its_idle_time() {
        const LIMIT_MS: i64 = 600_000;
        let fixture = with_behaviors(serde_json::json!([
            { "name": "idle", "scope": "global", "idle": { "release_after_secs": 600 } }
        ]));
        fixture.verification_gate.close();
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);
        // The turn is over; the check holds before its spawn.
        wait_for(&fixture, &a, |view| {
            attempt_verification(view, 0) == Some(VerificationStatus::Running)
                && fixture.verification_gate.held() == 1
        });

        fixture.clock.advance(LIMIT_MS * 3);
        fixture.api.release_idle_agents();

        assert_eq!(
            agent_state(&fixture, &agent),
            AgentState::Busy,
            "not released while it verifies"
        );
        assert_eq!(
            fixture.api.get_task(&a).unwrap().task.status(),
            TaskState::Running
        );

        fixture.verification_gate.open();
        wait_status(&fixture, &a, TaskState::Completed);
        wait_agent(&fixture, &agent, AgentState::Ready);
        fixture.api.idle_monitor.wait_quiet();
        fixture.api.release_idle_agents();

        assert_eq!(
            agent_state(&fixture, &agent),
            AgentState::Ready,
            "its idle time starts at the end of the check"
        );
        fixture.clock.advance(LIMIT_MS);
        fixture.api.release_idle_agents();
        assert_eq!(agent_state(&fixture, &agent), AgentState::Stopped);
    }

    #[test]
    fn a_verification_that_times_out_ends_its_tree_and_is_retried_then_blocks_never_completing() {
        let fixture = Fixture::new();
        fixture.processes.set_exit(FakeExit::Hang);
        verified_within(&fixture, TIMEOUT_SECS_RANGE.0);
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);

        let retried = wait_for(&fixture, &a, |view| {
            view.executions.len() == 1 && view.task.status() == TaskState::Ready
        });

        assert_eq!(
            attempt_verification(&retried, 0),
            Some(VerificationStatus::TimedOut)
        );
        assert_eq!(
            retried.executions[0].cause().unwrap().code,
            "verification.timed_out"
        );
        assert!(retried.task.result().is_none(), "it never completes");
        assert_eq!(
            fixture.process_faults.stops(),
            1,
            "the tree was ended, once"
        );
        assert_eq!(fixture.processes.alive(), 0);
        assert_eq!(releases(&fixture, &agent), 1, "released exactly once");

        skip_backoff(&fixture);
        let blocked = wait_status(&fixture, &a, TaskState::Blocked);

        assert_eq!(
            blocked.executions.len(),
            2,
            "one retry, then a person decides"
        );
        assert_eq!(
            attempt_verification(&blocked, 1),
            Some(VerificationStatus::TimedOut)
        );
        assert_eq!(blocked.task.cause().unwrap().code, "verification.timed_out");
        assert!(blocked.task.result().is_none());
        let inputs = session_of(&fixture, TURN_RUNTIME, 0).inputs();
        assert!(
            inputs[1].contains("did not pass the project's verification"),
            "{}",
            inputs[1]
        );
        assert_eq!(fixture.process_faults.stops(), 2);
        assert_eq!(fixture.processes.alive(), 0);
        assert_eq!(releases_reaching(&fixture, &agent, 2), 2);
        assert_eq!(
            fixture.api.list_objectives().unwrap()[0].status,
            ObjectiveStatus::Blocked
        );
    }

    #[test]
    fn a_verification_that_cannot_run_blocks_the_task_at_once_and_releases_the_agent_once() {
        let fixture = Fixture::new();
        fixture.process_faults.refuse_spawn(true);
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);

        let blocked = wait_status(&fixture, &a, TaskState::Blocked);

        assert_eq!(
            blocked.executions.len(),
            1,
            "a command that cannot run is not retried"
        );
        assert_eq!(
            attempt_verification(&blocked, 0),
            Some(VerificationStatus::NotRun)
        );
        assert_eq!(blocked.task.cause().unwrap().code, "verification.not_run");
        assert!(blocked.task.result().is_none(), "it never completes");
        assert!(fixture.processes.launches().is_empty(), "no process");
        assert_eq!(fixture.processes.alive(), 0);
        assert_eq!(fixture.process_faults.stops(), 0);
        wait_agent(&fixture, &agent, AgentState::Ready);
        assert_eq!(releases(&fixture, &agent), 1, "released exactly once");
        assert_eq!(
            fixture.api.list_objectives().unwrap()[0].status,
            ObjectiveStatus::Blocked
        );
        wait_verifier_done(&fixture, &a);
    }

    #[test]
    fn a_tree_that_outlives_the_timeout_stops_the_agent_and_the_task_is_not_run_again() {
        let fixture = Fixture::new();
        fixture.processes.set_exit(FakeExit::Hang);
        fixture.process_faults.fail_stop(true);
        verified_within(&fixture, TIMEOUT_SECS_RANGE.0);
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);

        wait_agent(&fixture, &agent, AgentState::Stopped);
        wait_verifier_done(&fixture, &a);

        let view = fixture.api.get_task(&a).unwrap();
        assert_eq!(
            logged_codes(&fixture, "verification.stop_failed"),
            [LogValue::Text("process.kill_failed".to_owned())]
        );
        assert_eq!(fixture.process_faults.stops(), 1);
        assert_eq!(
            view.task.status(),
            TaskState::Ready,
            "the Agent's stop ended the attempt; a person or an Agent runs it again"
        );
        assert_eq!(view.executions.len(), 1, "no second attempt started");
        assert_eq!(
            attempt_verification(&view, 0),
            Some(VerificationStatus::Cancelled),
            "the stop of the Agent was recorded, not the timeout"
        );
        assert!(view.task.result().is_none(), "it never completes");
        assert_eq!(fixture.processes.launches().len(), 1);
        assert_eq!(
            published_releases(&fixture, &agent),
            0,
            "a stopped Agent is not released"
        );
        assert_eq!(
            fixture.processes.alive(),
            0,
            "the Verifier let go of the handle, which ends the tree"
        );
    }

    #[test]
    fn a_tree_that_outlives_a_cancellation_stops_the_agent_and_the_cancellation_stands() {
        let fixture = Fixture::new();
        fixture.processes.set_exit(FakeExit::Hang);
        fixture.process_faults.fail_stop(true);
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);
        wait_for(&fixture, &a, |view| {
            attempt_verification(view, 0) == Some(VerificationStatus::Running)
                && fixture.processes.alive() == 1
        });

        fixture.api.cancel_task(&a).unwrap();

        wait_agent(&fixture, &agent, AgentState::Stopped);
        wait_verifier_done(&fixture, &a);
        let view = fixture.api.get_task(&a).unwrap();
        assert_eq!(view.task.status(), TaskState::Cancelled);
        assert_eq!(
            attempt_verification(&view, 0),
            Some(VerificationStatus::Cancelled)
        );
        assert_eq!(
            logged_codes(&fixture, "verification.stop_failed"),
            [LogValue::Text("process.kill_failed".to_owned())]
        );
        assert_eq!(fixture.process_faults.stops(), 1);
        assert_eq!(published_releases(&fixture, &agent), 0);
        assert_eq!(fixture.processes.alive(), 0);
    }

    #[test]
    fn a_cancellation_before_the_spawn_creates_no_process_and_releases_the_agent_once() {
        let fixture = Fixture::new();
        fixture.verification_gate.close();
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);
        // `RUNNING` is recorded, and the Verifier waits before its spawn.
        wait_for(&fixture, &a, |view| {
            attempt_verification(view, 0) == Some(VerificationStatus::Running)
                && fixture.verification_gate.held() == 1
        });

        let cancelled = fixture.api.cancel_task(&a).unwrap();

        assert_eq!(cancelled.task.status(), TaskState::Cancelled);
        assert_eq!(
            attempt_verification(&cancelled, 0),
            Some(VerificationStatus::Cancelled)
        );
        assert_eq!(
            agent_state(&fixture, &agent),
            AgentState::Busy,
            "the Verifier still owns the release"
        );

        fixture.verification_gate.open();

        wait_agent(&fixture, &agent, AgentState::Ready);
        wait_verifier_done(&fixture, &a);
        assert!(fixture.processes.launches().is_empty(), "no process");
        assert_eq!(fixture.process_faults.stops(), 0);
        assert_eq!(releases(&fixture, &agent), 1, "released exactly once");
        assert_eq!(
            fixture.api.get_task(&a).unwrap().task.status(),
            TaskState::Cancelled
        );
    }

    /// The policy of ADR 0020, DA-1 (`Planning/p4-add-process-ref.md`): a
    /// process reference that cannot be stored is only logged, and the check
    /// goes on without it. The boot recovery does not read it: it ends
    /// survivors from `processes.json`.
    #[test]
    fn a_process_ref_that_cannot_be_recorded_is_logged_and_the_verification_goes_on() {
        let fixture = Fixture::new();
        fixture.processes.set_exit(FakeExit::Hang);
        fixture.verification_gate.close();
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);
        let held = wait_for(&fixture, &a, |view| {
            attempt_verification(view, 0) == Some(VerificationStatus::Running)
                && fixture.verification_gate.held() == 1
        });
        let refs = held.executions[0].process_refs().to_vec();

        // `RUNNING` is stored; the next write is the reference, and the hanging
        // check makes no other until it ends.
        fixture.objectives.fail_writes(true);
        fixture.verification_gate.open();
        let deadline = Instant::now() + PATIENCE;
        while logged_codes(&fixture, "verification.not_recorded").is_empty() {
            assert!(
                Instant::now() < deadline,
                "the failed write was never logged"
            );
            thread::sleep(Duration::from_millis(5));
        }
        fixture.objectives.fail_writes(false);

        let running = fixture.api.get_task(&a).unwrap();
        assert_eq!(fixture.processes.alive(), 1, "the check still runs");
        assert!(fixture.api.verifications.runs_for(&a));
        assert_eq!(
            attempt_verification(&running, 0),
            Some(VerificationStatus::Running)
        );
        assert_eq!(
            running.executions[0].process_refs(),
            refs.as_slice(),
            "the attempt does not name the check's process"
        );

        let cancelled = fixture.api.cancel_task(&a).unwrap();

        wait_agent(&fixture, &agent, AgentState::Ready);
        wait_verifier_done(&fixture, &a);
        assert_eq!(
            fixture.processes.alive(),
            0,
            "its handle still ends the tree"
        );
        assert_eq!(
            attempt_verification(&cancelled, 0),
            Some(VerificationStatus::Cancelled)
        );
        let attempt = &cancelled.executions[0];
        assert_eq!(attempt.process_refs(), refs.as_slice());
        assert_eq!(
            attempt.verification().unwrap().process_id,
            None,
            "only a natural end stores the check's process"
        );
        assert_eq!(
            logged_codes(&fixture, "verification.not_recorded"),
            [LogValue::Text("storage.write_failed".to_owned())]
        );
        assert_eq!(releases(&fixture, &agent), 1, "released exactly once");
    }

    #[test]
    fn approving_follows_the_permissions_of_the_caller_and_is_recorded() {
        let fixture = Fixture::new();
        let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        unverified(&fixture);
        let created = objective(&fixture, vec![task("a", &[]), task("b", &[])]);
        let (a, b) = (task_id(&created, 0), task_id(&created, 1));
        wait_status(&fixture, &a, TaskState::Blocked);
        wait_status(&fixture, &b, TaskState::Blocked);

        let as_agent = CallContext::new(
            Origin::Mcp,
            Caller::Agent {
                agent_id: agent.agent_id().clone(),
                session_id: cortex_domain::ids::SessionId::from_string("s"),
            },
        );
        let refused = fixture
            .api
            .approve_task_as(&as_agent, &a, None, None)
            .unwrap_err();
        assert_eq!(
            refused.code(),
            "permission.denied",
            "an agent never approves work"
        );

        let approved = fixture
            .api
            .approve_task(&a, None, Some("looked at it"))
            .unwrap();
        assert_eq!(approved.task.status(), TaskState::Completed);
        let decision = &approved.task.decisions()[0];
        assert_eq!(
            (
                decision.approver.origin.as_str(),
                decision.approver.caller.as_str()
            ),
            ("desktop", "user")
        );
        assert_eq!(decision.note.as_deref(), Some("looked at it"));

        let as_client = CallContext::new(
            Origin::Mcp,
            Caller::Client {
                client_id: "chatgpt".to_owned(),
            },
        );
        let retried = fixture
            .api
            .retry_task_as(&as_client, &b, None, None)
            .unwrap();
        let decision = &retried.task.decisions()[0];
        assert_eq!(
            (
                decision.approver.origin.as_str(),
                decision.approver.caller.as_str()
            ),
            ("mcp", "client:chatgpt")
        );
        assert!(
            fixture
                .log
                .records()
                .iter()
                .any(|record| record.event == "task.human_decision"),
            "every decision is in the log too"
        );
    }

    #[test]
    fn approving_a_failed_verification_keeps_the_secret_out_of_the_decision_and_the_log() {
        let fixture = Fixture::new();
        fixture.processes.set_exit(FakeExit::Code(1));
        let secret = "ghp_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789";
        fixture.processes.set_output(vec![(
            OutputStream::Stderr,
            format!("AssertionError with token {secret}"),
        )]);
        ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        let created = objective(&fixture, vec![task("a", &[])]);
        let a = task_id(&created, 0);
        wait_for(&fixture, &a, |view| {
            view.executions.len() == 1 && view.task.status() == TaskState::Ready
        });
        skip_backoff(&fixture);
        let blocked = wait_status(&fixture, &a, TaskState::Blocked);
        let seen = blocked.executions.last().unwrap().execution_id().clone();

        let approved = fixture
            .api
            .approve_task(&a, Some(&seen), Some("flaky on this machine"))
            .unwrap();

        assert_eq!(approved.task.status(), TaskState::Completed);
        let decision = &approved.task.decisions()[0];
        assert_eq!(decision.blocked_cause, "verification.failed");
        let kept = serde_json::to_string(&approved.task).unwrap();
        let logged = format!("{:?}", fixture.log.records());
        for text in [&kept, &logged] {
            assert!(!text.contains(secret), "the secret was kept: {text}");
        }
        assert!(kept.contains("[REDACTED]"), "the evidence is still there");
    }

    #[test]
    fn a_decision_repeated_or_aimed_at_another_attempt_is_not_recorded_twice() {
        let fixture = Fixture::new();
        ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        unverified(&fixture);
        let created = objective(&fixture, vec![task("a", &[]), task("b", &[])]);
        let (a, b) = (task_id(&created, 0), task_id(&created, 1));
        wait_status(&fixture, &a, TaskState::Blocked);
        wait_status(&fixture, &b, TaskState::Blocked);
        let seen = |id: &TaskId| {
            let view = fixture.api.get_task(id).unwrap();
            view.executions.last().unwrap().execution_id().clone()
        };
        let (seen_a, seen_b) = (seen(&a), seen(&b));
        let client = CallContext::new(
            Origin::Mcp,
            Caller::Client {
                client_id: "chatgpt".to_owned(),
            },
        );

        let approved = fixture
            .api
            .approve_task_as(&client, &a, Some(&seen_a), None)
            .unwrap();
        assert_eq!(approved.task.status(), TaskState::Completed);
        assert_eq!(
            approved.task.decisions()[0].execution_id.as_ref(),
            Some(&seen_a),
            "the decision names the attempt it resolved"
        );
        let again = fixture
            .api
            .approve_task_as(&CallContext::DESKTOP, &a, Some(&seen_a), None)
            .unwrap();
        assert_eq!(again.task.status(), TaskState::Completed);
        assert_eq!(again.task.decisions().len(), 1, "the repeat adds nothing");
        assert_eq!(
            fixture
                .api
                .approve_task_as(&client, &a, None, None)
                .unwrap_err()
                .code(),
            "task.state_conflict",
            "without the attempt a repeat is not told from a mistake"
        );

        // `a` is not `b`'s attempt, and `b` is blocked on its own.
        let wrong_attempt = fixture
            .api
            .approve_task(&b, Some(&seen_a), None)
            .unwrap_err();
        assert_eq!(wrong_attempt.code(), "task.state_conflict");
        assert!(
            fixture
                .api
                .get_task(&b)
                .unwrap()
                .task
                .decisions()
                .is_empty()
        );

        fixture.api.retry_task(&b, Some(&seen_b), None).unwrap();
        let repeated = fixture.api.retry_task(&b, Some(&seen_b), None).unwrap();
        assert_eq!(
            repeated.task.decisions().len(),
            1,
            "one retry, however often it was asked"
        );
    }
}

const PLAN: &str = r#"{
  "title": "Login",
  "tasks": [
    {"key": "page", "title": "Add the page", "description": "A login form.", "priority": "high"},
    {"key": "tests", "title": "Test the page", "type": "test", "depends_on": ["page"]}
  ]
}"#;

/// What `create_objective` gets when a client passes the draft unchanged.
fn request_of(draft: ObjectiveDraft) -> CreateObjectiveRequest {
    CreateObjectiveRequest {
        project_id: draft.project_id,
        title: draft.title,
        tasks: draft
            .tasks
            .into_iter()
            .map(|task| CreateTaskRequest {
                model: None,
                key: task.key,
                title: task.title,
                description: task.description,
                task_type: Some(task.task_type.as_str().to_owned()),
                priority: Some(task.priority.as_str().to_owned()),
                depends_on: task.depends_on,
                assigned_agent_id: task.assigned_agent_id,
                requirements: task.requirements,
                outputs: task.outputs,
                paths: task.paths,
                timeout_secs: task.timeout_secs,
                max_retries: None,
            })
            .collect(),
    }
}

#[test]
fn a_planned_draft_stores_nothing_until_create_objective_gets_it() {
    let fixture = Fixture::new();
    let project_id = project(&fixture).project_id().clone();
    fixture.planner.answer(Ok(PLAN));

    let draft = fixture
        .api
        .plan_objective(&project_id, "  Add a login page.\n")
        .unwrap();

    assert_eq!(fixture.planner.goals(), ["Add a login page."]);
    assert_eq!(draft.project_id, project_id);
    assert_eq!(draft.title, "Login");
    assert_eq!(draft.tasks.len(), 2);
    assert_eq!(draft.tasks[1].depends_on, ["page"]);
    assert!(fixture.objectives.list(&cid()).unwrap().is_empty());

    let created = fixture.api.create_objective(request_of(draft)).unwrap();

    assert_eq!(created.objective.title(), "Login");
    let statuses: Vec<_> = created
        .tasks
        .iter()
        .map(|view| view.task.status())
        .collect();
    assert_eq!(statuses, [TaskState::Ready, TaskState::Created]);
    assert_eq!(created.tasks[1].task.dependencies(), [task_id(&created, 0)]);
    assert_eq!(fixture.objectives.list(&cid()).unwrap().len(), 1);
}

#[test]
fn a_plan_that_fails_or_breaks_a_creation_rule_creates_nothing() {
    let fixture = Fixture::new();
    let project_id = project(&fixture).project_id().clone();
    let cycle = r#"{"title": "T", "tasks": [
        {"key": "a", "title": "A", "depends_on": ["b"]},
        {"key": "b", "title": "B", "depends_on": ["a"]}]}"#;
    let extra = format!("Here is the plan:\n{PLAN}");
    let cases = [
        (Err("planner.timed_out"), "planner.timed_out"),
        (Ok(extra.as_str()), "planner.invalid_plan"),
        (Ok(cycle), "task.dependency_cycle"),
    ];

    for (outcome, code) in cases {
        fixture.planner.answer(outcome);
        let error = fixture
            .api
            .plan_objective(&project_id, "Add a login page.")
            .unwrap_err();
        assert_eq!(error.code(), code);
    }
    let asked = fixture.planner.goals().len();
    let blank = fixture.api.plan_objective(&project_id, " \n ").unwrap_err();
    assert_eq!(blank.code(), "validation.invalid_objective");
    let unknown = fixture
        .api
        .plan_objective(&ProjectId::from_string("nope"), "Add a login page.")
        .unwrap_err();
    assert_eq!(unknown.code(), "project.not_found");

    assert_eq!(fixture.planner.goals().len(), asked, "never asked");
    assert!(fixture.objectives.list(&cid()).unwrap().is_empty());
}

#[test]
fn only_the_user_may_plan_and_the_shutdown_stops_the_planner() {
    let fixture = Fixture::new();
    let project_id = project(&fixture).project_id().clone();
    fixture.planner.answer(Ok(PLAN));
    let agent = fixture.agent_on(TURN_RUNTIME);
    let callers = [
        CallContext::new(
            crate::Origin::Mcp,
            crate::Caller::Agent {
                agent_id: agent.agent_id().clone(),
                session_id: cortex_domain::ids::SessionId::from_string("session"),
            },
        ),
        CallContext::hook(cortex_domain::hook::HookOrigin::new(vec!["h".to_owned()])),
    ];
    for caller in callers {
        let denied = fixture
            .api
            .plan_objective_as(&caller, &project_id, "Add a login page.")
            .unwrap_err();
        assert_eq!(denied.code(), "permission.denied");
    }
    assert!(fixture.planner.goals().is_empty());

    let shutdown = cid();
    fixture
        .api
        .advance_lifecycle(CorePhase::Draining, &shutdown)
        .unwrap();
    assert!(!fixture.planner.stopped());
    fixture
        .api
        .advance_lifecycle(CorePhase::Stopped, &shutdown)
        .unwrap();
    assert!(fixture.planner.stopped());
}

/// Write scopes and isolated workspaces (S11, ADR 0027).
mod isolation {
    use cortex_domain::workspace::{WORKSPACE_ISOLATION, Workspace};

    use super::*;
    use crate::context::{CallContext, Caller, Origin};

    const ISOLATING_RUNTIME: &str = "isolating-runtime";

    /// A Core with a persistent runtime that runs every turn in the project
    /// folder and a per-turn one that can run a turn elsewhere.
    fn fixture() -> Fixture {
        Fixture::with_runtimes(
            FakeRuntimeRegistry::with([RUNTIME])
                .with_runtime(FakeRuntime::with_turns(TURN_RUNTIME))
                .with_runtime(FakeRuntime::isolating(ISOLATING_RUNTIME)),
        )
    }

    fn writing(key: &str, paths: &[&str]) -> CreateTaskRequest {
        CreateTaskRequest {
            paths: paths.iter().map(|path| (*path).to_owned()).collect(),
            ..task(key, &[])
        }
    }

    fn isolated(key: &str, paths: &[&str]) -> CreateTaskRequest {
        CreateTaskRequest {
            requirements: vec![WORKSPACE_ISOLATION.to_owned()],
            ..writing(key, paths)
        }
    }

    fn worktree_of(fixture: &Fixture, task_id: &TaskId) -> Workspace {
        Workspace {
            path: fixture.workspaces.path_of(task_id),
            branch: format!("cortex/{task_id}"),
            base: "base-commit".to_owned(),
        }
    }

    /// The fake session that holds the running attempt of `task_id`.
    fn session_running(
        fixture: &Fixture,
        runtime_id: &str,
        task_id: &TaskId,
    ) -> Arc<FakeRuntimeSession> {
        let view = fixture.api.get_task(task_id).unwrap();
        let agent_id = view.executions.last().unwrap().agent_id().clone();
        let sessions = fixture.runtimes.fake(runtime_id).sessions();
        let agents: Vec<AgentId> = fixture
            .agents
            .list(&cid())
            .unwrap()
            .into_iter()
            .filter(|agent| agent.runtime_id().as_str() == runtime_id)
            .map(|agent| agent.agent_id().clone())
            .collect();
        let index = agents.iter().position(|agent| *agent == agent_id).unwrap();
        sessions[index].clone()
    }

    #[test]
    fn an_isolated_task_runs_and_is_verified_in_its_worktree_and_only_a_person_integrates_it() {
        let fixture = fixture();
        let agent = ready_agent(&fixture, ISOLATING_RUNTIME, FakeTurns::Hold);
        let created = objective(&fixture, vec![isolated("a", &["src"])]);
        let a = task_id(&created, 0);
        let session = session_of(&fixture, ISOLATING_RUNTIME, 0);
        wait_status(&fixture, &a, TaskState::Running);
        wait_sent(&session, 1);
        let worktree = worktree_of(&fixture, &a);

        assert_eq!(
            session.dirs(),
            [Some(worktree.path.clone())],
            "the turn ran in the worktree"
        );
        let running = fixture.api.get_task(&a).unwrap();
        assert_eq!(
            running.executions[0].workspace(),
            Some(&worktree),
            "recorded as its owner"
        );
        session.complete_turn("done");
        let completed = wait_status(&fixture, &a, TaskState::Completed);
        let verified_in: Vec<_> = fixture
            .processes
            .launches()
            .into_iter()
            .map(|spec| spec.working_dir)
            .collect();
        assert_eq!(
            verified_in,
            std::slice::from_ref(&worktree.path),
            "the verification checked the worktree"
        );
        assert_eq!(
            completed.task.integration(),
            None,
            "it waits in the worktree"
        );
        assert!(fixture.workspaces.integrated().is_empty());

        let as_agent = CallContext::new(
            Origin::Mcp,
            Caller::Agent {
                agent_id: agent.agent_id().clone(),
                session_id: cortex_domain::ids::SessionId::from_string("s"),
            },
        );
        let refused = fixture
            .api
            .integrate_task_as(&as_agent, &a, None)
            .unwrap_err();
        assert_eq!(
            refused.code(),
            "permission.denied",
            "an agent never integrates its own work"
        );
        assert!(fixture.workspaces.integrated().is_empty());

        let integrated = fixture.api.integrate_task(&a, Some("reviewed")).unwrap();

        let integration = integrated.task.integration().expect("recorded");
        assert_eq!(integration.commit, format!("commit-of-{a}"));
        assert_eq!(
            integration.execution_id,
            *completed.executions[0].execution_id()
        );
        assert_eq!(integration.note.as_deref(), Some("reviewed"));
        assert_eq!(
            fixture.workspaces.integrated(),
            [(fixture.root.clone(), a.clone())]
        );
        assert_eq!(
            fixture.workspaces.removed(),
            std::slice::from_ref(&a),
            "the clean worktree is removed"
        );
        assert_eq!(
            fixture.api.integrate_task(&a, None).unwrap_err().code(),
            "task.state_conflict",
            "once"
        );
        assert!(
            fixture
                .bus
                .published()
                .iter()
                .any(|event| event.event_type == "task.integrated")
        );
    }

    #[test]
    fn an_isolated_task_never_goes_to_a_runtime_that_cannot_run_a_turn_elsewhere() {
        let fixture = fixture();
        ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);

        let created = objective(&fixture, vec![isolated("a", &[])]);

        let view = wait_for(&fixture, &task_id(&created, 0), |view| {
            view.waiting.is_some()
        });
        assert_eq!(view.task.status(), TaskState::Ready);
        let waiting = view.waiting.unwrap();
        assert_eq!(waiting.code, "waiting.no_eligible_agent");
        assert!(
            waiting.message.contains("workspace_isolation"),
            "{}",
            waiting.message
        );
        assert!(
            fixture.workspaces.prepared().is_empty(),
            "no worktree for nothing"
        );
        assert!(session_of(&fixture, TURN_RUNTIME, 0).inputs().is_empty());
    }

    #[test]
    fn a_task_writing_paths_a_running_task_holds_waits_and_starts_when_the_lease_ends() {
        let fixture = fixture();
        ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
        ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
        let first = objective(&fixture, vec![writing("a", &["src"])]);
        let a = task_id(&first, 0);
        wait_status(&fixture, &a, TaskState::Running);

        let second = objective(
            &fixture,
            vec![writing("b", &["src/lib.rs"]), writing("c", &["docs"])],
        );
        let (b, c) = (task_id(&second, 0), task_id(&second, 1));
        wait_status(&fixture, &c, TaskState::Running);
        let waiting = wait_for(&fixture, &b, |view| view.waiting.is_some())
            .waiting
            .unwrap();

        assert_eq!(waiting.code, "waiting.paths_leased");
        assert!(waiting.message.contains(a.as_str()), "{}", waiting.message);
        assert_eq!(
            fixture.api.get_task(&b).unwrap().task.status(),
            TaskState::Ready
        );
        let session = session_running(&fixture, TURN_RUNTIME, &a);
        wait_sent(&session, 1);
        session.complete_turn("done");
        wait_status(&fixture, &a, TaskState::Completed);
        wait_status(&fixture, &b, TaskState::Running);
    }

    #[test]
    fn concurrent_rounds_never_run_two_tasks_whose_paths_overlap() {
        const ROUNDS: usize = 8;
        let fixture = Fixture::with_parallel_limits(ParallelLimits::tasks(4));
        for _ in 0..4 {
            ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
        }
        fixture.api.dispatcher.pause();
        let created = objective(
            &fixture,
            vec![
                writing("a", &["src"]),
                writing("b", &["SRC/lib.rs"]),
                writing("c", &["src/deep/x.rs"]),
                writing("d", &["docs"]),
            ],
        );
        let ids: Vec<TaskId> = (0..4).map(|index| task_id(&created, index)).collect();

        concurrent_rounds(&fixture, ROUNDS);

        let running: Vec<&TaskId> = ids
            .iter()
            .filter(|id| fixture.api.get_task(id).unwrap().task.status() == TaskState::Running)
            .collect();
        assert_eq!(
            running.len(),
            2,
            "one writer of src, and the docs: {running:?}"
        );
        assert!(running.contains(&&ids[3]));
        fixture.api.dispatcher.resume();
    }

    #[test]
    fn an_interrupted_attempt_releases_its_lease_and_its_retry_reuses_the_worktree() {
        let fixture = fixture();
        ready_agent(&fixture, ISOLATING_RUNTIME, FakeTurns::Hold);
        let plain_agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
        let first = objective(&fixture, vec![isolated("a", &["src"])]);
        let a = task_id(&first, 0);
        let isolating = session_of(&fixture, ISOLATING_RUNTIME, 0);
        wait_status(&fixture, &a, TaskState::Running);
        wait_sent(&isolating, 1);

        // The turn's process dies: the attempt ends, and so does its lease.
        isolating.exit_by_itself(9);
        wait_status(&fixture, &a, TaskState::Ready);
        let second = objective(
            &fixture,
            vec![CreateTaskRequest {
                assigned_agent_id: Some(plain_agent.agent_id().clone()),
                ..writing("b", &["src/x.rs"])
            }],
        );
        let b = task_id(&second, 0);
        let plain = session_of(&fixture, TURN_RUNTIME, 0);
        wait_status(&fixture, &b, TaskState::Running);
        wait_sent(&plain, 1);
        plain.complete_turn("done");
        wait_status(&fixture, &b, TaskState::Completed);
        skip_backoff(&fixture);
        wait_sent(&isolating, 2);

        let worktree = worktree_of(&fixture, &a);
        assert_eq!(
            isolating.dirs(),
            [Some(worktree.path.clone()), Some(worktree.path.clone())],
            "the retry runs where the first attempt left its work"
        );
        assert_eq!(
            fixture.workspaces.prepared(),
            [(a.clone(), None), (a.clone(), Some(worktree))],
            "the second preparation knows the first one's worktree"
        );
    }

    #[test]
    fn a_workspace_that_cannot_be_prepared_blocks_the_task_before_anything_is_sent() {
        let fixture = fixture();
        let agent = ready_agent(&fixture, ISOLATING_RUNTIME, FakeTurns::Complete);
        fixture.workspaces.fail_prepare(Some("workspace.unowned"));

        let created = objective(&fixture, vec![isolated("a", &[])]);
        let a = task_id(&created, 0);
        let blocked = wait_status(&fixture, &a, TaskState::Blocked);

        assert_eq!(
            blocked.task.cause().map(|cause| cause.code.as_str()),
            Some("workspace.unowned")
        );
        assert!(
            session_of(&fixture, ISOLATING_RUNTIME, 0)
                .inputs()
                .is_empty()
        );
        wait_agent(&fixture, &agent, AgentState::Ready);
        assert_eq!(blocked.executions[0].workspace(), None, "nothing to own");

        fixture.workspaces.fail_prepare(None);
        fixture.api.retry_task(&a, None, None).unwrap();
        wait_status(&fixture, &a, TaskState::Completed);
    }

    #[test]
    fn a_dependent_checks_the_artifacts_of_an_isolated_task_in_its_worktree() {
        let fixture = fixture();
        fixture.sealer.add_file("out/a.txt", 5, "sha-a");
        ready_agent(&fixture, ISOLATING_RUNTIME, FakeTurns::Complete);
        let plain_agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Hold);
        let created = objective(
            &fixture,
            vec![
                CreateTaskRequest {
                    outputs: vec!["out/a.txt".to_owned()],
                    ..isolated("a", &[])
                },
                CreateTaskRequest {
                    assigned_agent_id: Some(plain_agent.agent_id().clone()),
                    ..task("b", &["a"])
                },
            ],
        );
        let (a, b) = (task_id(&created, 0), task_id(&created, 1));
        wait_status(&fixture, &a, TaskState::Completed);
        let plain = session_of(&fixture, TURN_RUNTIME, 0);
        wait_status(&fixture, &b, TaskState::Running);
        wait_sent(&plain, 1);

        let worktree = worktree_of(&fixture, &a).path;
        assert_eq!(
            fixture.sealer.roots(),
            [Some(worktree.clone()), Some(worktree.clone())],
            "sealed and checked where the work is"
        );
        let input = plain.inputs()[0].clone();
        assert!(
            input.contains("not integrated into the project yet"),
            "{input}"
        );
        assert!(input.contains(&worktree.display().to_string()), "{input}");
    }
}

/// Makes the health checks of `runtime_id` fail with `unavailable` (or pass
/// with `None`), checks again after the Agents' last change, and waits for
/// the answer.
fn set_health(fixture: &Fixture, runtime_id: &str, unavailable: Option<&str>) {
    fixture
        .runtimes
        .fake(runtime_id)
        .set_unavailable(unavailable);
    fixture.clock.advance(1);
    fixture.api.refresh_runtime_health();
    let wanted = if unavailable.is_some() {
        HealthState::Unavailable
    } else {
        HealthState::Available
    };
    let deadline = Instant::now() + PATIENCE;
    while fixture.api.runtime_health.health(runtime_id).state != wanted {
        assert!(Instant::now() < deadline, "the check never answered");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_per_turn_runtime_whose_check_fails_after_its_agent_started_gets_no_task_until_it_passes() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, PER_TURN_RUNTIME, FakeTurns::Complete);
    set_health(
        &fixture,
        PER_TURN_RUNTIME,
        Some("per-turn.exe was not found in PATH"),
    );

    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    fixture.api.dispatcher.wake();
    fixture.api.dispatcher.wait_quiet();

    let view = fixture.api.get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert!(view.executions.is_empty(), "no turn of it can start");
    let waiting = view.waiting.unwrap();
    assert_eq!(waiting.code, "waiting.not_routable");
    let excluded: Vec<_> = waiting
        .excluded
        .iter()
        .map(|exclusion| (exclusion.agent_id.clone(), exclusion.code))
        .collect();
    assert_eq!(
        excluded,
        [(agent.agent_id().clone(), ExclusionCode::RuntimeUnavailable)],
        "the surfaces see which agent was excluded and why"
    );

    // The check that passes again wakes the dispatcher.
    set_health(&fixture, PER_TURN_RUNTIME, None);
    let done = wait_status(&fixture, &id, TaskState::Completed);
    assert_eq!(done.executions[0].agent_id(), agent.agent_id());
}

#[test]
fn an_agent_that_left_eligibility_between_the_decision_and_the_claim_is_not_reserved() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, PER_TURN_RUNTIME, FakeTurns::Complete);
    fixture.api.dispatcher.pause();
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    let orchestration = &fixture.api.dispatcher.orchestration;
    let objectives = orchestration.orchestrator.list(&cid()).unwrap();
    let agents = orchestration.agents.list(&cid()).unwrap();
    let decided = schedule(
        &objectives,
        &candidates(
            &agents,
            &orchestration.sessions,
            orchestration.runtimes.as_ref(),
            &orchestration.health,
            &orchestration.accounts,
            fixture.clock.now(),
            &cid(),
        ),
        orchestration.orchestrator.limits(),
        fixture.clock.now(),
        |task| routing_policy(&orchestration.behaviors.current(), task),
        &cid(),
    );
    let assignment = decided
        .into_iter()
        .find_map(|decided| match decided.decision {
            Decision::Dispatch(assignment) => Some(assignment),
            _ => None,
        })
        .expect("decided while the agent was eligible");
    assert_eq!(assignment.agent_id, *agent.agent_id());

    // Between the decision and the claim its runtime stops answering.
    set_health(
        &fixture,
        PER_TURN_RUNTIME,
        Some("per-turn.exe was not found in PATH"),
    );
    let task = objectives[0].tasks()[0].clone();
    assert!(matches!(
        orchestration.claim(&assignment, &task, &cid()),
        Err(Unclaimed::Lost)
    ));

    assert_eq!(
        agent_state(&fixture, &agent),
        AgentState::Ready,
        "nothing reserved"
    );
    assert!(fixture.sessions.is_idle(agent.agent_id()), "nothing bound");
    let view = fixture.api.get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert!(view.executions.is_empty(), "no attempt started");
    let skipped = fixture
        .log
        .records()
        .into_iter()
        .find(|record| record.event == "orchestrator.dispatch_skipped")
        .expect("the refused claim is logged");
    let fields = format!("{:?}", skipped.fields);
    assert!(
        fields.contains("routing.candidate_stale")
            && fields.contains("routing.runtime_unavailable"),
        "{fields}"
    );

    // Once the runtime answers again, a new round decides again.
    set_health(&fixture, PER_TURN_RUNTIME, None);
    fixture.api.dispatcher.resume();
    let done = wait_status(&fixture, &id, TaskState::Completed);
    assert_eq!(done.executions.len(), 1);
    let routing = done.executions[0].routing().unwrap();
    assert_eq!(
        routing
            .route
            .selected
            .as_ref()
            .map(|choice| &choice.agent_id),
        Some(agent.agent_id())
    );
    assert_eq!(
        routing.route.selected_by,
        Some(cortex_domain::routing::SelectionCode::OnlyEligible)
    );
}

#[test]
fn a_pause_between_the_decision_and_the_claim_reserves_nothing_and_the_resume_decides_again() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, PER_TURN_RUNTIME, FakeTurns::Complete);
    let slots = fixture.slots.in_use();
    fixture.api.dispatcher.pause();
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);
    let orchestration = &fixture.api.dispatcher.orchestration;
    let objectives = orchestration.orchestrator.list(&cid()).unwrap();
    let agents = orchestration.agents.list(&cid()).unwrap();
    let decided = schedule(
        &objectives,
        &candidates(
            &agents,
            &orchestration.sessions,
            orchestration.runtimes.as_ref(),
            &orchestration.health,
            &orchestration.accounts,
            fixture.clock.now(),
            &cid(),
        ),
        orchestration.orchestrator.limits(),
        fixture.clock.now(),
        |task| routing_policy(&orchestration.behaviors.current(), task),
        &cid(),
    );
    let assignment = decided
        .into_iter()
        .find_map(|decided| match decided.decision {
            Decision::Dispatch(assignment) => Some(assignment),
            _ => None,
        })
        .expect("decided before the pause");

    // A person pauses the Objective between the decision and the claim.
    fixture
        .api
        .pause_objective(
            created.objective.objective_id(),
            cortex_domain::flow::PausePolicy::Drain,
            None,
        )
        .unwrap();
    let task = objectives[0].tasks()[0].clone();
    assert!(matches!(
        orchestration.claim(&assignment, &task, &cid()),
        Err(Unclaimed::Lost)
    ));

    assert_eq!(
        agent_state(&fixture, &agent),
        AgentState::Ready,
        "the Agent taken for the claim is given back"
    );
    assert!(fixture.sessions.is_idle(agent.agent_id()), "nothing bound");
    let view = fixture.api.get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert!(view.executions.is_empty(), "no attempt started");
    assert_eq!(view.waiting.unwrap().code, "waiting.objective_paused");
    assert_eq!(fixture.slots.in_use(), slots, "no process slot was taken");

    fixture.api.dispatcher.resume();
    fixture
        .api
        .resume_objective(created.objective.objective_id(), None)
        .unwrap();
    let done = wait_status(&fixture, &id, TaskState::Completed);
    assert_eq!(
        done.executions.len(),
        1,
        "one attempt, from the second decision"
    );
}

// --- Pause and the Orchestrator role (ADR 0035) -----------------------------

#[test]
fn a_paused_agent_is_given_no_task_until_it_is_resumed() {
    let fixture = Fixture::new();
    let agent = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    fixture.api.pause_agent(agent.agent_id()).unwrap();
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);

    let view = fixture.api.get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert_eq!(
        view.waiting.expect("it says why it waits").code,
        "waiting.no_available_agent",
        "the paused agent is not free"
    );
    assert!(session_of(&fixture, TURN_RUNTIME, 0).inputs().is_empty());
    assert_eq!(agent_state(&fixture, &agent), AgentState::Paused);

    fixture.api.resume_agent(agent.agent_id()).unwrap();

    wait_status(&fixture, &id, TaskState::Completed);
    assert_eq!(session_of(&fixture, TURN_RUNTIME, 0).inputs().len(), 1);
    assert_eq!(agent_state(&fixture, &agent), AgentState::Ready);
}

#[test]
fn an_orchestrator_is_never_given_a_task_even_when_it_is_the_only_agent_that_could_run_one() {
    let fixture = Fixture::orchestrating(true);
    let conductor = fixture.orchestrator();
    fixture.api.start_agent(conductor.agent_id()).unwrap();
    let conducting = fixture.runtimes.fake(crate::fixture::ORCHESTRATOR_RUNTIME);
    let created = objective(&fixture, vec![task("a", &[])]);
    let id = task_id(&created, 0);

    // Its runtime reports the end of a turn and it is READY and idle: it would
    // be chosen if its role did not say it only coordinates.
    let view = fixture.api.get_task(&id).unwrap();
    assert_eq!(view.task.status(), TaskState::Ready);
    assert_eq!(view.waiting.unwrap().code, "waiting.no_eligible_agent");
    assert!(conducting.sessions()[0].inputs().is_empty());
    assert_eq!(agent_state(&fixture, &conductor), AgentState::Ready);

    // A Worker that appears takes the Task; the Orchestrator still gets nothing.
    let worker = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    wait_status(&fixture, &id, TaskState::Completed);
    assert_eq!(session_of(&fixture, TURN_RUNTIME, 0).inputs().len(), 1);
    assert!(conducting.sessions()[0].inputs().is_empty());
    assert_eq!(agent_state(&fixture, &worker), AgentState::Ready);
}

#[test]
fn a_task_cannot_be_assigned_to_an_orchestrator() {
    let fixture = Fixture::orchestrating(true);
    let conductor = fixture.orchestrator();
    let mut assigned = task("a", &[]);
    assigned.assigned_agent_id = Some(conductor.agent_id().clone());

    let refused = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: project(&fixture).project_id().clone(),
            title: "x".to_owned(),
            tasks: vec![assigned],
        })
        .unwrap_err();

    assert_eq!(refused.code(), "task.agent_not_eligible");
    assert!(
        refused.message().contains("orchestrator role"),
        "{}",
        refused.message()
    );
    assert!(fixture.api.list_objectives().unwrap().is_empty());
}
