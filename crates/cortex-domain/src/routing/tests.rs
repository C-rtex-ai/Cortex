use std::sync::Arc;

use super::*;
use crate::ids::{ExecutionId, ProcessId, ProjectId, SessionId};
use crate::orchestrator::Orchestrator;
use crate::ports::IdPort;
use crate::task::{
    AttemptEnd, AttemptOutcome, AttemptStart, Cause, FailureClass, Objective, ObjectiveDraft,
    RetryPolicy, TaskDraft, TaskPriority,
};
use crate::testing::{FakeClock, InMemoryObjectiveRepository, RecordingEventBus, SequentialIds};

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("corr"))
}

fn runtime(id: &str) -> RuntimeId {
    RuntimeId::try_from(id.to_owned()).unwrap()
}

fn candidate(agent: &str, runtime_id: &str) -> Candidate {
    Candidate {
        agent_id: AgentId::from_string(agent),
        project_id: ProjectId::from_string("project-1"),
        runtime_id: runtime(runtime_id),
        state: AgentState::Ready,
        structured: true,
        capabilities: vec!["interrupt", "turn_completion"],
        idle: true,
        runtime_registered: true,
        runtime_unavailable: None,
    }
}

/// A decision as the dispatcher records it, for the persistence tests.
pub(crate) fn sample_decision() -> RoutingDecision {
    let task = Tasks::new().task(TaskType::Implementation, None);
    let candidates = [candidate("a1", "claude-code"), candidate("a2", "codex")];
    let route = decide(&RouteRequest {
        task: &task,
        executions: &[],
        candidates: &candidates,
        policy: &RoutingPolicy::default(),
        taken: &HashSet::new(),
        full_runtimes: &HashSet::new(),
        last_started: &HashMap::new(),
    });
    RoutingDecision {
        decision_id: RoutingDecisionId::from_string("decision-1"),
        task_id: task.task_id().clone(),
        decided_at: Timestamp::from_unix_millis(1_000),
        correlation_id: cid(),
        route,
    }
}

/// Real Tasks, made by the Orchestrator, so attempts are what it records.
struct Tasks {
    orchestrator: Orchestrator,
    executions: SequentialIds,
}

impl Tasks {
    fn new() -> Self {
        Self {
            orchestrator: Orchestrator::new(
                Arc::new(InMemoryObjectiveRepository::new()),
                Arc::new(RecordingEventBus::new()),
                Arc::new(FakeClock::new(1_000)),
                Arc::new(SequentialIds::new("id")),
            ),
            executions: SequentialIds::new("exec"),
        }
    }

    fn task(&self, task_type: TaskType, assigned: Option<&str>) -> Task {
        let objective = self
            .orchestrator
            .create(
                ObjectiveDraft {
                    project_id: ProjectId::from_string("project-1"),
                    title: "Objective".to_owned(),
                    tasks: vec![TaskDraft {
                        key: "a".to_owned(),
                        title: "Task".to_owned(),
                        description: String::new(),
                        task_type,
                        priority: TaskPriority::default(),
                        depends_on: Vec::new(),
                        assigned_agent_id: assigned.map(AgentId::from_string),
                        requirements: Vec::new(),
                        outputs: Vec::new(),
                        paths: Vec::new(),
                        timeout_secs: None,
                        model: None,
                        retry_policy: RetryPolicy {
                            max_retries: 3,
                            ..RetryPolicy::default()
                        },
                    }],
                    origin: None,
                },
                &cid(),
            )
            .unwrap();
        objective.tasks()[0].clone()
    }

