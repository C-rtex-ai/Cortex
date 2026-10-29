use std::sync::Arc;

use super::*;
use crate::ids::{ConversationId, ExecutionId, ProcessId, ProjectId, SessionId};
use crate::orchestrator::Orchestrator;
use crate::ports::{ClockPort, IdPort, ObjectiveRepository};
use crate::routing::SelectionCode;
use crate::task::{
    AttemptEnd, AttemptOutcome, AttemptStart, FailureClass, ObjectiveDraft, ResultText,
    RetryPolicy, TaskDraft, TaskPriority, TaskType,
};
use crate::testing::{FakeClock, InMemoryObjectiveRepository, RecordingEventBus, SequentialIds};
use crate::verification::{
    Approver, OutputTail, SpecSnapshot, VerificationOutcome, VerificationStatus,
};

const MINUTE: i64 = 60_000;

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("corr"))
}

/// Objectives made and moved by the real Orchestrator, so the scheduler
/// reads what it records.
struct Graph {
    orchestrator: Orchestrator,
    repository: Arc<InMemoryObjectiveRepository>,
    clock: Arc<FakeClock>,
    executions: SequentialIds,
}

impl Graph {
    fn new() -> Self {
        Self::within(ParallelLimits::UNLIMITED)
    }

    /// One whose Orchestrator starts no attempt past `limits`.
    fn within(limits: ParallelLimits) -> Self {
        let repository = Arc::new(InMemoryObjectiveRepository::new());
        let clock = Arc::new(FakeClock::new(1_000));
        Self {
            orchestrator: Orchestrator::new(
                repository.clone(),
                Arc::new(RecordingEventBus::new()),
                clock.clone(),
                Arc::new(SequentialIds::new("id")),
            )
            .with_limits(limits),
            repository,
            clock,
            executions: SequentialIds::new("exec"),
        }
    }

    fn create(&self, tasks: Vec<TaskDraft>) -> Objective {
        self.create_in("project-1", tasks)
    }

    fn create_in(&self, project: &str, tasks: Vec<TaskDraft>) -> Objective {
        self.orchestrator
            .create(
                ObjectiveDraft {
                    project_id: ProjectId::from_string(project),
                    title: "Objective".to_owned(),
                    tasks,
                    origin: None,
                },
                &ConversationId::from_string("conversation-1"),
                &cid(),
            )
            .unwrap()
    }

    fn objectives(&self) -> Vec<Objective> {
        self.orchestrator.list(&cid()).unwrap()
    }

    /// The decisions now, with the default routing policy.
    fn schedule(&self, agents: &[Candidate], max_parallel: usize) -> Vec<TaskDecision> {
        self.schedule_within(agents, &ParallelLimits::tasks(max_parallel))
    }

    fn schedule_within(&self, agents: &[Candidate], limits: &ParallelLimits) -> Vec<TaskDecision> {
        schedule(
            &self.objectives(),
            agents,
            limits,
            self.clock.now(),
            |_| RoutingPolicy::default(),
            &cid(),
        )
    }

    fn start(&self, task_id: &TaskId, agent: &str) -> ExecutionId {
        self.start_on(task_id, agent, "claude-code")
            .expect("the task is due")
    }

    /// The attempt on `runtime`, if the Orchestrator lets it start.
    fn start_on(&self, task_id: &TaskId, agent: &str, runtime: &str) -> Option<ExecutionId> {
        let execution_id = ExecutionId::from_string(self.executions.new_id());
        self.orchestrator
            .start_attempt(
                task_id,
                AttemptStart {
                    execution_id: execution_id.clone(),
                    agent_id: AgentId::from_string(agent),
                    runtime_id: RuntimeId::try_from(runtime.to_owned()).unwrap(),
                    session_id: SessionId::from_string("session-1"),
                    process_refs: vec![ProcessId::from_string("process-1")],
                    routing: None,
                },
                &cid(),
            )
            .unwrap()
            .map(|_| execution_id)
    }

    /// The turn ended with a result; the verification is `RUNNING`.
    fn verify(&self, execution_id: &ExecutionId) {
        let spec = SpecSnapshot {
            command: vec!["npm".to_owned(), "test".to_owned()],
            expected_exit_code: 0,
            timeout_secs: 600,
            env_allow: Vec::new(),
            fingerprint: "sha256:spec".to_owned(),
        };
        assert!(
            self.orchestrator
                .begin_verification(execution_id, spec, result("done"), &cid())
                .unwrap()
        );
        assert!(
            self.orchestrator
                .mark_verification_running(execution_id, &cid())
                .unwrap()
        );
    }

    /// The turn ended and its verification passed: `COMPLETED`.
    fn complete(&self, execution_id: &ExecutionId) {
        self.verify(execution_id);
        self.pass(execution_id);
    }

    /// The running verification passed.
    fn pass(&self, execution_id: &ExecutionId) {
        let passed = VerificationOutcome {
            status: VerificationStatus::Passed,
            exit_code: Some(0),
            duration_ms: Some(1_200),
            process_id: Some(ProcessId::from_string("verify-1")),
            stdout: Some(OutputTail {
                text: "ok".to_owned(),
                truncated: false,
                total_bytes: 2,
            }),
            stderr: None,
            cause: None,
        };
        self.orchestrator
            .finish_verification(execution_id, passed, &cid())
            .unwrap()
            .expect("the attempt was running");
    }

    fn fail(&self, execution_id: &ExecutionId) -> Option<Objective> {
        self.orchestrator
            .finish_attempt(
                execution_id,
                AttemptEnd {
                    outcome: AttemptOutcome::Failed,
                    cause: Some(Cause::new("runtime.turn_failed", "the runtime said no")),
                    failure_class: Some(FailureClass::Fatal),
                    result: None,
                },
                &cid(),
            )
            .unwrap()
    }
}

