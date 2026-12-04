//! Router (Plan §22, §5.6; TODO S12; ADR 0018): which Agent runs a Task. It
//! returns a decision and nothing else: it starts no process, reserves no
//! resource and schedules nothing (the dispatcher acts on the decision).
//!
//! Pipeline (TODO 12.2), hard filters before any preference:
//! 1. the candidates are the Agents of the Task's project (and the assigned
//!    one, wherever it is);
//! 2. hard filters, in order: manual mode keeps only the assigned Agent;
//!    structured mode; the runtime is registered and not reported
//!    unavailable by its last health check; every capability the Task needs
//!    (`turn_completion` and its requirements) is declared; the `allow`/`deny`
//!    rules (the first matching one by priority decides, nothing matching
//!    allows); the Agent is `READY` and free; no other Task took it in the
//!    same round;
//! 3. ranking, deterministic and stable: after a failed attempt, Agents no
//!    attempt tried yet first, the configured fallbacks of the failed
//!    runtime first among them; then affinity: `policy` by the first matching
//!    `prefer` rule, then (both modes) the runtime the routing behavior
//!    prefers for the Task's type; then load: the runtime with the fewest
//!    working Agents (`BUSY`, in a turn, or taken in this round); then
//!    fairness: the Agent whose last attempt started longest ago, one that
//!    never ran one first (ADR 0029); last, the given order (Agent creation).
//!
//! The same inputs always give the same decision; nothing is random. The
//! decision records why the selected Agent went first as a stable code
//! ([`SelectionCode`]), as it records each exclusion's ([`ExclusionCode`]).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::execution::Execution;
use crate::ids::{AgentId, CorrelationId, RoutingDecisionId, RuntimeId, TaskId};
use crate::lifecycle::AgentState;
use crate::scheduler::Candidate;
use crate::task::{Task, TaskType};
use crate::time::Timestamp;

/// How the Router chooses (TODO 12.3). A Task assigned to an Agent is always
/// routed `manual`: the user chose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoutingMode {
    /// Only the Agent the user assigned; an unassigned Task is not routed.
    Manual,
    /// Explicit `prefer` rules decide among the eligible Agents.
    Policy,
    /// A deterministic heuristic decides among the eligible Agents.
    #[default]
    Auto,
}

impl RoutingMode {
    pub const ALL: [Self; 3] = [Self::Manual, Self::Policy, Self::Auto];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Policy => "policy",
            Self::Auto => "auto",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == raw)
    }
}

/// What a rule does to the Agents it matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleEffect {
    /// Keeps them eligible, over a lower `deny`.
    Allow,
    /// Excludes them: a hard filter, in every mode.
    Deny,
    /// Puts them first, in `policy` mode.
    Prefer,
}

impl RuleEffect {
    pub const ALL: [Self; 3] = [Self::Allow, Self::Deny, Self::Prefer];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
            Self::Prefer => "prefer",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|effect| effect.as_str() == raw)
    }
}

/// One routing rule. It matches an Agent when every matcher it has matches:
/// `runtime`, `agent`, and `task_types` (empty: every type).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingRule {
    pub id: String,
    pub effect: RuleEffect,
    /// Higher first; equal priorities go by `id`.
    pub priority: u32,
    pub runtime: Option<RuntimeId>,
    pub agent: Option<AgentId>,
    pub task_types: Vec<TaskType>,
}

impl RoutingRule {
    pub const MAX_PRIORITY: u32 = 1_000;

    pub fn matches(&self, task_type: TaskType, candidate: &Candidate) -> bool {
        (self.task_types.is_empty() || self.task_types.contains(&task_type))
            && self
                .runtime
                .as_ref()
                .is_none_or(|runtime| *runtime == candidate.runtime_id)
            && self
                .agent
                .as_ref()
                .is_none_or(|agent| *agent == candidate.agent_id)
    }
}

/// Sorts rules in the order they are evaluated: priority, highest first, then
/// id, so the file's order never matters.
pub fn sort_rules(rules: &mut [RoutingRule]) {
    rules.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.id.cmp(&b.id)));
}

/// For each runtime, the runtimes to try, in order, after an attempt on it
/// failed (TODO 12.4). Valid only without cycles: no runtime is its own
/// fallback, directly or through others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FallbackChains(BTreeMap<RuntimeId, Vec<RuntimeId>>);

