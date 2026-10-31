//! Scheduler of the Task graph (sprint session 07, ADR 0023). For every Task
//! of every Objective it gives one typed decision: start it now on an Agent,
//! let it wait and say why, or nothing left to decide. A Task goes to the
//! Router only when it is `READY`, past its backoff, and every Task it
//! depends on is `COMPLETED`, which takes evidence (ADR 0020). The due Tasks
//! go in a fixed order: the priority as a credit of waiting time, then the
//! age, then the id. It reads the stored Objectives, what the Application
//! knows of the Agents, and `now`: no I/O, no lock, no clock of its own and
//! no randomness, so the same facts always give the same decisions. The graph
//! was validated when the Objective was created (keys, no cycle) and is only
//! read here; the Orchestrator still owns every transition, and the
//! Application starts what this decides.

use std::collections::{HashMap, HashSet};

use crate::handoff;
use crate::ids::{AgentId, CorrelationId, ProjectId, RuntimeId, TaskId};
use crate::lifecycle::AgentState;
use crate::model_routing;
use crate::orchestrator::VERIFICATION_CAUSE_PREFIX;
use crate::routing::{
    self, Exclusion, ExclusionCode, Route, RouteRequest, RoutingMode, RoutingPolicy,
};
use crate::task::{Cause, Objective, REQUIRED_CAPABILITY, Task, TaskState};
use crate::time::Timestamp;
use crate::workspace;

/// The waiting time one level of priority is worth (ADR 0023): a Task goes
/// before one of a higher level once it has been ready longer by this much
/// per level between them. A `low` Task ready for 10 min passes a `high` one
/// that just became ready, so no stream of higher Tasks starves it.
pub const PRIORITY_CREDIT_MILLIS: i64 = 5 * 60 * 1_000;

/// The ceilings of Tasks running at once (ADR 0024): in all, in one project,
/// on one runtime. A running Task holds its place until its Execution ends,
/// so the Executions are the reservations and nothing else counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParallelLimits {
    /// `orchestrator.max_parallel_tasks`.
    pub tasks: usize,
    /// `orchestrator.max_parallel_tasks_per_project`; `None`: only `tasks`.
    pub per_project: Option<usize>,
    /// `orchestrator.max_parallel_tasks_per_runtime`; `None`: only `tasks`.
    pub per_runtime: Option<usize>,
}

impl ParallelLimits {
    /// No ceiling: an Orchestrator nobody configured.
    pub const UNLIMITED: Self = Self::tasks(usize::MAX);

    /// Only the ceiling over every Task.
    pub const fn tasks(tasks: usize) -> Self {
        Self {
            tasks,
            per_project: None,
            per_runtime: None,
        }
    }
}

/// The Tasks `RUNNING` now: in all, by project, and by the runtime of their
/// running Execution. What the scheduler and the Orchestrator count against
/// the [`ParallelLimits`], from the stored Objectives.
#[derive(Debug, Default)]
pub(crate) struct Load {
    total: usize,
    projects: HashMap<ProjectId, usize>,
    runtimes: HashMap<RuntimeId, usize>,
}

impl Load {
    pub(crate) fn of(objectives: &[Objective]) -> Self {
        let mut load = Self::default();
        for objective in objectives {
            for task in objective.tasks() {
                if task.status() == TaskState::Running {
                    let runtime_id = objective
                        .running_execution(task.task_id())
                        .map(|execution| execution.runtime_id());
                    load.add(task.project_id(), runtime_id);
                }
            }
        }
        load
    }

    fn add(&mut self, project_id: &ProjectId, runtime_id: Option<&RuntimeId>) {
        self.total += 1;
        *self.projects.entry(project_id.clone()).or_default() += 1;
        if let Some(runtime_id) = runtime_id {
            *self.runtimes.entry(runtime_id.clone()).or_default() += 1;
        }
    }

    /// Why one more Task of `project_id` on `runtime_id` would pass a
    /// ceiling, the widest first; `None` when it fits.
    pub(crate) fn refusal(
        &self,
        limits: &ParallelLimits,
        project_id: &ProjectId,
        runtime_id: &RuntimeId,
    ) -> Option<WaitReason> {
        if self.total >= limits.tasks {
            return Some(WaitReason::ParallelLimit {
                limit: limits.tasks,
            });
        }
        if let Some(limit) = limits.per_project
            && self.projects.get(project_id).copied().unwrap_or(0) >= limit
        {
            return Some(WaitReason::ProjectLimit { limit });
        }
        match limits.per_runtime {
            Some(limit) if self.on(runtime_id) >= limit => Some(WaitReason::RuntimeLimit {
                runtime_id: runtime_id.clone(),
                limit,
            }),
            _ => None,
        }
    }