fn draft(key: &str, depends_on: &[&str]) -> TaskDraft {
    TaskDraft {
        key: key.to_owned(),
        title: format!("Task {key}"),
        description: String::new(),
        task_type: TaskType::default(),
        priority: TaskPriority::default(),
        depends_on: depends_on.iter().map(|d| (*d).to_owned()).collect(),
        assigned_agent_id: None,
        requirements: Vec::new(),
        outputs: Vec::new(),
        paths: Vec::new(),
        timeout_secs: None,
        model: None,
        retry_policy: RetryPolicy::default(),
    }
}

fn prioritized(key: &str, priority: TaskPriority) -> TaskDraft {
    TaskDraft {
        priority,
        ..draft(key, &[])
    }
}

fn result(text: &str) -> ResultText {
    ResultText {
        text: Some(text.to_owned()),
        truncated: false,
    }
}

fn candidate(agent: &str, state: AgentState, idle: bool) -> Candidate {
    Candidate {
        agent_id: AgentId::from_string(agent),
        project_id: crate::ids::ProjectId::from_string("project-1"),
        runtime_id: RuntimeId::try_from("claude-code".to_owned()).unwrap(),
        state,
        capabilities: vec!["interrupt", "turn_completion", "context_handoff"],
        idle,
        runtime_registered: true,
        runtime_unavailable: None,
    }
}

fn free(agents: &[&str]) -> Vec<Candidate> {
    agents
        .iter()
        .map(|agent| candidate(agent, AgentState::Ready, true))
        .collect()
}

fn id(objective: &Objective, index: usize) -> TaskId {
    objective.tasks()[index].task_id().clone()
}

/// The decision about `task_id`.
fn decision<'a>(decided: &'a [TaskDecision], task_id: &TaskId) -> &'a Decision {
    &decided
        .iter()
        .find(|decided| decided.task_id == *task_id)
        .expect("every task is decided")
        .decision
}

fn waiting<'a>(decided: &'a [TaskDecision], task_id: &TaskId) -> &'a WaitReason {
    match decision(decided, task_id) {
        Decision::Wait(reason) => reason,
        other => panic!("{task_id} does not wait: {other:?}"),
    }
}

/// The Tasks to start and their Agents, in dispatch order.
fn dispatched(decided: &[TaskDecision]) -> Vec<(TaskId, AgentId)> {
    decided
        .iter()
        .filter_map(|decided| match &decided.decision {
            Decision::Dispatch(assignment) => {
                Some((assignment.task_id.clone(), assignment.agent_id.clone()))
            }
            _ => None,
        })
        .collect()
}

fn on(task_id: &TaskId, agent: &str) -> (TaskId, AgentId) {
    (task_id.clone(), AgentId::from_string(agent))
}

#[test]
fn the_dispatch_rule_orders_by_priority_then_age_and_respects_the_parallel_limit() {
    let graph = Graph::new();
    let first = graph.create(vec![
        prioritized("low", TaskPriority::Low),
        draft("normal", &[]),
    ]);
    graph.clock.advance(10);
    let second = graph.create(vec![prioritized("high", TaskPriority::High)]);

    let decided = graph.schedule(&free(&["a1", "a2", "a3"]), 2);

    assert_eq!(
        dispatched(&decided),
        [on(&id(&second, 0), "a1"), on(&id(&first, 1), "a2")]
    );
    let Decision::Dispatch(assignment) = &decided[0].decision else {
        panic!("the first decision starts the high task: {decided:?}");
    };
    assert_eq!(
        assignment
            .route
            .selected
            .as_ref()
            .map(|choice| choice.agent_id.as_str()),
        Some("a1"),
        "the assignment carries the Router's decision"
    );
    assert_eq!(
        waiting(&decided, &id(&first, 0)),
        &WaitReason::ParallelLimit { limit: 2 },
        "the places the others take count, though nothing runs yet"
    );
    assert!(
        decided
            .iter()
            .all(|decided| decided.correlation_id == cid())
    );
}

#[test]
fn an_assigned_task_waits_for_its_agent_and_the_reason_says_why() {
    let graph = Graph::new();
    let mut assigned = draft("a", &[]);
    assigned.assigned_agent_id = Some(AgentId::from_string("a2"));
    let objective = graph.create(vec![assigned, draft("b", &["a"])]);
    let (a, b) = (id(&objective, 0), id(&objective, 1));

    let busy = [
        candidate("a1", AgentState::Ready, true),
        candidate("a2", AgentState::Busy, false),
    ];
    let decided = graph.schedule(&busy, 4);
    assert!(dispatched(&decided).is_empty());
    assert_eq!(
        waiting(&decided, &a),
        &WaitReason::AgentUnavailable {
            agent_id: AgentId::from_string("a2"),
            state: AgentState::Busy,
        }
    );
    assert_eq!(
        waiting(&decided, &b),
        &WaitReason::Dependencies { pending: 1 }
    );
    assert_eq!(
        waiting(&graph.schedule(&busy[..1], 4), &a),
        &WaitReason::AssignedAgentMissing {
            agent_id: AgentId::from_string("a2"),
        }
    );

    let decided = graph.schedule(&free(&["a2"]), 4);
    assert_eq!(dispatched(&decided), [on(&a, "a2")]);
}