impl FallbackChains {
    /// Refuses an empty list, a repeated runtime in a list, a runtime in its
    /// own list and any cycle, naming it.
    pub fn new(chains: BTreeMap<RuntimeId, Vec<RuntimeId>>) -> Result<Self, String> {
        for (from, to) in &chains {
            if to.is_empty() {
                return Err(format!(
                    "`routing.fallbacks.{from}` must name at least one runtime"
                ));
            }
            let mut seen = HashSet::new();
            for runtime in to {
                if runtime == from {
                    return Err(format!(
                        "`routing.fallbacks.{from}` names {from} itself: a fallback cannot loop"
                    ));
                }
                if !seen.insert(runtime) {
                    return Err(format!("`routing.fallbacks.{from}` names {runtime} twice"));
                }
            }
        }
        if let Some(cycle) = find_cycle(&chains) {
            let path: Vec<&str> = cycle.iter().map(RuntimeId::as_str).collect();
            return Err(format!(
                "`routing.fallbacks` has a cycle ({}): a fallback cannot loop",
                path.join(" → ")
            ));
        }
        Ok(Self(chains))
    }

    pub fn of(&self, runtime: &RuntimeId) -> &[RuntimeId] {
        self.0.get(runtime).map_or(&[], Vec::as_slice)
    }

    pub fn chains(&self) -> &BTreeMap<RuntimeId, Vec<RuntimeId>> {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The first cycle found by a depth-first walk in key order, as the path
/// that closes it (`a → b → a`).
fn find_cycle(chains: &BTreeMap<RuntimeId, Vec<RuntimeId>>) -> Option<Vec<RuntimeId>> {
    fn walk<'a>(
        node: &'a RuntimeId,
        chains: &'a BTreeMap<RuntimeId, Vec<RuntimeId>>,
        path: &mut Vec<&'a RuntimeId>,
        done: &mut HashSet<&'a RuntimeId>,
    ) -> Option<Vec<RuntimeId>> {
        if let Some(start) = path.iter().position(|seen| *seen == node) {
            let mut cycle: Vec<RuntimeId> = path[start..].iter().map(|id| (*id).clone()).collect();
            cycle.push(node.clone());
            return Some(cycle);
        }
        if done.contains(node) {
            return None;
        }
        path.push(node);
        for next in chains.get(node).into_iter().flatten() {
            if let Some(cycle) = walk(next, chains, path, done) {
                return Some(cycle);
            }
        }
        path.pop();
        done.insert(node);
        None
    }
    let mut done = HashSet::new();
    chains
        .keys()
        .find_map(|start| walk(start, chains, &mut Vec::new(), &mut done))
}

/// What routes one Task: resolved from the behaviors of its project (ADR
/// 0016 precedence) when the dispatcher reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoutingPolicy {
    pub mode: RoutingMode,
    /// In evaluation order ([`sort_rules`]).
    pub rules: Vec<RoutingRule>,
    pub fallbacks: FallbackChains,
    /// The runtime the routing behavior prefers for the Task's type (TODO
    /// 11.3).
    pub preferred_runtime: Option<RuntimeId>,
}

/// One Agent a decision names, with its runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteChoice {
    pub agent_id: AgentId,
    pub runtime_id: RuntimeId,
}

impl RouteChoice {
    fn of(candidate: &Candidate) -> Self {
        Self {
            agent_id: candidate.agent_id.clone(),
            runtime_id: candidate.runtime_id.clone(),
        }
    }
}

/// Why an Agent was not chosen. Recorded as its code (`as_str`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExclusionCode {
    /// Manual routing: not the Agent the user assigned.
    #[serde(rename = "routing.not_assigned")]
    NotAssigned,
    /// The assigned Agent belongs to another project.
    #[serde(rename = "routing.other_project")]
    OtherProject,
    /// No adapter is registered for its runtime.
    #[serde(rename = "routing.runtime_missing")]
    RuntimeMissing,
    /// Its runtime's last health check said it cannot run.
    #[serde(rename = "routing.runtime_unavailable")]
    RuntimeUnavailable,
    #[serde(rename = "routing.capability_missing")]
    CapabilityMissing,
    #[serde(rename = "routing.denied_by_rule")]
    DeniedByRule,
    /// Not `READY`, or its Session is busy.
    #[serde(rename = "routing.agent_unavailable")]
    AgentUnavailable,
    /// Another Task took it in the same dispatch round.
    #[serde(rename = "routing.taken_this_round")]
    TakenThisRound,
    /// Its runtime runs as many Tasks as
    /// `orchestrator.max_parallel_tasks_per_runtime` allows (ADR 0024).
    #[serde(rename = "routing.runtime_at_limit")]
    RuntimeAtLimit,
    /// Its runtime failed this Task on a limit or a refused credential and
    /// has nothing left to try (WIT-58, ADR 0057).
    #[serde(rename = "routing.fallback_avoided")]
    FallbackAvoided,
}