    /// The Objective of `task` after one attempt on `agent` (`runtime_id`)
    /// that failed.
    fn failed_on(&self, task: &Task, agent: &str, runtime_id: &str) -> Objective {
        let execution_id = ExecutionId::from_string(self.executions.new_id());
        self.orchestrator
            .start_attempt(
                task.task_id(),
                AttemptStart {
                    execution_id: execution_id.clone(),
                    agent_id: AgentId::from_string(agent),
                    runtime_id: runtime(runtime_id),
                    session_id: SessionId::from_string("session-1"),
                    process_refs: vec![ProcessId::from_string("process-1")],
                    routing: None,
                },
                &cid(),
            )
            .unwrap()
            .expect("the task is due");
        self.orchestrator
            .finish_attempt(
                &execution_id,
                AttemptEnd {
                    outcome: AttemptOutcome::Failed,
                    cause: Some(Cause::new("runtime.error", "it failed")),
                    failure_class: Some(FailureClass::Retryable),
                    result: None,
                },
                &cid(),
            )
            .unwrap()
            .unwrap()
    }
}

/// The route of a Task that never ran.
fn route(task: &Task, candidates: &[Candidate], policy: &RoutingPolicy) -> Route {
    decide(&RouteRequest {
        task,
        executions: &[],
        candidates,
        policy,
        taken: &HashSet::new(),
        full_runtimes: &HashSet::new(),
        last_started: &HashMap::new(),
    })
}

/// The route of the first Task of `objective`, after its Executions.
fn route_after(objective: &Objective, candidates: &[Candidate], policy: &RoutingPolicy) -> Route {
    let task = &objective.tasks()[0];
    decide(&RouteRequest {
        task,
        executions: &objective.executions_of(task.task_id()),
        candidates,
        policy,
        taken: &HashSet::new(),
        full_runtimes: &HashSet::new(),
        last_started: &HashMap::new(),
    })
}

fn selected(route: &Route) -> Option<&str> {
    route
        .selected
        .as_ref()
        .map(|choice| choice.agent_id.as_str())
}

fn order(choices: &[RouteChoice]) -> Vec<&str> {
    choices
        .iter()
        .map(|choice| choice.agent_id.as_str())
        .collect()
}

fn code_of(route: &Route, agent: &str) -> Option<ExclusionCode> {
    route
        .excluded
        .iter()
        .find(|exclusion| exclusion.agent_id.as_str() == agent)
        .map(|exclusion| exclusion.code)
}

fn rule(id: &str, effect: RuleEffect, priority: u32) -> RoutingRule {
    RoutingRule {
        id: id.to_owned(),
        effect,
        priority,
        runtime: None,
        agent: None,
        task_types: Vec::new(),
    }
}

fn policy(mode: RoutingMode, mut rules: Vec<RoutingRule>) -> RoutingPolicy {
    sort_rules(&mut rules);
    RoutingPolicy {
        mode,
        rules,
        ..RoutingPolicy::default()
    }
}

#[test]
fn the_router_depends_on_nothing_that_starts_reserves_or_schedules() {
    let source = include_str!("../routing.rs");
    for forbidden in [
        "crate::process",
        "crate::resource",
        "crate::session",
        "crate::agent_manager",
        "crate::ports",
        "ProcessPort",
        "ProcessSlots",
        "RuntimeSession",
        "std::thread",
    ] {
        assert!(
            !source.contains(forbidden),
            "the Router must not use {forbidden}"
        );
    }
}