#[test]
fn only_agents_of_the_project_with_turn_completion_and_the_requirements_are_eligible() {
    let graph = Graph::new();
    let mut needs_streaming = draft("a", &[]);
    needs_streaming.requirements = vec!["streaming".to_owned()];
    let objective = graph.create(vec![needs_streaming]);
    let task = id(&objective, 0);
    let mut terminal = candidate("terminal", AgentState::Ready, true);
    terminal.project_id = ProjectId::from_string("project-2");
    let mut elsewhere = candidate("elsewhere", AgentState::Ready, true);
    elsewhere.project_id = ProjectId::from_string("project-2");
    let mut no_turns = candidate("no-turns", AgentState::Ready, true);
    no_turns.capabilities = vec!["streaming"];
    let without_streaming = candidate("plain", AgentState::Ready, true);
    let ineligible = [terminal, elsewhere, no_turns, without_streaming];

    let decided = graph.schedule(&ineligible, 4);
    assert!(dispatched(&decided).is_empty());
    assert_eq!(waiting(&decided, &task), &WaitReason::NoEligibleAgent);

    let mut able = candidate("able", AgentState::Stopped, false);
    able.capabilities = vec!["streaming", "turn_completion"];
    assert_eq!(
        waiting(&graph.schedule(std::slice::from_ref(&able), 4), &task),
        &WaitReason::NoAvailableAgent
    );
    able.state = AgentState::Ready;
    able.idle = true;
    assert_eq!(dispatched(&graph.schedule(&[able], 4)).len(), 1);
}

#[test]
fn the_preferred_runtime_goes_first_and_never_excludes_another_candidate() {
    let graph = Graph::new();
    let mut test = draft("test", &[]);
    test.task_type = TaskType::Test;
    graph.create(vec![test]);
    let objectives = graph.objectives();
    let mut on_codex = candidate("a2", AgentState::Ready, true);
    on_codex.runtime_id = RuntimeId::try_from("codex".to_owned()).unwrap();
    let agents = [candidate("a1", AgentState::Ready, true), on_codex];
    let now = graph.clock.now();
    let codex = RuntimeId::try_from("codex".to_owned()).unwrap();
    let opencode = RuntimeId::try_from("opencode".to_owned()).unwrap();
    let preferring = |runtime: Option<RuntimeId>| RoutingPolicy {
        preferred_runtime: runtime,
        ..RoutingPolicy::default()
    };
    let first = |policy: &dyn Fn(&Task) -> RoutingPolicy| {
        dispatched(&schedule(
            &objectives,
            &agents,
            &ParallelLimits::tasks(4),
            now,
            policy,
            &cid(),
        ))[0]
            .1
            .clone()
    };

    let preferred =
        first(&|task| preferring((task.task_type() == TaskType::Test).then(|| codex.clone())));
    let unavailable = first(&|_| preferring(Some(opencode.clone())));
    let none = first(&|_| RoutingPolicy::default());

    assert_eq!(preferred.as_str(), "a2");
    assert_eq!(unavailable.as_str(), "a1", "a preference never excludes");
    assert_eq!(none.as_str(), "a1");
}

#[test]
fn a_fan_out_runs_in_parallel_and_the_fan_in_waits_for_every_branch() {
    let graph = Graph::new();
    let objective = graph.create(vec![
        draft("a", &[]),
        draft("b", &["a"]),
        draft("c", &["a"]),
        draft("d", &["b", "c"]),
    ]);
    let [a, b, c, d] = [0, 1, 2, 3].map(|index| id(&objective, index));
    let agents = free(&["a1", "a2"]);

    let decided = graph.schedule(&agents, 4);
    assert_eq!(dispatched(&decided), [on(&a, "a1")]);
    assert_eq!(
        waiting(&decided, &d),
        &WaitReason::Dependencies { pending: 2 }
    );

    let running = graph.start(&a, "a1");
    assert_eq!(
        decision(&graph.schedule(&agents, 4), &a),
        &Decision::Running
    );
    graph.verify(&running);
    assert_eq!(
        waiting(&graph.schedule(&agents, 4), &b),
        &WaitReason::Dependencies { pending: 1 },
        "a turn that ended is not a completion until its verification passes"
    );
    graph.pass(&running);

    let decided = graph.schedule(&agents, 4);
    assert_eq!(decision(&decided, &a), &Decision::Completed);
    assert_eq!(
        dispatched(&decided),
        [on(&b, "a2"), on(&c, "a1")],
        "the branches run at once, on two agents, the one that ran no attempt yet first"
    );
    let on_b = graph.start(&b, "a2");
    let on_c = graph.start(&c, "a1");
    graph.complete(&on_b);
    assert_eq!(
        waiting(&graph.schedule(&agents, 4), &d),
        &WaitReason::Dependencies { pending: 1 },
        "the fan-in waits for its last branch"
    );
    graph.complete(&on_c);
    assert_eq!(dispatched(&graph.schedule(&agents, 4)), [on(&d, "a1")]);
}

#[test]
fn an_old_task_passes_newer_higher_ones_once_its_credit_is_spent() {
    let graph = Graph::new();
    let low = graph.create(vec![prioritized("low", TaskPriority::Low)]);
    graph.clock.advance(9 * MINUTE);
    let early_high = graph.create(vec![prioritized("early", TaskPriority::High)]);
    graph.clock.advance(2 * MINUTE);
    let late_high = graph.create(vec![prioritized("late", TaskPriority::High)]);
    let normal = graph.create(vec![prioritized("normal", TaskPriority::Normal)]);
    let (low, early_high, late_high, normal) = (
        id(&low, 0),
        id(&early_high, 0),
        id(&late_high, 0),
        id(&normal, 0),
    );

    let four = free(&["a1", "a2", "a3", "a4"]);

    // Ready at 0, 9, 11 and 11 min, less a credit of 0, 10, 10 and 5 min:
    // -1 (early high), 0 (low), 1 (late high), 6 (normal).
    let all = dispatched(&graph.schedule(&four, 4));
    assert_eq!(
        all,
        [
            on(&early_high, "a1"),
            on(&low, "a2"),
            on(&late_high, "a3"),
            on(&normal, "a4"),
        ]
    );

    let decided = graph.schedule(&free(&["a1"]), 4);
    assert_eq!(dispatched(&decided), [on(&early_high, "a1")]);
    assert_eq!(
        waiting(&decided, &low),
        &WaitReason::NoAvailableAgent,
        "a task that loses the free agent says so, as the dispatcher decided"
    );

    graph.clock.advance(60 * MINUTE);
    assert_eq!(
        dispatched(&graph.schedule(&four, 4)),
        all,
        "the order reads stored instants only: time passing never reorders it"
    );
}