impl ExclusionCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotAssigned => "routing.not_assigned",
            Self::OtherProject => "routing.other_project",
            Self::RuntimeMissing => "routing.runtime_missing",
            Self::RuntimeUnavailable => "routing.runtime_unavailable",
            Self::CapabilityMissing => "routing.capability_missing",
            Self::DeniedByRule => "routing.denied_by_rule",
            Self::AgentUnavailable => "routing.agent_unavailable",
            Self::TakenThisRound => "routing.taken_this_round",
            Self::RuntimeAtLimit => "routing.runtime_at_limit",
            Self::FallbackAvoided => "routing.fallback_avoided",
        }
    }

    /// Whether the exclusion is momentary: the Agent may be chosen later
    /// without anything being changed by the user.
    pub fn is_momentary(self) -> bool {
        matches!(
            self,
            Self::AgentUnavailable | Self::TakenThisRound | Self::RuntimeAtLimit
        )
    }
}

/// An Agent the Router excluded, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exclusion {
    pub agent_id: AgentId,
    pub runtime_id: RuntimeId,
    pub code: ExclusionCode,
    pub message: String,
    /// The rule that excluded it (`DeniedByRule`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// What the Task requires that its runtime does not declare
    /// (`CapabilityMissing`), in the order the Task requires them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

/// Why the selected Agent went before the next eligible one: the first
/// criterion of the ranking that tells them apart. Recorded as its code
/// (`as_str`), stable like [`ExclusionCode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionCode {
    /// Manual routing: the Agent the user assigned.
    #[serde(rename = "routing.assigned")]
    Assigned,
    /// No other Agent was eligible.
    #[serde(rename = "routing.only_eligible")]
    OnlyEligible,
    /// After a failed attempt: an Agent no failed attempt tried.
    #[serde(rename = "routing.untried_after_failure")]
    UntriedAfterFailure,
    /// After a failed attempt: a configured fallback of the failed runtime.
    #[serde(rename = "routing.fallback_after_failure")]
    FallbackAfterFailure,
    /// After a limit: the same Agent, to run the Task on another model of
    /// its runtime in the same Session (WIT-58).
    #[serde(rename = "routing.fallback_model")]
    FallbackModel,
    /// `policy` mode: the first matching `prefer` rule.
    #[serde(rename = "routing.preferred_by_rule")]
    PreferredByRule,
    /// The runtime the routing behavior prefers for the Task's type.
    #[serde(rename = "routing.preferred_runtime")]
    PreferredRuntime,
    /// Its runtime has the fewest working Agents.
    #[serde(rename = "routing.least_loaded")]
    LeastLoaded,
    /// Its last attempt started longest ago (or it never ran one).
    #[serde(rename = "routing.least_recently_used")]
    LeastRecentlyUsed,
    /// Everything else equal: created first.
    #[serde(rename = "routing.creation_order")]
    CreationOrder,
}

impl SelectionCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Assigned => "routing.assigned",
            Self::OnlyEligible => "routing.only_eligible",
            Self::UntriedAfterFailure => "routing.untried_after_failure",
            Self::FallbackAfterFailure => "routing.fallback_after_failure",
            Self::FallbackModel => "routing.fallback_model",
            Self::PreferredByRule => "routing.preferred_by_rule",
            Self::PreferredRuntime => "routing.preferred_runtime",
            Self::LeastLoaded => "routing.least_loaded",
            Self::LeastRecentlyUsed => "routing.least_recently_used",
            Self::CreationOrder => "routing.creation_order",
        }
    }
}