#[test]
fn every_hard_filter_excludes_with_its_reason() {
    let task = Tasks::new().task(TaskType::Implementation, None);
    let mut terminal = candidate("terminal", "claude-code");
    terminal.structured = false;
    let mut missing = candidate("missing", "ghost");
    missing.runtime_registered = false;
    let mut unhealthy = candidate("unhealthy", "codex");
    unhealthy.runtime_unavailable = Some("runtime.not_signed_in".to_owned());
    let mut no_turns = candidate("no-turns", "opencode");
    no_turns.capabilities = vec!["interrupt"];
    let mut stopped = candidate("stopped", "claude-code");
    stopped.state = AgentState::Stopped;
    let mut elsewhere = candidate("elsewhere", "claude-code");
    elsewhere.project_id = ProjectId::from_string("project-2");
    let candidates = [terminal, missing, unhealthy, no_turns, stopped, elsewhere];

    let route = route(&task, &candidates, &RoutingPolicy::default());

    assert_eq!(route.selected, None);
    assert_eq!(
        code_of(&route, "terminal"),
        Some(ExclusionCode::TerminalMode)
    );
    assert_eq!(
        code_of(&route, "missing"),
        Some(ExclusionCode::RuntimeMissing)
    );
    assert_eq!(
        code_of(&route, "unhealthy"),
        Some(ExclusionCode::RuntimeUnavailable)
    );
    assert_eq!(
        code_of(&route, "no-turns"),
        Some(ExclusionCode::CapabilityMissing)
    );
    assert_eq!(
        code_of(&route, "stopped"),
        Some(ExclusionCode::AgentUnavailable)
    );
    assert_eq!(
        route.considered.len(),
        5,
        "an Agent of another project is not a candidate"
    );
    let no_turns = route
        .excluded
        .iter()
        .find(|exclusion| exclusion.agent_id.as_str() == "no-turns")
        .unwrap();
    assert!(
        no_turns.message.contains("turn_completion"),
        "{}",
        no_turns.message
    );
    assert!(route.reasons.last().unwrap().contains("5 of 5 excluded"));
}

#[test]
fn the_same_inputs_always_give_the_same_decision() {
    let tasks = Tasks::new();
    let task = tasks.task(TaskType::Test, None);
    let candidates = [
        candidate("a1", "claude-code"),
        candidate("a2", "codex"),
        candidate("a3", "opencode"),
    ];
    let policy = RoutingPolicy {
        preferred_runtime: Some(runtime("codex")),
        ..RoutingPolicy::default()
    };

    let first = route(&task, &candidates, &policy);
    for _ in 0..20 {
        assert_eq!(route(&task, &candidates, &policy), first);
    }
    assert_eq!(selected(&first), Some("a2"));
    assert_eq!(order(&first.fallbacks), ["a1", "a3"]);
}

#[test]
fn manual_respects_the_assigned_agent_and_explains_when_it_cannot() {
    let tasks = Tasks::new();
    let assigned = tasks.task(TaskType::Implementation, Some("a2"));
    let mut candidates = vec![candidate("a1", "claude-code"), candidate("a2", "codex")];

    let route_ok = route(&assigned, &candidates, &RoutingPolicy::default());
    assert_eq!(route_ok.mode, RoutingMode::Manual);
    assert_eq!(selected(&route_ok), Some("a2"));
    assert!(
        route_ok.fallbacks.is_empty(),
        "the user's choice has no fallback"
    );
    assert_eq!(code_of(&route_ok, "a1"), Some(ExclusionCode::NotAssigned));

    let deny_codex = policy(
        RoutingMode::Auto,
        vec![RoutingRule {
            runtime: Some(runtime("codex")),
            ..rule("no-codex", RuleEffect::Deny, 0)
        }],
    );
    let denied = route(&assigned, &candidates, &deny_codex);
    assert_eq!(denied.selected, None, "manual never chooses someone else");
    let exclusion = denied
        .excluded
        .iter()
        .find(|exclusion| exclusion.agent_id.as_str() == "a2")
        .unwrap();
    assert_eq!(exclusion.code, ExclusionCode::DeniedByRule);
    assert_eq!(exclusion.rule.as_deref(), Some("no-codex"));

    candidates[1].project_id = ProjectId::from_string("project-2");
    let elsewhere = route(&assigned, &candidates, &RoutingPolicy::default());
    assert_eq!(code_of(&elsewhere, "a2"), Some(ExclusionCode::OtherProject));
}

#[test]
fn manual_mode_routes_no_unassigned_task() {
    let task = Tasks::new().task(TaskType::Implementation, None);
    let candidates = [candidate("a1", "claude-code")];

    let route = route(&task, &candidates, &policy(RoutingMode::Manual, Vec::new()));

    assert_eq!(route.selected, None);
    assert!(route.reasons.last().unwrap().contains("assign one"));
}