#[test]
fn a_retried_task_queues_from_the_end_of_its_backoff() {
    let graph = Graph::new();
    let mut retried = draft("retried", &[]);
    retried.retry_policy = RetryPolicy {
        max_retries: 1,
        ..RetryPolicy::default()
    };
    let first = graph.create(vec![retried]);
    let retried = id(&first, 0);
    let running = graph.start(&retried, "a1");
    graph.clock.advance(MINUTE);
    let second = graph.create(vec![draft("waiting", &[])]);
    graph
        .orchestrator
        .finish_attempt(
            &running,
            AttemptEnd {
                outcome: AttemptOutcome::Failed,
                cause: Some(Cause::new("runtime.turn_failed", "try again")),
                failure_class: Some(FailureClass::Retryable),
                result: None,
            },
            &cid(),
        )
        .unwrap()
        .unwrap();

    let Some(until) = graph.objectives()[0].tasks()[0].not_before() else {
        panic!("a retry waits for its backoff");
    };
    assert_eq!(
        waiting(&graph.schedule(&free(&["a1"]), 4), &retried),
        &WaitReason::Backoff { until }
    );
    graph.clock.set(until.as_unix_millis());
    assert_eq!(
        dispatched(&graph.schedule(&free(&["a1"]), 4)),
        [on(&id(&second, 0), "a1")],
        "the task that waited since before the retry goes first"
    );
}

#[test]
fn ties_break_by_creation_then_id_and_the_same_facts_give_the_same_decisions() {
    let graph = Graph::new();
    let together = graph.create(vec![draft("x", &[]), draft("y", &[]), draft("z", &[])]);
    let mut ids: Vec<TaskId> = (0..3).map(|index| id(&together, index)).collect();
    ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    let agents = free(&["a1", "a2", "a3"]);

    let decided = graph.schedule(&agents, 4);
    assert_eq!(
        dispatched(&decided)
            .into_iter()
            .map(|(task_id, _)| task_id)
            .collect::<Vec<_>>(),
        ids,
        "same priority, same instant: the id decides"
    );
    assert_eq!(graph.schedule(&agents, 4), decided, "the same facts again");

    graph.create(vec![draft("w", &[]), draft("v", &["w"])]);
    let mut objectives = graph.objectives();
    let read = |objectives: &[Objective]| {
        schedule(
            objectives,
            &agents,
            &ParallelLimits::tasks(4),
            graph.clock.now(),
            |_| RoutingPolicy::default(),
            &cid(),
        )
    };
    let forward = read(&objectives);
    objectives.reverse();
    let backward = read(&objectives);
    assert_eq!(dispatched(&forward), dispatched(&backward));
    for decided in &forward {
        assert_eq!(
            decision(&backward, &decided.task_id),
            &decided.decision,
            "the order the objectives are read in changes nothing"
        );
    }
}

#[test]
fn a_repeated_fact_changes_no_decision() {
    let graph = Graph::new();
    let objective = graph.create(vec![draft("a", &[]), draft("b", &["a"])]);
    let a = id(&objective, 0);
    let running = graph.start(&a, "a1");
    graph.fail(&running).expect("the first end is recorded");
    let once = graph.schedule(&free(&["a1"]), 4);

    assert_eq!(graph.fail(&running), None, "a late fact is ignored");
    assert_eq!(graph.schedule(&free(&["a1"]), 4), once);
    assert!(
        graph
            .orchestrator
            .start_attempt(
                &a,
                AttemptStart {
                    execution_id: ExecutionId::from_string("exec-again"),
                    agent_id: AgentId::from_string("a1"),
                    runtime_id: RuntimeId::try_from("claude-code".to_owned()).unwrap(),
                    session_id: SessionId::from_string("session-1"),
                    process_refs: Vec::new(),
                    routing: None,
                },
                &cid(),
            )
            .unwrap()
            .is_none(),
        "a dispatch repeated after the end starts nothing"
    );
}