/// What the Router decided for one Task (Plan §22.5), without the ids of the
/// moment it was asked; [`RoutingDecision`] is the recorded form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    pub mode: RoutingMode,
    /// Every Agent considered, in the given order.
    pub considered: Vec<RouteChoice>,
    pub excluded: Vec<Exclusion>,
    pub selected: Option<RouteChoice>,
    /// Why `selected` went first; `None` when nothing was selected (and in
    /// decisions recorded before ADR 0029).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_by: Option<SelectionCode>,
    /// The other eligible Agents in the order they would be chosen, the
    /// selected runtime's configured fallbacks first.
    pub fallbacks: Vec<RouteChoice>,
    /// The `prefer` rule that put the selected Agent first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_applied: Option<String>,
    /// The decision explained, step by step, for people.
    pub reasons: Vec<String>,
}

/// A recorded decision (TODO 12.5): kept in the attempt it started, whose
/// `routing_decision_ref` is `decision_id`, and published as
/// `routing.decision`. No cost is claimed: no runtime reports one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingDecision {
    pub decision_id: RoutingDecisionId,
    pub task_id: TaskId,
    pub decided_at: Timestamp,
    pub correlation_id: CorrelationId,
    #[serde(flatten)]
    pub route: Route,
}

/// What the Router is asked.
pub struct RouteRequest<'a> {
    pub task: &'a Task,
    /// Its Executions, in attempt order: the Agents and runtime of the
    /// failed ones steer a retry.
    pub executions: &'a [&'a Execution],
    /// Every Agent, in creation order.
    pub candidates: &'a [Candidate],
    pub policy: &'a RoutingPolicy,
    /// Agents another Task took in the same dispatch round.
    pub taken: &'a HashSet<AgentId>,
    /// Runtimes at their ceiling of running Tasks, counting this round.
    pub full_runtimes: &'a HashSet<RuntimeId>,
    /// When each Agent's latest attempt (of any Task) started; an Agent
    /// absent never ran one. The fairness of the ranking.
    pub last_started: &'a HashMap<AgentId, Timestamp>,
}

/// Decides who runs the Task. Pure: no I/O, no clock, no randomness.
pub fn decide(request: &RouteRequest<'_>) -> Route {
    let RouteRequest {
        task,
        executions,
        candidates,
        policy,
        taken,
        full_runtimes,
        last_started,
    } = request;
    let assigned = task.assigned_agent_id();
    let mode = if assigned.is_some() {
        RoutingMode::Manual
    } else {
        policy.mode
    };
    let considered: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| {
            candidate.project_id == *task.project_id()
                || assigned.is_some_and(|assigned| *assigned == candidate.agent_id)
        })
        .collect();
    let mut reasons = vec![match (mode, assigned) {
        (RoutingMode::Manual, Some(agent_id)) => {
            format!("mode manual: the task is assigned to agent {agent_id}")
        }
        (mode, _) => format!("mode {}", mode.as_str()),
    }];
    let mut excluded = Vec::new();
    let mut eligible: Vec<&Candidate> = Vec::new();
    for candidate in &considered {
        match exclusion(task, candidate, mode, policy, taken, full_runtimes) {
            Some(exclusion) => excluded.push(exclusion),
            None => eligible.push(candidate),
        }
    }
    let route = |selected: Option<(RouteChoice, SelectionCode)>,
                 fallbacks: Vec<RouteChoice>,
                 rule_applied: Option<String>,
                 reasons: Vec<String>| {
        let (selected, selected_by) = selected.unzip();
        Route {
            mode,
            considered: considered.iter().map(|c| RouteChoice::of(c)).collect(),
            excluded: excluded.clone(),
            selected,
            selected_by,
            fallbacks,
            rule_applied,
            reasons,
        }
    };
    if mode == RoutingMode::Manual && assigned.is_none() {
        reasons.push("routing mode is manual and the task names no agent: assign one".to_owned());
        return route(None, Vec::new(), None, reasons);
    }
    if eligible.is_empty() {
        reasons.push(if considered.is_empty() {
            "no agent of the project exists".to_owned()
        } else {
            format!(
                "no agent can run it now: {} of {} excluded",
                excluded.len(),
                considered.len()
            )
        });
        return route(None, Vec::new(), None, reasons);
    }
    let ranking = Ranking::new(
        task,
        executions,
        candidates,
        policy,
        mode,
        taken,
        last_started,
    );
    let mut ranked: Vec<(Key, &Candidate)> = eligible
        .iter()
        .enumerate()
        .map(|(index, candidate)| (ranking.key(candidate, index), *candidate))
        .collect();
    ranked.sort_by_key(|(key, _)| *key);
    let (selected_key, selected) = ranked[0];
    let selected_by = match ranked.get(1) {
        _ if mode == RoutingMode::Manual => SelectionCode::Assigned,
        None => SelectionCode::OnlyEligible,
        Some((next, _)) => ranking.decisive(&selected_key, next, selected),
    };
    let rule_applied = ranking.prefer_rule(selected).map(|rule| rule.id.clone());
    reasons.push(format!(
        "selected agent {} ({}): {} [{}]",
        selected.agent_id,
        selected.runtime_id,
        ranking.why(selected),
        selected_by.as_str()
    ));
    let chain = policy.fallbacks.of(&selected.runtime_id);
    let mut fallbacks: Vec<(usize, &Candidate)> = ranked[1..]
        .iter()
        .enumerate()
        .map(|(position, (_, candidate))| (position, *candidate))
        .collect();
    fallbacks.sort_by_key(|(position, candidate)| {
        (
            chain
                .iter()
                .position(|runtime| *runtime == candidate.runtime_id)
                .unwrap_or(chain.len()),
            *position,
        )
    });
    if !fallbacks.is_empty() {
        reasons.push(format!(
            "{} fallback(s), in order{}",
            fallbacks.len(),
            if chain.is_empty() {
                String::new()
            } else {
                format!(
                    ", the configured fallbacks of {} first",
                    selected.runtime_id
                )
            }
        ));
    }
    route(
        Some((RouteChoice::of(selected), selected_by)),
        fallbacks
            .into_iter()
            .map(|(_, candidate)| RouteChoice::of(candidate))
            .collect(),
        rule_applied,
        reasons,
    )
}