#[test]
fn policy_prefers_by_the_first_matching_rule_and_records_it() {
    let task = Tasks::new().task(TaskType::Review, None);
    let candidates = [
        candidate("a1", "claude-code"),
        candidate("a2", "codex"),
        candidate("a3", "opencode"),
    ];
    let rules = vec![
        RoutingRule {
            runtime: Some(runtime("opencode")),
            task_types: vec![TaskType::Implementation],
            ..rule("opencode-builds", RuleEffect::Prefer, 9)
        },
        RoutingRule {
            runtime: Some(runtime("codex")),
            task_types: vec![TaskType::Review],
            ..rule("codex-reviews", RuleEffect::Prefer, 5)
        },
        RoutingRule {
            runtime: Some(runtime("claude-code")),
            ..rule("claude-anything", RuleEffect::Prefer, 1)
        },
    ];

    let route = route(
        &task,
        &candidates,
        &policy(RoutingMode::Policy, rules.clone()),
    );
    assert_eq!(selected(&route), Some("a2"));
    assert_eq!(route.rule_applied.as_deref(), Some("codex-reviews"));
    assert_eq!(order(&route.fallbacks), ["a1", "a3"]);

    let auto = route_with(&task, &candidates, RoutingMode::Auto, rules);
    assert_eq!(
        selected(&auto),
        Some("a1"),
        "prefer rules apply in policy mode only"
    );
    assert_eq!(auto.rule_applied, None);
}

fn route_with(
    task: &Task,
    candidates: &[Candidate],
    mode: RoutingMode,
    rules: Vec<RoutingRule>,
) -> Route {
    route(task, candidates, &policy(mode, rules))
}

#[test]
fn conflicting_rules_resolve_by_priority_then_id_whatever_the_file_order() {
    let task = Tasks::new().task(TaskType::Implementation, None);
    let candidates = [candidate("a1", "claude-code"), candidate("a2", "codex")];
    let tie = |first: &str, second: &str| {
        vec![
            RoutingRule {
                runtime: Some(runtime("codex")),
                ..rule(first, RuleEffect::Prefer, 3)
            },
            RoutingRule {
                runtime: Some(runtime("claude-code")),
                ..rule(second, RuleEffect::Prefer, 3)
            },
        ]
    };
    let one = route_with(
        &task,
        &candidates,
        RoutingMode::Policy,
        tie("b-codex", "a-claude"),
    );
    let mut reversed = tie("b-codex", "a-claude");
    reversed.reverse();
    let two = route_with(&task, &candidates, RoutingMode::Policy, reversed);
    assert_eq!(one, two);
    assert_eq!(
        one.rule_applied.as_deref(),
        Some("a-claude"),
        "same priority: by id"
    );

    let deny_all = rule("deny-all", RuleEffect::Deny, 1);
    let allow_codex = RoutingRule {
        runtime: Some(runtime("codex")),
        ..rule("allow-codex", RuleEffect::Allow, 2)
    };
    let gated = route_with(
        &task,
        &candidates,
        RoutingMode::Auto,
        vec![deny_all, allow_codex],
    );
    assert_eq!(
        selected(&gated),
        Some("a2"),
        "a higher allow wins over a lower deny"
    );
    assert_eq!(code_of(&gated, "a1"), Some(ExclusionCode::DeniedByRule));
}

#[test]
fn auto_prefers_the_behavior_runtime_then_the_least_loaded_runtime() {
    let task = Tasks::new().task(TaskType::Test, None);
    let mut busy = candidate("busy", "claude-code");
    busy.state = AgentState::Busy;
    busy.idle = false;
    let candidates = [
        busy,
        candidate("a1", "claude-code"),
        candidate("a2", "codex"),
    ];

    let by_load = route(&task, &candidates, &RoutingPolicy::default());
    assert_eq!(
        selected(&by_load),
        Some("a2"),
        "claude-code already has a busy agent"
    );
    assert!(
        by_load
            .reasons
            .iter()
            .any(|reason| reason.contains("0 working agent(s)"))
    );

    let preferred = route(
        &task,
        &candidates,
        &RoutingPolicy {
            preferred_runtime: Some(runtime("claude-code")),
            ..RoutingPolicy::default()
        },
    );
    assert_eq!(selected(&preferred), Some("a1"));
}