#[test]
fn a_failed_or_cancelled_dependency_ends_its_dependents_and_a_blocked_one_holds_them() {
    let graph = Graph::new();
    let objective = graph.create(vec![
        draft("fails", &[]),
        draft("after-failure", &["fails"]),
        draft("cancelled", &[]),
        draft("after-cancel", &["cancelled"]),
        draft("blocks", &[]),
        draft("after-block", &["blocks"]),
    ]);
    let [
        fails,
        after_failure,
        cancelled,
        after_cancel,
        blocks,
        after_block,
    ] = [0, 1, 2, 3, 4, 5].map(|index| id(&objective, index));
    let failing = graph.start(&fails, "a1");
    graph.fail(&failing);
    graph
        .orchestrator
        .cancel_task(&cancelled, "not needed", None, &cid())
        .unwrap();
    let blocking = graph.start(&blocks, "a2");
    graph
        .orchestrator
        .complete_without_verification(&blocking, result("trust me"), &cid())
        .unwrap()
        .unwrap();

    let decided = graph.schedule(&free(&["a1", "a2"]), 4);

    assert!(dispatched(&decided).is_empty(), "{decided:?}");
    let ended = |task_id: &TaskId| match decision(&decided, task_id) {
        Decision::Ended { cause } => cause.code.clone(),
        other => panic!("{task_id} has not ended: {other:?}"),
    };
    assert_eq!(ended(&fails), "runtime.turn_failed");
    assert_eq!(ended(&after_failure), "task.dependency_failed");
    assert_eq!(ended(&cancelled), "task.cancelled");
    assert_eq!(ended(&after_cancel), "task.dependency_cancelled");
    assert_eq!(waiting(&decided, &blocks).code(), "waiting.blocked");
    let held = waiting(&decided, &after_block);
    assert_eq!(
        held,
        &WaitReason::DependencyBlocked {
            task_id: blocks.clone(),
            title: "Task blocks".to_owned(),
        },
        "no cascade: the dependent waits for a person (ADR 0020)"
    );
    assert!(
        held.message().contains("\"Task blocks\""),
        "{}",
        held.message()
    );

    graph
        .orchestrator
        .approve_task(
            &blocks,
            None,
            &Approver {
                origin: "desktop".to_owned(),
                caller: "user".to_owned(),
            },
            None,
            &cid(),
        )
        .unwrap();
    assert_eq!(
        dispatched(&graph.schedule(&free(&["a1"]), 4)),
        [on(&after_block, "a1")],
        "an approval is evidence: the dependent may run"
    );
}

#[test]
fn a_ready_task_whose_dependency_has_not_completed_never_starts() {
    let graph = Graph::new();
    let objective = graph.create(vec![draft("a", &[]), draft("b", &["a"])]);
    let (a, b) = (id(&objective, 0), id(&objective, 1));
    graph.start(&a, "a1");
    // A `READY` dependent the Orchestrator would never write: a file edited
    // by hand, or a bug elsewhere.
    let mut stored = serde_json::to_value(&graph.objectives()[0]).unwrap();
    stored["tasks"][1]["status"] = "READY".into();
    let doctored: Objective = serde_json::from_value(stored).unwrap();
    graph.repository.update(&doctored, &cid()).unwrap();

    let decided = graph.schedule(&free(&["a2"]), 4);
    assert!(dispatched(&decided).is_empty());
    assert_eq!(
        waiting(&decided, &b),
        &WaitReason::Dependencies { pending: 1 }
    );
    let refused = graph
        .orchestrator
        .start_attempt(
            &b,
            AttemptStart {
                execution_id: ExecutionId::from_string("exec-early"),
                agent_id: AgentId::from_string("a2"),
                runtime_id: RuntimeId::try_from("claude-code".to_owned()).unwrap(),
                session_id: SessionId::from_string("session-2"),
                process_refs: Vec::new(),
                routing: None,
            },
            &cid(),
        )
        .unwrap();
    assert!(refused.is_none(), "the Orchestrator refuses it too");
    assert_eq!(graph.objectives()[0], doctored, "nothing changed");
}

#[test]
fn a_task_pinned_to_an_agent_that_cannot_run_it_never_holds_up_the_others() {
    let graph = Graph::new();
    let mut pinned = draft("pinned", &[]);
    pinned.priority = TaskPriority::High;
    pinned.assigned_agent_id = Some(AgentId::from_string("terminal"));
    let objective = graph.create(vec![pinned, draft("free", &[])]);
    let mut terminal = candidate("terminal", AgentState::Ready, true);
    terminal.project_id = ProjectId::from_string("project-2");
    let agents = [terminal, candidate("worker", AgentState::Ready, true)];

    let decided = graph.schedule(&agents, 4);

    assert_eq!(
        waiting(&decided, &id(&objective, 0)),
        &WaitReason::AssignedAgentIneligible {
            agent_id: AgentId::from_string("terminal"),
        }
    );
    assert_eq!(dispatched(&decided), [on(&id(&objective, 1), "worker")]);
}

fn on_runtime(agent: &str, runtime: &str) -> Candidate {
    Candidate {
        runtime_id: RuntimeId::try_from(runtime.to_owned()).unwrap(),
        ..candidate(agent, AgentState::Ready, true)
    }
}

fn in_project(agent: &str, project: &str) -> Candidate {
    Candidate {
        project_id: ProjectId::from_string(project),
        ..candidate(agent, AgentState::Ready, true)
    }
}

#[test]
fn a_project_at_its_ceiling_waits_while_another_project_still_runs() {
    let graph = Graph::new();
    let first = graph.create(vec![draft("a", &[]), draft("b", &[])]);
    let other = graph.create_in("project-2", vec![draft("c", &[])]);
    let agents = [
        in_project("a1", "project-1"),
        in_project("a2", "project-1"),
        in_project("a3", "project-2"),
    ];
    let limits = ParallelLimits {
        per_project: Some(1),
        ..ParallelLimits::tasks(4)
    };

    let decided = graph.schedule_within(&agents, &limits);

    assert_eq!(
        dispatched(&decided),
        [on(&id(&first, 0), "a1"), on(&id(&other, 0), "a3")]
    );
    let reason = waiting(&decided, &id(&first, 1));
    assert_eq!(reason, &WaitReason::ProjectLimit { limit: 1 });
    assert_eq!(reason.code(), "waiting.project_limit");
    assert!(
        reason
            .message()
            .contains("orchestrator.max_parallel_tasks_per_project")
    );

    // A running Task holds the place of its project in the next round too.
    graph.start(&id(&first, 0), "a1");
    let decided = graph.schedule_within(&agents[1..], &limits);
    assert_eq!(
        waiting(&decided, &id(&first, 1)),
        &WaitReason::ProjectLimit { limit: 1 }
    );
}