/// Whether `candidate`, read again right before its claim, may still take
/// `task` under the decision's `mode` (ADR 0029): the hard filters of
/// [`decide`] without the two of the round (taken in it, runtime at its
/// ceiling), which the round and the Orchestrator apply themselves. `Some`
/// says why it no longer may; the claim is then refused, never moved to
/// another Agent.
pub fn recheck(
    task: &Task,
    candidate: &Candidate,
    mode: RoutingMode,
    policy: &RoutingPolicy,
) -> Option<Exclusion> {
    exclusion(
        task,
        candidate,
        mode,
        policy,
        &HashSet::new(),
        &HashSet::new(),
    )
}

/// The first hard filter `candidate` fails, if any.
fn exclusion(
    task: &Task,
    candidate: &Candidate,
    mode: RoutingMode,
    policy: &RoutingPolicy,
    taken: &HashSet<AgentId>,
    full_runtimes: &HashSet<RuntimeId>,
) -> Option<Exclusion> {
    let excluded = |code: ExclusionCode, message: String, rule: Option<String>| {
        Some(Exclusion {
            agent_id: candidate.agent_id.clone(),
            runtime_id: candidate.runtime_id.clone(),
            code,
            message,
            rule,
            missing: Vec::new(),
        })
    };
    if mode == RoutingMode::Manual
        && task
            .assigned_agent_id()
            .is_none_or(|assigned| *assigned != candidate.agent_id)
    {
        return excluded(
            ExclusionCode::NotAssigned,
            "manual routing: not the agent the task is assigned to".to_owned(),
            None,
        );
    }
    if candidate.project_id != *task.project_id() {
        return excluded(
            ExclusionCode::OtherProject,
            "it belongs to another project".to_owned(),
            None,
        );
    }
    if !candidate.runtime_registered {
        return excluded(
            ExclusionCode::RuntimeMissing,
            format!("runtime {} is not registered", candidate.runtime_id),
            None,
        );
    }
    if let Some(problem) = &candidate.runtime_unavailable {
        return excluded(
            ExclusionCode::RuntimeUnavailable,
            format!(
                "runtime {} is unavailable ({problem})",
                candidate.runtime_id
            ),
            None,
        );
    }
    if task
        .fallback()
        .is_some_and(|fallback| fallback.avoid_runtimes.contains(&candidate.runtime_id))
    {
        return excluded(
            ExclusionCode::FallbackAvoided,
            format!(
                "runtime {} failed this task on a limit or a credential and has nothing left \
                 to try",
                candidate.runtime_id
            ),
            None,
        );
    }
    let missing = candidate.missing_capabilities(task);
    if !missing.is_empty() {
        return excluded(
            ExclusionCode::CapabilityMissing,
            format!(
                "runtime {} does not declare {}",
                candidate.runtime_id,
                missing.join(", ")
            ),
            None,
        )
        .map(|exclusion| Exclusion {
            missing,
            ..exclusion
        });
    }
    if let Some(rule) = policy
        .rules
        .iter()
        .find(|rule| rule.effect != RuleEffect::Prefer && rule.matches(task.task_type(), candidate))
        && rule.effect == RuleEffect::Deny
    {
        return excluded(
            ExclusionCode::DeniedByRule,
            format!("denied by rule {}", rule.id),
            Some(rule.id.clone()),
        );
    }
    if !candidate.available() {
        let state = if candidate.state == AgentState::Ready {
            "busy with another turn".to_owned()
        } else {
            candidate.state.as_str().to_owned()
        };
        return excluded(
            ExclusionCode::AgentUnavailable,
            format!("not available ({state})"),
            None,
        );
    }
    if taken.contains(&candidate.agent_id) {
        return excluded(
            ExclusionCode::TakenThisRound,
            "another task took it in this round".to_owned(),
            None,
        );
    }
    if full_runtimes.contains(&candidate.runtime_id) {
        return excluded(
            ExclusionCode::RuntimeAtLimit,
            format!(
                "runtime {} runs the most tasks at once",
                candidate.runtime_id
            ),
            None,
        );
    }
    None
}