#[test]
fn an_agent_another_task_took_in_the_round_is_excluded() {
    let task = Tasks::new().task(TaskType::Implementation, None);
    let candidates = [candidate("a1", "claude-code"), candidate("a2", "codex")];
    let taken = HashSet::from([AgentId::from_string("a1")]);

    let route = decide(&RouteRequest {
        task: &task,
        executions: &[],
        candidates: &candidates,
        policy: &RoutingPolicy::default(),
        taken: &taken,
        full_runtimes: &HashSet::new(),
        last_started: &HashMap::new(),
    });

    assert_eq!(selected(&route), Some("a2"));
    assert_eq!(code_of(&route, "a1"), Some(ExclusionCode::TakenThisRound));
}

#[test]
fn a_fallback_chain_with_a_cycle_or_a_self_loop_is_refused() {
    let chains = |pairs: &[(&str, &[&str])]| {
        pairs
            .iter()
            .map(|(from, to)| (runtime(from), to.iter().map(|id| runtime(id)).collect()))
            .collect::<BTreeMap<_, Vec<_>>>()
    };

    let valid = FallbackChains::new(chains(&[
        ("claude-code", &["codex", "opencode"]),
        ("codex", &["opencode"]),
    ]))
    .unwrap();
    assert_eq!(
        valid.of(&runtime("claude-code")),
        [runtime("codex"), runtime("opencode")]
    );
    assert!(valid.of(&runtime("opencode")).is_empty());

    let direct = FallbackChains::new(chains(&[
        ("codex", &["claude-code"]),
        ("claude-code", &["codex"]),
    ]))
    .unwrap_err();
    assert!(
        direct.contains("claude-code → codex → claude-code"),
        "{direct}"
    );
    let long =
        FallbackChains::new(chains(&[("a", &["b"]), ("b", &["c"]), ("c", &["a"])])).unwrap_err();
    assert!(long.contains("a → b → c → a"), "{long}");
    assert!(
        FallbackChains::new(chains(&[("codex", &["codex"])]))
            .unwrap_err()
            .contains("itself")
    );
    assert!(
        FallbackChains::new(chains(&[("codex", &["opencode", "opencode"])]))
            .unwrap_err()
            .contains("twice")
    );
    assert!(FallbackChains::new(chains(&[("codex", &[])])).is_err());
}

#[test]
fn after_a_failure_the_first_eligible_fallback_of_the_failed_runtime_goes_first() {
    let tasks = Tasks::new();
    let task = tasks.task(TaskType::Implementation, None);
    let candidates = [
        candidate("a1", "claude-code"),
        candidate("a2", "codex"),
        candidate("a3", "opencode"),
    ];
    let mut chains = BTreeMap::new();
    chains.insert(
        runtime("claude-code"),
        vec![runtime("opencode"), runtime("codex")],
    );
    let policy = RoutingPolicy {
        fallbacks: FallbackChains::new(chains).unwrap(),
        ..RoutingPolicy::default()
    };
    let first = route(&task, &candidates, &policy);
    assert_eq!(selected(&first), Some("a1"));
    assert_eq!(
        order(&first.fallbacks),
        ["a3", "a2"],
        "the configured fallbacks of the selected runtime come first"
    );

    let failed = tasks.failed_on(&task, "a1", "claude-code");
    let retry = route_after(&failed, &candidates, &policy);
    assert_eq!(
        selected(&retry),
        Some("a3"),
        "the first configured fallback"
    );
    assert_eq!(
        order(&retry.fallbacks),
        ["a2", "a1"],
        "the failed agent goes last"
    );
    assert!(
        retry
            .reasons
            .iter()
            .any(|reason| reason.contains("a configured fallback after a failed attempt"))
    );

    let mut only_fallback_busy = candidates.clone();
    only_fallback_busy[2].state = AgentState::Busy;
    only_fallback_busy[2].idle = false;
    assert_eq!(
        selected(&route_after(&failed, &only_fallback_busy, &policy)),
        Some("a2"),
        "the next eligible fallback when the first is not available"
    );

    let single = [candidate("a1", "claude-code")];
    assert_eq!(
        selected(&route_after(&failed, &single, &policy)),
        Some("a1"),
        "with no other agent the retry stays on the one that failed"
    );
}