#[test]
fn a_full_runtime_hands_the_task_to_another_runtime_then_says_which_one_is_full() {
    let graph = Graph::new();
    let objective = graph.create(vec![draft("a", &[]), draft("b", &[]), draft("c", &[])]);
    let (a, b, c) = (id(&objective, 0), id(&objective, 1), id(&objective, 2));
    graph.start(&a, "a1");
    let agents = [on_runtime("a2", "claude-code"), on_runtime("a3", "codex")];
    let limits = ParallelLimits {
        per_runtime: Some(1),
        ..ParallelLimits::tasks(4)
    };

    let decided = graph.schedule_within(&agents, &limits);

    assert_eq!(dispatched(&decided), [on(&b, "a3")], "codex has room");
    let Decision::Dispatch(assignment) = decision(&decided, &b) else {
        panic!("b starts");
    };
    let excluded = &assignment.route.excluded;
    assert_eq!(excluded.len(), 1);
    assert_eq!(excluded[0].agent_id.as_str(), "a2");
    assert_eq!(excluded[0].code, ExclusionCode::RuntimeAtLimit);
    assert_eq!(excluded[0].code.as_str(), "routing.runtime_at_limit");
    let reason = waiting(&decided, &c);
    assert_eq!(
        reason,
        &WaitReason::RuntimeLimit {
            runtime_id: RuntimeId::try_from("claude-code".to_owned()).unwrap(),
            limit: 1,
        },
        "claude-code is full, and b takes the place of codex in this round"
    );
    assert_eq!(reason.code(), "waiting.runtime_limit");

    // A Task assigned to an Agent of a full runtime waits for that runtime.
    let mut pinned = draft("pinned", &[]);
    pinned.assigned_agent_id = Some(AgentId::from_string("a2"));
    let pinned = id(&graph.create(vec![pinned]), 0);
    assert_eq!(
        waiting(&graph.schedule_within(&agents[..1], &limits), &pinned),
        &WaitReason::RuntimeLimit {
            runtime_id: RuntimeId::try_from("claude-code".to_owned()).unwrap(),
            limit: 1,
        }
    );
}

#[test]
fn the_orchestrator_starts_no_attempt_past_a_ceiling_whoever_asks() {
    let graph = Graph::within(ParallelLimits {
        tasks: 3,
        per_project: Some(2),
        per_runtime: Some(1),
    });
    let first = graph.create(vec![draft("a", &[]), draft("b", &[]), draft("c", &[])]);
    let other = graph.create_in("project-2", vec![draft("d", &[]), draft("e", &[])]);
    let (a, b, c) = (id(&first, 0), id(&first, 1), id(&first, 2));
    let (d, e) = (id(&other, 0), id(&other, 1));

    let on_a = graph.start_on(&a, "a1", "claude-code").expect("room");
    assert!(
        graph.start_on(&b, "a2", "claude-code").is_none(),
        "claude-code runs its one task"
    );
    assert!(graph.start_on(&b, "a2", "codex").is_some());
    assert!(
        graph.start_on(&c, "a3", "opencode").is_none(),
        "project-1 runs its two tasks"
    );
    assert!(graph.start_on(&d, "a4", "opencode").is_some());
    assert!(
        graph.start_on(&e, "a5", "gemini").is_none(),
        "three tasks run in all"
    );
    let objectives = graph.objectives();
    for task in [&c, &e] {
        let task = objectives.iter().find_map(|o| o.task(task)).unwrap();
        assert_eq!(
            task.status(),
            TaskState::Ready,
            "a refused start changes nothing"
        );
    }

    // An ended attempt gives its places back.
    graph.fail(&on_a);
    assert!(graph.start_on(&e, "a5", "claude-code").is_some());
}

#[test]
fn concurrent_starts_never_pass_a_ceiling_and_start_each_task_once() {
    const TASKS: usize = 8;
    let graph = Graph::within(ParallelLimits {
        tasks: 4,
        per_project: None,
        per_runtime: Some(2),
    });
    let objective = graph.create(
        (0..TASKS)
            .map(|index| draft(&format!("t{index}"), &[]))
            .collect(),
    );
    let barrier = std::sync::Barrier::new(TASKS * 2);
    // Every Task is asked for twice, over three runtimes of 2 places each,
    // and 4 places in all.
    let started: usize = std::thread::scope(|scope| {
        let attempts: Vec<_> = (0..TASKS * 2)
            .map(|attempt| {
                let (graph, barrier, objective) = (&graph, &barrier, &objective);
                scope.spawn(move || {
                    let task = id(objective, attempt % TASKS);
                    let runtime = ["claude-code", "codex", "opencode"][attempt % 3];
                    barrier.wait();
                    let started = graph
                        .orchestrator
                        .start_attempt(
                            &task,
                            AttemptStart {
                                execution_id: ExecutionId::from_string(format!("exec-{attempt}")),
                                agent_id: AgentId::from_string(format!("agent-{attempt}")),
                                runtime_id: RuntimeId::try_from(runtime.to_owned()).unwrap(),
                                session_id: SessionId::from_string(format!("session-{attempt}")),
                                process_refs: Vec::new(),
                                routing: None,
                            },
                            &cid(),
                        )
                        .unwrap();
                    usize::from(started.is_some())
                })
            })
            .collect();
        attempts.into_iter().map(|t| t.join().unwrap()).sum()
    });

    let stored = &graph.objectives()[0];
    let running: Vec<_> = stored
        .executions()
        .iter()
        .filter(|execution| execution.is_running())
        .collect();
    assert_eq!(started, 4, "the ceiling is reached, never passed");
    assert_eq!(running.len(), 4);
    for runtime in ["claude-code", "codex", "opencode"] {
        let on_it = running
            .iter()
            .filter(|execution| execution.runtime_id().as_str() == runtime)
            .count();
        assert!(on_it <= 2, "{runtime} runs {on_it}");
    }
    for index in 0..TASKS {
        assert!(
            stored.executions_of(&id(&objective, index)).len() <= 1,
            "a task starts once"
        );
    }
    assert_eq!(
        stored
            .tasks()
            .iter()
            .filter(|task| task.status() == TaskState::Running)
            .count(),
        4
    );
}