    fn on(&self, runtime_id: &RuntimeId) -> usize {
        self.runtimes.get(runtime_id).copied().unwrap_or(0)
    }

    /// The runtimes at their ceiling: the Router takes none of their Agents.
    fn full_runtimes(&self, limits: &ParallelLimits) -> HashSet<RuntimeId> {
        let Some(limit) = limits.per_runtime else {
            return HashSet::new();
        };
        self.runtimes
            .iter()
            .filter(|&(_, running)| *running >= limit)
            .map(|(runtime_id, _)| runtime_id.clone())
            .collect()
    }
}

/// What the dispatch rule knows about an Agent. The Application layer reads it
/// from the Agent Manager, the Session registry and the runtime registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub agent_id: AgentId,
    pub project_id: crate::ids::ProjectId,
    pub runtime_id: RuntimeId,
    pub state: AgentState,
    /// What its runtime declares; a terminal Agent declares only what a task
    /// typed into its terminal can honour, with `turn_completion` coming from
    /// the quiet period of its terminal (ADR 0032).
    pub capabilities: Vec<&'static str>,
    /// Its Session is `ACTIVE` with no attempt bound and no turn running.
    pub idle: bool,
    /// An adapter is registered for its runtime.
    pub runtime_registered: bool,
    /// Why its runtime's last health check said it cannot run; `None` when
    /// it can, or its health is not known yet.
    pub runtime_unavailable: Option<String>,
}

impl Candidate {
    /// Whether the Agent could ever run `task`: same project, and a runtime
    /// that reports the end of a turn and declares every requirement of the
    /// Task.
    pub fn eligible_for(&self, task: &Task) -> bool {
        self.project_id == *task.project_id() && self.missing_capabilities(task).is_empty()
    }

    /// What `task` needs that its runtime does not declare: `turn_completion`,
    /// the Task's requirements, when it depends on other Tasks, the handoff of
    /// their results (`context_handoff`, S10) and, when it names a model, a
    /// switch to it (`model_switching`, S13.1).
    pub fn missing_capabilities(&self, task: &Task) -> Vec<String> {
        std::iter::once(REQUIRED_CAPABILITY)
            .chain(task.requirements().iter().map(String::as_str))
            .chain((!task.dependencies().is_empty()).then_some(handoff::CAPABILITY))
            .chain(task.model().map(|_| model_routing::MODEL_SWITCHING))
            .filter(|required| !self.capabilities.contains(required))
            .map(str::to_owned)
            .collect()
    }

    /// Whether it can take an attempt now.
    pub fn available(&self) -> bool {
        self.state == AgentState::Ready && self.idle
    }
}

/// A Task to start now, on the Agent the Router chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    pub task_id: TaskId,
    pub agent_id: AgentId,
    /// The Router's decision that chose `agent_id`.
    pub route: Route,
}

/// What the scheduler decided for one Task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Eligible: start an attempt now.
    Dispatch(Assignment),
    /// Not now: a dependency, its backoff, a capable or free Agent, the
    /// parallel limit, a lease on its paths, or a person (`BLOCKED`).
    Wait(WaitReason),
    /// An attempt of it runs.
    Running,
    /// `COMPLETED`: its dependents may run.
    Completed,
    /// A terminal failure: `FAILED` or `CANCELLED`, never to run again. The
    /// Orchestrator already ended its dependents the same way (ADR 0011).
    Ended { cause: Cause },
}

/// One decision of a round of the scheduler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDecision {
    pub task_id: TaskId,
    pub decision: Decision,
    /// The round that decided it: the dispatcher's, or the read's.
    pub correlation_id: CorrelationId,
    /// The Router's decision behind a `Wait`, when it was asked: which
    /// Agents it excluded and why (ADR 0029). A `Dispatch` carries its own
    /// in the [`Assignment`].
    pub route: Option<Route>,
}