#[test]
fn a_recorded_decision_round_trips_through_json() {
    let decision = sample_decision();
    let json = serde_json::to_value(&decision).unwrap();
    assert_eq!(json["mode"], "auto");
    assert_eq!(json["selected"]["agent_id"], "a1");
    assert_eq!(json["decision_id"], "decision-1");
    let back: RoutingDecision = serde_json::from_value(json).unwrap();
    assert_eq!(back, decision);
}

/// The route of `task` with the given round state.
fn route_in_round(
    task: &Task,
    candidates: &[Candidate],
    policy: &RoutingPolicy,
    taken: &HashSet<AgentId>,
    last_started: &HashMap<AgentId, Timestamp>,
) -> Route {
    decide(&RouteRequest {
        task,
        executions: &[],
        candidates,
        policy,
        taken,
        full_runtimes: &HashSet::new(),
        last_started,
    })
}

fn requiring(requirements: &[&str]) -> Task {
    let objective = Tasks::new()
        .orchestrator
        .create(
            ObjectiveDraft {
                project_id: ProjectId::from_string("project-1"),
                title: "Objective".to_owned(),
                tasks: vec![TaskDraft {
                    key: "a".to_owned(),
                    title: "Task".to_owned(),
                    description: String::new(),
                    task_type: TaskType::Implementation,
                    priority: TaskPriority::default(),
                    depends_on: Vec::new(),
                    assigned_agent_id: None,
                    requirements: requirements.iter().map(|name| (*name).to_owned()).collect(),
                    outputs: Vec::new(),
                    paths: Vec::new(),
                    timeout_secs: None,
                    model: None,
                    retry_policy: RetryPolicy::default(),
                }],
                origin: None,
            },
            &cid(),
        )
        .unwrap();
    objective.tasks()[0].clone()
}

#[test]
fn an_undeclared_capability_is_missing_by_name_and_never_assumed() {
    let task = requiring(&["heartbeat", "interrupt"]);
    let mut declares_nothing = candidate("a1", "silent");
    declares_nothing.capabilities = Vec::new();
    let no_heartbeat = candidate("a2", "claude-code");
    let mut beating = candidate("a3", "beating");
    beating.capabilities = vec!["turn_completion", "interrupt", "heartbeat"];

    let route = route(
        &task,
        &[declares_nothing, no_heartbeat, beating],
        &RoutingPolicy::default(),
    );

    assert_eq!(selected(&route), Some("a3"));
    assert_eq!(route.selected_by, Some(SelectionCode::OnlyEligible));
    let missing = |agent: &str| {
        route
            .excluded
            .iter()
            .find(|exclusion| exclusion.agent_id.as_str() == agent)
            .map(|exclusion| (exclusion.code, exclusion.missing.clone()))
            .unwrap()
    };
    assert_eq!(
        missing("a1"),
        (
            ExclusionCode::CapabilityMissing,
            vec![
                "turn_completion".to_owned(),
                "heartbeat".to_owned(),
                "interrupt".to_owned()
            ]
        ),
        "a runtime that declares nothing supports nothing, turn_completion first"
    );
    assert_eq!(
        missing("a2"),
        (
            ExclusionCode::CapabilityMissing,
            vec!["heartbeat".to_owned()]
        )
    );
}