/// A Task that writes `paths` (ADR 0027).
fn writing(key: &str, paths: &[&str]) -> TaskDraft {
    TaskDraft {
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        ..draft(key, &[])
    }
}

#[test]
fn a_task_whose_paths_a_running_task_writes_waits_for_that_lease() {
    let graph = Graph::new();
    let holder = graph.create(vec![writing("holder", &["src"])]);
    graph.start(&id(&holder, 0), "a1");
    graph.clock.advance(10);
    let others = graph.create(vec![
        writing("overlapping", &["docs", "src/lib.rs"]),
        writing("disjoint", &["docs"]),
        draft("unscoped", &[]),
    ]);
    let elsewhere = graph.create_in("project-2", vec![writing("elsewhere", &["src"])]);
    let mut agents = free(&["a2", "a3", "a4"]);
    let mut other_project = candidate("b1", AgentState::Ready, true);
    other_project.project_id = ProjectId::from_string("project-2");
    agents.push(other_project);

    let decided = graph.schedule(&agents, 8);

    let reason = waiting(&decided, &id(&others, 0));
    assert_eq!(
        reason,
        &WaitReason::PathsLeased {
            task_id: id(&holder, 0),
            path: "src".to_owned(),
        }
    );
    assert_eq!(reason.code(), "waiting.paths_leased");
    assert!(reason.message().contains("\"src\""), "{}", reason.message());
    let started: Vec<TaskId> = dispatched(&decided)
        .into_iter()
        .map(|(task_id, _)| task_id)
        .collect();
    assert!(
        started.contains(&id(&others, 1)),
        "disjoint paths run at once"
    );
    assert!(
        started.contains(&id(&others, 2)),
        "a task without paths takes and meets no lease"
    );
    assert!(
        started.contains(&id(&elsewhere, 0)),
        "another project's paths are its own"
    );
    assert!(!started.contains(&id(&others, 0)));
}

#[test]
fn of_two_due_tasks_writing_the_same_file_only_the_first_starts_in_a_round() {
    let graph = Graph::new();
    let first = graph.create(vec![writing("first", &["src/a.rs"])]);
    graph.clock.advance(10);
    let second = graph.create(vec![writing("second", &["SRC"])]);

    let decided = graph.schedule(&free(&["a1", "a2"]), 8);

    assert_eq!(dispatched(&decided), [on(&id(&first, 0), "a1")]);
    assert_eq!(
        waiting(&decided, &id(&second, 0)),
        &WaitReason::PathsLeased {
            task_id: id(&first, 0),
            path: "src/a.rs".to_owned(),
        },
        "the lease the round just gave counts, whatever the case of the path"
    );
}

#[test]
fn every_end_of_the_holders_attempt_releases_its_lease() {
    type End = fn(&Graph, &ExecutionId, &TaskId);
    let ends: [(&str, End); 4] = [
        ("completed", |graph, execution, _| graph.complete(execution)),
        ("failed", |graph, execution, _| {
            graph.fail(execution);
        }),
        ("cancelled", |graph, _, task| {
            graph
                .orchestrator
                .cancel_task(task, "the user cancelled it", None, &cid())
                .unwrap();
        }),
        ("restarted", |graph, _, _| {
            graph.orchestrator.reconcile_after_restart(&cid()).unwrap();
        }),
    ];
    for (how, end) in ends {
        let graph = Graph::new();
        let holder = graph.create(vec![writing("holder", &["src"])]);
        let execution = graph.start(&id(&holder, 0), "a1");
        let next = graph.create(vec![writing("next", &["src/x.rs"])]);
        assert!(
            graph.start_on(&id(&next, 0), "a2", "claude-code").is_none(),
            "{how}: no start while the lease is held, whoever asks"
        );

        end(&graph, &execution, &id(&holder, 0));

        assert!(
            graph.start_on(&id(&next, 0), "a2", "claude-code").is_some(),
            "{how}: the lease ended with the attempt"
        );
    }
}

#[test]
fn concurrent_starts_of_tasks_writing_the_same_paths_take_the_lease_once() {
    let graph = Graph::new();
    let objective = graph.create(
        (0..8)
            .map(|n| writing(&format!("t{n}"), &["src"]))
            .collect(),
    );

    let started: Vec<Option<ExecutionId>> = std::thread::scope(|scope| {
        let starts: Vec<_> = (0..8)
            .map(|n| {
                let (graph, task_id) = (&graph, id(&objective, n));
                scope.spawn(move || graph.start_on(&task_id, &format!("a{n}"), "claude-code"))
            })
            .collect();
        starts
            .into_iter()
            .map(|start| start.join().unwrap())
            .collect()
    });

    assert_eq!(started.iter().flatten().count(), 1, "{started:?}");
    assert_eq!(
        graph.objectives()[0]
            .tasks()
            .iter()
            .filter(|task| task.status() == TaskState::Running)
            .count(),
        1
    );
}