/// The decision for every Task of `objectives`: first the due Tasks whose
/// dependencies are all `COMPLETED`, in the order they were offered to the
/// Router, then every other Task as stored. The Router (TODO S12) chooses
/// the Agent of each, one Task per Agent and none on a runtime at its
/// ceiling, while the Tasks that run and those started in this round stay
/// within `limits`; a Task it finds no Agent for waits and never holds up
/// the ones after it. A Task whose `paths` overlap those of a running Task,
/// or of one this round starts, waits for that lease without asking the
/// Router (ADR 0027). No spawn.
///
/// `policy` is the routing policy of a Task, resolved from the behaviors of
/// its project (mode, rules, fallbacks and the preferred runtime of TODO
/// 11.3, which never excludes anyone).
pub fn schedule(
    objectives: &[Objective],
    candidates: &[Candidate],
    limits: &ParallelLimits,
    now: Timestamp,
    policy: impl Fn(&Task) -> RoutingPolicy,
    correlation_id: &CorrelationId,
) -> Vec<TaskDecision> {
    let mut due: Vec<(&Objective, &Task)> = Vec::new();
    let mut others = Vec::new();
    for objective in objectives {
        for task in objective.tasks() {
            match standing(objective, task, now) {
                Some(decision) => others.push((task.task_id().clone(), decision)),
                None => due.push((objective, task)),
            }
        }
    }
    due.sort_by_key(|&(_, task)| queue_key(task));
    let mut load = Load::of(objectives);
    let last_started = last_started(objectives);
    let mut taken: HashSet<AgentId> = HashSet::new();
    // The Tasks with a write scope this round starts: they hold their lease
    // from now on (ADR 0027).
    let mut leasing: Vec<&Task> = Vec::new();
    let mut decided = Vec::with_capacity(due.len() + others.len());
    for (objective, task) in due {
        if let Some((holder, path)) =
            lease_holder(objectives, task).or_else(|| holder(leasing.iter().copied(), task))
        {
            decided.push((
                task.task_id().clone(),
                Decision::Wait(WaitReason::PathsLeased {
                    task_id: holder.task_id().clone(),
                    path: path.to_owned(),
                }),
                None,
            ));
            continue;
        }
        let route = routing::decide(&RouteRequest {
            task,
            executions: &objective.executions_of(task.task_id()),
            candidates,
            policy: &policy(task),
            taken: &taken,
            full_runtimes: &load.full_runtimes(limits),
            last_started: &last_started,
        });
        let selected = route.selected.clone();
        let (decision, route) = match selected {
            None => (
                Decision::Wait(not_routed(task, candidates, &route, limits)),
                Some(route),
            ),
            Some(choice) => match load.refusal(limits, task.project_id(), &choice.runtime_id) {
                Some(reason) => (Decision::Wait(reason), Some(route)),
                None => {
                    taken.insert(choice.agent_id.clone());
                    load.add(task.project_id(), Some(&choice.runtime_id));
                    if !task.paths().is_empty() {
                        leasing.push(task);
                    }
                    let assignment = Assignment {
                        task_id: task.task_id().clone(),
                        agent_id: choice.agent_id,
                        route,
                    };
                    (Decision::Dispatch(assignment), None)
                }
            },
        };
        decided.push((task.task_id().clone(), decision, route));
    }
    decided
        .into_iter()
        .chain(
            others
                .into_iter()
                .map(|(task_id, decision)| (task_id, decision, None)),
        )
        .map(|(task_id, decision, route)| TaskDecision {
            task_id,
            decision,
            correlation_id: correlation_id.clone(),
            route,
        })
        .collect()
}

/// When each Agent's latest attempt started, over every Execution: the
/// fairness of the Router (ADR 0029), from stored instants only.
fn last_started(objectives: &[Objective]) -> HashMap<AgentId, Timestamp> {
    let mut latest: HashMap<AgentId, Timestamp> = HashMap::new();
    for execution in objectives.iter().flat_map(Objective::executions) {
        latest
            .entry(execution.agent_id().clone())
            .and_modify(|at| *at = (*at).max(execution.started_at()))
            .or_insert(execution.started_at());
    }
    latest
}

/// The `RUNNING` Task of `task`'s project whose lease its write scope
/// overlaps, with the path of that lease it meets (ADR 0027); `None` for a
/// Task that declares no `paths`. The running Execution is the lease, so the
/// end of every attempt, and the boot recovery that ends them, release it.
pub(crate) fn lease_holder<'a>(
    objectives: &'a [Objective],
    task: &Task,
) -> Option<(&'a Task, &'a str)> {
    holder(
        objectives
            .iter()
            .flat_map(Objective::tasks)
            .filter(|held| held.status() == TaskState::Running),
        task,
    )
}