#[test]
fn a_tie_goes_to_the_agent_used_least_recently_then_to_the_one_created_first() {
    let task = Tasks::new().task(TaskType::Implementation, None);
    let candidates = [
        candidate("a1", "claude-code"),
        candidate("a2", "claude-code"),
        candidate("a3", "claude-code"),
    ];
    let none = HashSet::new();
    let at = Timestamp::from_unix_millis;
    let auto = RoutingPolicy::default();

    let fresh = route_in_round(&task, &candidates, &auto, &none, &HashMap::new());
    assert_eq!(selected(&fresh), Some("a1"));
    assert_eq!(fresh.selected_by, Some(SelectionCode::CreationOrder));
    assert_eq!(order(&fresh.fallbacks), ["a2", "a3"]);

    let used = HashMap::from([
        (AgentId::from_string("a1"), at(5_000)),
        (AgentId::from_string("a2"), at(2_000)),
    ]);
    let fair = route_in_round(&task, &candidates, &auto, &none, &used);
    assert_eq!(
        selected(&fair),
        Some("a3"),
        "one that never ran an attempt first"
    );
    assert_eq!(fair.selected_by, Some(SelectionCode::LeastRecentlyUsed));
    assert_eq!(
        order(&fair.fallbacks),
        ["a2", "a1"],
        "then the oldest last attempt"
    );
    assert!(
        fair.reasons
            .iter()
            .any(|reason| reason.contains("it has not run an attempt yet")
                && reason.contains("[routing.least_recently_used]")),
        "{:?}",
        fair.reasons
    );

    let policy_mode = policy(RoutingMode::Policy, Vec::new());
    let ruled = route_in_round(&task, &candidates, &policy_mode, &none, &used);
    assert_eq!(
        selected(&ruled),
        Some("a3"),
        "policy mode breaks its ties the same way"
    );
    assert_eq!(
        ruled,
        route_in_round(&task, &candidates, &policy_mode, &none, &used),
        "deterministic"
    );
}

#[test]
fn the_load_counts_agents_in_a_turn_and_those_taken_in_the_round() {
    let task = Tasks::new().task(TaskType::Implementation, None);
    let candidates = [
        candidate("a1", "claude-code"),
        candidate("a2", "claude-code"),
        candidate("b1", "codex"),
    ];
    let auto = RoutingPolicy::default();
    let taken = HashSet::from([AgentId::from_string("a1")]);

    let spread = route_in_round(&task, &candidates, &auto, &taken, &HashMap::new());
    assert_eq!(
        selected(&spread),
        Some("b1"),
        "a1, taken in this round, already works on claude-code"
    );
    assert_eq!(spread.selected_by, Some(SelectionCode::LeastLoaded));
    assert_eq!(code_of(&spread, "a1"), Some(ExclusionCode::TakenThisRound));

    let mut a1_in_turn = candidates.clone();
    a1_in_turn[0].idle = false;
    assert_eq!(
        selected(&route_in_round(
            &task,
            &a1_in_turn,
            &auto,
            &HashSet::new(),
            &HashMap::new()
        )),
        Some("b1"),
        "a READY agent in a manual turn loads its runtime"
    );
    let mut b1_in_turn = candidates.clone();
    b1_in_turn[2].idle = false;
    let other = route_in_round(&task, &b1_in_turn, &auto, &HashSet::new(), &HashMap::new());
    assert_eq!(selected(&other), Some("a1"));
    assert_eq!(other.selected_by, Some(SelectionCode::CreationOrder));
}