#[test]
fn one_round_spreads_its_tasks_over_runtimes_by_load() {
    let graph = Graph::new();
    let objective = graph.create(vec![draft("a", &[]), draft("b", &[]), draft("c", &[])]);
    let [a, b, c] = [0, 1, 2].map(|index| id(&objective, index));
    let agents = [
        on_runtime("a1", "claude-code"),
        on_runtime("a2", "claude-code"),
        on_runtime("b1", "codex"),
    ];

    let decided = graph.schedule(&agents, 3);

    assert_eq!(
        dispatched(&decided),
        [on(&a, "a1"), on(&b, "b1"), on(&c, "a2")],
        "a1, taken by the first task, counts on claude-code for the second"
    );
    let codes: Vec<_> = decided
        .iter()
        .filter_map(|decided| match &decided.decision {
            Decision::Dispatch(assignment) => assignment.route.selected_by,
            _ => None,
        })
        .collect();
    assert_eq!(
        codes,
        [
            SelectionCode::CreationOrder,
            SelectionCode::LeastLoaded,
            SelectionCode::OnlyEligible
        ]
    );
}

#[test]
fn across_rounds_the_agent_whose_last_attempt_is_oldest_goes_first() {
    let graph = Graph::new();
    let first = graph.create(vec![draft("a", &[])]);
    let agents = free(&["a1", "a2"]);
    let on_a1 = graph.start(&id(&first, 0), "a1");
    graph.complete(&on_a1);
    graph.clock.advance(MINUTE);

    let second = graph.create(vec![draft("b", &[])]);
    let b = id(&second, 0);
    assert_eq!(dispatched(&graph.schedule(&agents, 4)), [on(&b, "a2")]);
    let on_a2 = graph.start(&b, "a2");
    graph.complete(&on_a2);
    graph.clock.advance(MINUTE);

    let third = graph.create(vec![draft("c", &[])]);
    assert_eq!(
        dispatched(&graph.schedule(&agents, 4)),
        [on(&id(&third, 0), "a1")],
        "a1 ran longest ago now"
    );
}

#[test]
fn a_task_no_agent_can_run_waits_with_every_exclusion_of_the_router() {
    let graph = Graph::new();
    let objective = graph.create(vec![
        TaskDraft {
            requirements: vec!["heartbeat".to_owned()],
            ..draft("a", &[])
        },
        draft("b", &[]),
    ]);
    let [a, b] = [0, 1].map(|index| id(&objective, index));
    let agents = [candidate("a1", AgentState::Ready, true)];

    let decided = graph.schedule(&agents, 4);

    assert_eq!(dispatched(&decided), [on(&b, "a1")]);
    assert_eq!(waiting(&decided, &a), &WaitReason::NoEligibleAgent);
    let routed = decided
        .iter()
        .find(|decided| decided.task_id == a)
        .and_then(|decided| decided.route.as_ref())
        .expect("the wait keeps the router's decision");
    let excluded: Vec<_> = routed
        .excluded
        .iter()
        .map(|exclusion| {
            (
                exclusion.agent_id.as_str(),
                exclusion.code,
                exclusion.missing.clone(),
            )
        })
        .collect();
    assert_eq!(
        excluded,
        [(
            "a1",
            ExclusionCode::CapabilityMissing,
            vec!["heartbeat".to_owned()]
        )]
    );
    let started = decided.iter().find(|decided| decided.task_id == b).unwrap();
    assert_eq!(
        started.route, None,
        "a dispatch carries its route in the assignment"
    );
}

#[test]
fn a_paused_objective_dispatches_nothing_and_says_why_while_another_one_goes_on() {
    use crate::flow::PausePolicy;

    let graph = Graph::new();
    let paused = graph.create(vec![
        draft("runs", &[]),
        draft("blocks", &[]),
        draft("ready", &[]),
        draft("later", &["ready"]),
    ]);
    let [runs, blocks, ready, later] = [0, 1, 2, 3].map(|index| id(&paused, index));
    let other = id(&graph.create(vec![draft("other", &[])]), 0);
    let person = Approver {
        origin: "desktop".to_owned(),
        caller: "user".to_owned(),
    };
    graph.start(&runs, "a1");
    let blocking = graph.start(&blocks, "a2");
    graph
        .orchestrator
        .complete_without_verification(&blocking, result("trust me"), &cid())
        .unwrap()
        .unwrap();
    graph
        .orchestrator
        .pause_objective(
            paused.objective_id(),
            PausePolicy::Drain,
            None,
            &person,
            &cid(),
        )
        .unwrap();

    let decided = graph.schedule(&free(&["a3", "a4"]), 4);

    assert_eq!(
        dispatched(&decided),
        [on(&other, "a3")],
        "only the objective nobody paused goes on"
    );
    assert_eq!(waiting(&decided, &ready), &WaitReason::Paused);
    assert_eq!(
        waiting(&decided, &later),
        &WaitReason::Paused,
        "the pause is what a person can change, so it is what is said"
    );
    assert_eq!(waiting(&decided, &blocks).code(), "waiting.blocked");
    assert_eq!(decision(&decided, &runs), &Decision::Running);
    assert_eq!(WaitReason::Paused.code(), "waiting.objective_paused");
    assert!(WaitReason::Paused.message().contains("paused"));

    graph
        .orchestrator
        .resume_objective(paused.objective_id(), None, &person, &cid())
        .unwrap();
    let resumed = dispatched(&graph.schedule(&free(&["a3", "a4"]), 4));
    assert!(
        resumed.iter().any(|(task_id, _)| *task_id == ready),
        "{resumed:?}: the resume lets it be decided like any other"
    );
}