/// The first of `held`, another Task of `task`'s project, whose `paths`
/// overlap `task`'s, and the path of its that overlaps.
fn holder<'a>(
    held: impl IntoIterator<Item = &'a Task>,
    task: &Task,
) -> Option<(&'a Task, &'a str)> {
    if task.paths().is_empty() {
        return None;
    }
    held.into_iter()
        .filter(|held| held.project_id() == task.project_id() && held.task_id() != task.task_id())
        .find_map(|held| {
            workspace::overlapping(held.paths(), task.paths()).map(|path| (held, path))
        })
}

/// Whether every Task `task` depends on is `COMPLETED` (with evidence, ADR
/// 0020): only then may it start.
pub(crate) fn dependencies_completed(objective: &Objective, task: &Task) -> bool {
    task.dependencies().iter().all(|dependency| {
        objective
            .task(dependency)
            .is_some_and(|dependency| dependency.status() == TaskState::Completed)
    })
}

/// The decision of a Task the Router is not asked about; `None` for a due
/// Task whose dependencies are all `COMPLETED`.
fn standing(objective: &Objective, task: &Task, now: Timestamp) -> Option<Decision> {
    match task.status() {
        TaskState::Created | TaskState::Ready => {}
        TaskState::Running => return Some(Decision::Running),
        TaskState::Completed => return Some(Decision::Completed),
        TaskState::Failed | TaskState::Cancelled => {
            return Some(Decision::Ended {
                cause: task.cause().cloned().unwrap_or_else(|| {
                    Cause::new(
                        "task.ended",
                        format!("The task is {}", task.status().as_str()),
                    )
                }),
            });
        }
        TaskState::Blocked => {
            return Some(Decision::Wait(WaitReason::Blocked {
                cause: task
                    .cause()
                    .cloned()
                    .unwrap_or_else(|| Cause::new("task.blocked", "The task is blocked")),
            }));
        }
    }
    // A person paused the Objective: nothing of it starts, whatever else
    // holds the Task (S15, ADR 0033). The Task keeps its own state.
    if objective.flow().is_paused() {
        return Some(Decision::Wait(WaitReason::Paused));
    }
    // A `READY` Task is checked too: the Orchestrator makes it `READY` only
    // once its dependencies completed, and the scheduler does not take that
    // on trust.
    if task.status() == TaskState::Created || !dependencies_completed(objective, task) {
        return Some(Decision::Wait(dependency_wait(objective, task)));
    }
    task.not_before()
        .filter(|until| *until > now)
        .map(|until| Decision::Wait(WaitReason::Backoff { until }))
}

/// What a Task waits for among the Tasks it depends on: the first `BLOCKED`
/// one, which only a person moves (ADR 0020: no cascade), or how many have
/// not completed.
fn dependency_wait(objective: &Objective, task: &Task) -> WaitReason {
    let pending: Vec<Option<&Task>> = task
        .dependencies()
        .iter()
        .map(|dependency| objective.task(dependency))
        .filter(|dependency| dependency.is_none_or(|d| d.status() != TaskState::Completed))
        .collect();
    match pending
        .iter()
        .flatten()
        .find(|dependency| dependency.status() == TaskState::Blocked)
    {
        Some(blocked) => WaitReason::DependencyBlocked {
            task_id: blocked.task_id().clone(),
            title: blocked.title().to_owned(),
        },
        None => WaitReason::Dependencies {
            pending: pending.len(),
        },
    }
}

/// The place of a due Task in the queue (ADR 0023): when it became ready,
/// moved earlier by the credit of its priority, then when it was created,
/// then its id. A `READY` Task changes only by leaving `READY`, so its
/// `updated_at` is when it became `READY`; after a failure it is ready once
/// its backoff ends. Only stored instants count, so the place of a waiting
/// Task never moves, and `now` is not part of it.
fn queue_key(task: &Task) -> (i64, Timestamp, &str) {
    let ready_since = task
        .not_before()
        .map_or(task.updated_at(), |at| at.max(task.updated_at()));
    (
        ready_since.as_unix_millis() - i64::from(task.priority().rank()) * PRIORITY_CREDIT_MILLIS,
        task.created_at(),
        task.task_id().as_str(),
    )
}