/// Where an eligible Agent stands in one decision; smaller goes first, the
/// fields compared in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    /// After a limit with another model left: not the Agent that stays.
    moved: bool,
    tried: bool,
    fallback: usize,
    prefer: usize,
    not_preferred: bool,
    load: usize,
    /// `None`, never ran an attempt, goes first.
    last_started: Option<Timestamp>,
    index: usize,
}

/// The order of the eligible Agents of one decision.
struct Ranking<'a> {
    task_type: TaskType,
    mode: RoutingMode,
    policy: &'a RoutingPolicy,
    /// Agents whose attempt of this Task failed or crashed.
    tried: HashSet<&'a AgentId>,
    /// The fallbacks of the runtime of the latest failed attempt.
    chain: &'a [RuntimeId],
    /// Working Agents per runtime, over every candidate.
    load: BTreeMap<&'a RuntimeId, usize>,
    last_started: &'a HashMap<AgentId, Timestamp>,
    /// The Agent a fallback keeps the Task on, to switch its model.
    stay: Option<&'a AgentId>,
}

impl<'a> Ranking<'a> {
    fn new(
        task: &'a Task,
        executions: &[&'a Execution],
        candidates: &'a [Candidate],
        policy: &'a RoutingPolicy,
        mode: RoutingMode,
        taken: &HashSet<AgentId>,
        last_started: &'a HashMap<AgentId, Timestamp>,
    ) -> Self {
        let failed: Vec<&Execution> = executions
            .iter()
            .copied()
            .filter(|execution| execution.is_failure())
            .collect();
        // A runtime's load is what runs on it now or starts in this round:
        // its `BUSY` Agents, the `READY` ones in a turn, and the ones another
        // Task of the round took (still `READY` in this snapshot).
        let mut load = BTreeMap::new();
        for candidate in candidates.iter().filter(|candidate| {
            candidate.state == AgentState::Busy
                || (candidate.state == AgentState::Ready && !candidate.idle)
                || taken.contains(&candidate.agent_id)
        }) {
            *load.entry(&candidate.runtime_id).or_insert(0) += 1;
        }
        Self {
            task_type: task.task_type(),
            mode,
            policy,
            tried: failed.iter().map(|attempt| attempt.agent_id()).collect(),
            chain: failed
                .last()
                .map_or(&[], |attempt| policy.fallbacks.of(attempt.runtime_id())),
            load,
            last_started,
            stay: task
                .fallback()
                .and_then(|fallback| fallback.agent_id.as_ref()),
        }
    }

    fn key(&self, candidate: &Candidate, index: usize) -> Key {
        let tried = self.tried.contains(&candidate.agent_id);
        let fallback = if tried || self.chain.is_empty() {
            0
        } else {
            self.chain
                .iter()
                .position(|runtime| *runtime == candidate.runtime_id)
                .unwrap_or(self.chain.len())
        };
        let not_preferred = self
            .policy
            .preferred_runtime
            .as_ref()
            .is_none_or(|runtime| *runtime != candidate.runtime_id);
        let prefer = match self.mode {
            RoutingMode::Policy => self.prefer_index(candidate).unwrap_or(usize::MAX),
            RoutingMode::Auto | RoutingMode::Manual => 0,
        };
        let (load, last_started) = match self.mode {
            RoutingMode::Policy | RoutingMode::Auto => {
                (self.load_of(candidate), self.last_started_of(candidate))
            }
            RoutingMode::Manual => (0, None),
        };
        Key {
            moved: self.stay.is_some_and(|stay| *stay != candidate.agent_id),
            tried,
            fallback,
            prefer,
            not_preferred,
            load,
            last_started,
            index,
        }
    }

    /// The criterion that put `selected` (at `first`) before the Agent at
    /// `next`: the first field of their keys that differs.
    fn decisive(&self, first: &Key, next: &Key, selected: &Candidate) -> SelectionCode {
        if first.moved != next.moved {
            SelectionCode::FallbackModel
        } else if first.tried != next.tried || first.fallback != next.fallback {
            if self.chain.contains(&selected.runtime_id) {
                SelectionCode::FallbackAfterFailure
            } else {
                SelectionCode::UntriedAfterFailure
            }
        } else if first.prefer != next.prefer {
            SelectionCode::PreferredByRule
        } else if first.not_preferred != next.not_preferred {
            SelectionCode::PreferredRuntime
        } else if first.load != next.load {
            SelectionCode::LeastLoaded
        } else if first.last_started != next.last_started {
            SelectionCode::LeastRecentlyUsed
        } else {
            SelectionCode::CreationOrder
        }
    }

    fn last_started_of(&self, candidate: &Candidate) -> Option<Timestamp> {
        self.last_started.get(&candidate.agent_id).copied()
    }

    fn prefer_index(&self, candidate: &Candidate) -> Option<usize> {
        self.policy
            .rules
            .iter()
            .filter(|rule| rule.effect == RuleEffect::Prefer)
            .position(|rule| rule.matches(self.task_type, candidate))
    }

    fn prefer_rule(&self, candidate: &Candidate) -> Option<&'a RoutingRule> {
        if self.mode != RoutingMode::Policy {
            return None;
        }
        self.policy
            .rules
            .iter()
            .filter(|rule| rule.effect == RuleEffect::Prefer)
            .find(|rule| rule.matches(self.task_type, candidate))
    }