#[test]
fn the_selection_code_names_the_criterion_that_decided() {
    let tasks = Tasks::new();
    let task = tasks.task(TaskType::Review, None);
    let candidates = [candidate("a1", "claude-code"), candidate("a2", "codex")];

    let preferred = route(
        &task,
        &candidates,
        &RoutingPolicy {
            preferred_runtime: Some(runtime("codex")),
            ..RoutingPolicy::default()
        },
    );
    assert_eq!(preferred.selected_by, Some(SelectionCode::PreferredRuntime));

    let ruled = route(
        &task,
        &candidates,
        &policy(
            RoutingMode::Policy,
            vec![RoutingRule {
                runtime: Some(runtime("codex")),
                ..rule("codex-first", RuleEffect::Prefer, 1)
            }],
        ),
    );
    assert_eq!(ruled.selected_by, Some(SelectionCode::PreferredByRule));

    let assigned = tasks.task(TaskType::Review, Some("a2"));
    assert_eq!(
        route(&assigned, &candidates, &RoutingPolicy::default()).selected_by,
        Some(SelectionCode::Assigned)
    );

    let failed = tasks.failed_on(&task, "a1", "claude-code");
    let retry = route_after(&failed, &candidates, &RoutingPolicy::default());
    assert_eq!(selected(&retry), Some("a2"));
    assert_eq!(retry.selected_by, Some(SelectionCode::UntriedAfterFailure));
    let chained = RoutingPolicy {
        fallbacks: FallbackChains::new(BTreeMap::from([(
            runtime("claude-code"),
            vec![runtime("codex")],
        )]))
        .unwrap(),
        ..RoutingPolicy::default()
    };
    assert_eq!(
        route_after(&failed, &candidates, &chained).selected_by,
        Some(SelectionCode::FallbackAfterFailure)
    );

    let none = route(&task, &[], &RoutingPolicy::default());
    assert_eq!(none.selected, None);
    assert_eq!(none.selected_by, None);
}

#[test]
fn a_recheck_refuses_a_candidate_that_left_eligibility_and_ignores_the_round() {
    let task = Tasks::new().task(TaskType::Implementation, None);
    let eligible = candidate("a1", "claude-code");
    let auto = RoutingPolicy::default();
    assert_eq!(recheck(&task, &eligible, RoutingMode::Auto, &auto), None);

    let mut gone = eligible.clone();
    gone.runtime_unavailable = Some("runtime.not_installed".to_owned());
    assert_eq!(
        recheck(&task, &gone, RoutingMode::Auto, &auto).map(|e| e.code),
        Some(ExclusionCode::RuntimeUnavailable)
    );
    let mut in_turn = eligible.clone();
    in_turn.idle = false;
    assert_eq!(
        recheck(&task, &in_turn, RoutingMode::Auto, &auto).map(|e| e.code),
        Some(ExclusionCode::AgentUnavailable)
    );
    let mut stopped = eligible.clone();
    stopped.state = AgentState::Stopped;
    assert_eq!(
        recheck(&task, &stopped, RoutingMode::Auto, &auto).map(|e| e.code),
        Some(ExclusionCode::AgentUnavailable)
    );
    let mut terminal = eligible.clone();
    terminal.structured = false;
    assert_eq!(
        recheck(&task, &terminal, RoutingMode::Auto, &auto).map(|e| e.code),
        Some(ExclusionCode::TerminalMode)
    );
    let denied = policy(
        RoutingMode::Auto,
        vec![RoutingRule {
            runtime: Some(runtime("claude-code")),
            ..rule("keep-off", RuleEffect::Deny, 1)
        }],
    );
    assert_eq!(
        recheck(&task, &eligible, RoutingMode::Auto, &denied).map(|e| e.code),
        Some(ExclusionCode::DeniedByRule)
    );
}

#[test]
fn a_decision_recorded_before_selection_codes_still_reads() {
    let mut json = serde_json::to_value(sample_decision()).unwrap();
    assert_eq!(json["selected_by"], "routing.creation_order");
    json.as_object_mut().unwrap().remove("selected_by");
    let old: RoutingDecision = serde_json::from_value(json).unwrap();
    assert_eq!(old.route.selected_by, None);
}