/// Why a `CREATED`, `READY` or `BLOCKED` Task does not run (TODO 8.5: the
/// reason is visible). The scheduler decides it from the same facts as the
/// dispatch, so it always agrees with what the dispatcher does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitReason {
    /// A person paused its Objective (S15, ADR 0033): it starts once the
    /// Objective is resumed, if nothing else holds it.
    Paused,
    /// Some dependency is not `COMPLETED` yet.
    Dependencies { pending: usize },
    /// A dependency is `BLOCKED`: a person must decide about it first.
    DependencyBlocked { task_id: TaskId, title: String },
    /// A failed attempt is followed by a pause.
    Backoff { until: Timestamp },
    /// `max_parallel_tasks` Tasks run already, or take the free places in
    /// this round.
    ParallelLimit { limit: usize },
    /// As many Tasks of its project run or start as
    /// `max_parallel_tasks_per_project` allows.
    ProjectLimit { limit: usize },
    /// Every Agent that could run it now is on a runtime that runs as many
    /// Tasks as `max_parallel_tasks_per_runtime` allows.
    RuntimeLimit { runtime_id: RuntimeId, limit: usize },
    /// A running Task of the project writes `path`, which its own `paths`
    /// overlap (ADR 0027): it starts once that attempt ends.
    PathsLeased { task_id: TaskId, path: String },
    /// The assigned Agent does not exist any more.
    AssignedAgentMissing { agent_id: AgentId },
    /// The assigned Agent can never run it (another project, terminal mode, a
    /// runtime without a requirement or without turn completion).
    AssignedAgentIneligible { agent_id: AgentId },
    /// The assigned Agent is not `READY`, or its Session is busy.
    AgentUnavailable {
        agent_id: AgentId,
        state: AgentState,
    },
    /// No Agent of the project could ever run it.
    NoEligibleAgent,
    /// Eligible Agents exist, none is `READY` and free.
    NoAvailableAgent,
    /// The Router excludes every Agent for a reason the user can change (a
    /// `deny` rule, an unavailable runtime, manual routing without an
    /// assigned Agent): its explanation.
    NotRoutable { reason: String },
    /// `BLOCKED` (ADR 0020): a person must approve, retry or cancel it.
    Blocked { cause: Cause },
}

impl WaitReason {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Paused => "waiting.objective_paused",
            Self::Dependencies { .. } => "waiting.dependencies",
            Self::DependencyBlocked { .. } => "waiting.dependency_blocked",
            Self::Backoff { .. } => "waiting.retry_backoff",
            Self::ParallelLimit { .. } => "waiting.parallel_limit",
            Self::ProjectLimit { .. } => "waiting.project_limit",
            Self::RuntimeLimit { .. } => "waiting.runtime_limit",
            Self::PathsLeased { .. } => "waiting.paths_leased",
            Self::AssignedAgentMissing { .. } => "waiting.assigned_agent_missing",
            Self::AssignedAgentIneligible { .. } => "waiting.assigned_agent_ineligible",
            Self::AgentUnavailable { .. } => "waiting.agent_unavailable",
            Self::NoEligibleAgent => "waiting.no_eligible_agent",
            Self::NoAvailableAgent => "waiting.no_available_agent",
            Self::NotRoutable { .. } => "waiting.not_routable",
            Self::Blocked { .. } => "waiting.blocked",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Paused => {
                "Its objective is paused: nothing of it starts until a person resumes it".to_owned()
            }
            Self::Dependencies { pending } => {
                format!("Waiting for {pending} task(s) it depends on to complete")
            }
            Self::DependencyBlocked { task_id, title } => format!(
                "Waiting for \"{title}\" ({task_id}), a task it depends on that is BLOCKED: a person must decide about it first"
            ),
            Self::Backoff { until } => {
                format!("Waiting to retry after a failure, until {}", until.to_rfc3339())
            }
            Self::ParallelLimit { limit } => {
                format!("{limit} task(s) already run or are starting, the most at once (orchestrator.max_parallel_tasks)")
            }
            Self::ProjectLimit { limit } => {
                format!("{limit} task(s) of this project already run or are starting, the most at once (orchestrator.max_parallel_tasks_per_project)")
            }
            Self::RuntimeLimit { runtime_id, limit } => {
                format!("Runtime {runtime_id} already runs {limit} task(s) or is starting them, the most at once (orchestrator.max_parallel_tasks_per_runtime)")
            }
            Self::PathsLeased { task_id, path } => format!(
                "Waiting for task {task_id}, which writes \"{path}\" (a path its own paths overlap), to end its attempt"
            ),
            Self::AssignedAgentMissing { agent_id } => {
                format!("Its assigned agent {agent_id} no longer exists; cancel the task")
            }
            Self::AssignedAgentIneligible { agent_id } => format!(
                "Its assigned agent {agent_id} cannot run it (another project, terminal mode, or a runtime without what the task requires)"
            ),
            Self::AgentUnavailable { agent_id, state } => match state {
                AgentState::Ready => format!("Its agent {agent_id} is still busy with another turn"),
                AgentState::Busy => format!("Its agent {agent_id} is working on another task"),
                other => format!("Its agent {agent_id} is {}; start it", other.as_str()),
            },
            Self::NoEligibleAgent => "No agent of the project can run it: create a structured agent whose runtime reports the end of a turn and declares what the task requires (`context_handoff` for a task that depends on others, `workspace_isolation` for an isolated one)".to_owned(),
            Self::NoAvailableAgent => "No eligible agent is READY and free; start one or wait".to_owned(),
            Self::NotRoutable { reason } => format!("The router finds no agent for it: {reason}"),
            Self::Blocked { cause } => {
                let options = if cause.code.starts_with(VERIFICATION_CAUSE_PREFIX) {
                    "approve it, retry it or cancel it"
                } else {
                    "retry it or cancel it"
                };
                format!("Blocked ({}): {}. A person must decide: {options}", cause.code, cause.message)
            }
        }
    }
}