    fn load_of(&self, candidate: &Candidate) -> usize {
        self.load.get(&candidate.runtime_id).copied().unwrap_or(0)
    }

    /// Why the selected Agent went first, for the decision's reasons.
    fn why(&self, selected: &Candidate) -> String {
        let mut why = Vec::new();
        if self.mode == RoutingMode::Manual {
            why.push("the agent the task is assigned to".to_owned());
        }
        if self.stay == Some(&selected.agent_id) {
            why.push("kept after a limit to run on another model of its runtime".to_owned());
        }
        if !self.tried.is_empty() && !self.tried.contains(&selected.agent_id) {
            why.push(
                if self.chain.contains(&selected.runtime_id) {
                    "a configured fallback after a failed attempt"
                } else {
                    "not tried by a failed attempt"
                }
                .to_owned(),
            );
        }
        if let Some(rule) = self.prefer_rule(selected) {
            why.push(format!("preferred by rule {}", rule.id));
        }
        if self.mode != RoutingMode::Manual
            && self.policy.preferred_runtime.as_ref() == Some(&selected.runtime_id)
        {
            why.push(format!(
                "the runtime the routing behavior prefers for {} tasks",
                self.task_type.as_str()
            ));
        }
        if self.mode != RoutingMode::Manual {
            why.push(format!(
                "{} working agent(s) on its runtime",
                self.load_of(selected)
            ));
            why.push(match self.last_started_of(selected) {
                Some(at) => format!("its last attempt started at {}", at.to_rfc3339()),
                None => "it has not run an attempt yet".to_owned(),
            });
        }
        if why.is_empty() {
            why.push("the first eligible agent".to_owned());
        }
        why.join("; ")
    }
}

#[cfg(test)]
pub(crate) mod tests;