/// The wait reason of a Task the Router found no Agent for.
fn not_routed(
    task: &Task,
    candidates: &[Candidate],
    route: &Route,
    limits: &ParallelLimits,
) -> WaitReason {
    // An Agent excluded only because its runtime is full would run it now.
    let runtime_limit = |exclusion: &Exclusion| WaitReason::RuntimeLimit {
        runtime_id: exclusion.runtime_id.clone(),
        limit: limits.per_runtime.unwrap_or(0),
    };
    if let Some(agent_id) = task.assigned_agent_id() {
        let Some(candidate) = candidates.iter().find(|c| c.agent_id == *agent_id) else {
            return WaitReason::AssignedAgentMissing {
                agent_id: agent_id.clone(),
            };
        };
        let exclusion = route
            .excluded
            .iter()
            .find(|exclusion| exclusion.agent_id == *agent_id);
        return match exclusion {
            Some(exclusion) if exclusion.code == ExclusionCode::RuntimeAtLimit => {
                runtime_limit(exclusion)
            }
            Some(exclusion) if exclusion.code.is_momentary() => WaitReason::AgentUnavailable {
                agent_id: agent_id.clone(),
                state: candidate.state,
            },
            Some(exclusion)
                if matches!(
                    exclusion.code,
                    ExclusionCode::DeniedByRule | ExclusionCode::RuntimeUnavailable
                ) =>
            {
                WaitReason::NotRoutable {
                    reason: exclusion.message.clone(),
                }
            }
            _ => WaitReason::AssignedAgentIneligible {
                agent_id: agent_id.clone(),
            },
        };
    }
    if route.mode == RoutingMode::Manual {
        return WaitReason::NotRoutable {
            reason: "routing mode is manual and the task names no agent; assign one".to_owned(),
        };
    }
    if let Some(exclusion) = route
        .excluded
        .iter()
        .find(|exclusion| exclusion.code == ExclusionCode::RuntimeAtLimit)
    {
        return runtime_limit(exclusion);
    }
    if route
        .excluded
        .iter()
        .any(|exclusion| exclusion.code.is_momentary())
    {
        return WaitReason::NoAvailableAgent;
    }
    let changeable: Vec<&str> = route
        .excluded
        .iter()
        .filter(|exclusion| {
            matches!(
                exclusion.code,
                ExclusionCode::DeniedByRule | ExclusionCode::RuntimeUnavailable
            )
        })
        .map(|exclusion| exclusion.message.as_str())
        .collect();
    match changeable.first() {
        Some(first) => WaitReason::NotRoutable {
            reason: if changeable.len() > 1 {
                format!("{first} (and {} more)", changeable.len() - 1)
            } else {
                (*first).to_owned()
            },
        },
        None => WaitReason::NoEligibleAgent,
    }
}

#[cfg(test)]
mod tests;
