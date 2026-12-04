//! Plan proposals (S14, ADR 0031; Plan F14): the DAG of Tasks a planner
//! suggests for a goal, kept apart from the Objectives until a person
//! approves it. The planner's text is untrusted data: a proposal is a record
//! that no part of the Core executes, it holds no Agent, model, timeout,
//! command or permission (the files a Task is expected to change only become
//! its lease, ADR 0055), and only [`ProposalLog::approve`], which
//! follows a person's explicit decision, ends in an Objective. Each revision
//! is immutable; editing or rejecting one decides it for good and leaves who,
//! when and why in its [`Resolution`]. [`ProposalLog`] decides every change;
//! the Application resolves the project, checks permissions, persists and
//! creates the Objective.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::error::{CortexError, ErrorCategory};
use crate::ids::{CorrelationId, ObjectiveId, ProjectId, ProposalId};
use crate::planning::ContextPackage;
use crate::task::{ObjectiveDraft, RetryPolicy, TaskDraft, TaskPriority, TaskType, has_control};
use crate::time::Timestamp;
use crate::workspace::WORKSPACE_ISOLATION;

/// Most bytes (UTF-8) of a planner's raw answer; a larger one is refused
/// before it is parsed.
pub const MAX_PLAN_BYTES: usize = 256 * 1024;
/// Most proposals waiting for a person at once: past it, a new one is
/// refused until some are approved, rejected or replaced.
pub const MAX_PENDING: usize = 20;
/// Decided proposals kept for the audit; older ones are dropped at the next
/// write.
pub const MAX_FINISHED_KEPT: usize = 200;
/// Longest reason of a rejection, in characters.
pub const MAX_REASON_CHARS: usize = 500;

/// A planner's own measure of a Task's size. Declarative: it informs the
/// person who reviews the plan and goes no further, so it is not kept by the
/// Task and is no timeout, priority or routing input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Estimate {
    Small,
    Medium,
    Large,
}

impl Estimate {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    pub fn parse(raw: &str, correlation_id: &CorrelationId) -> Result<Self, CortexError> {
        Self::ALL
            .into_iter()
            .find(|estimate| estimate.as_str() == raw)
            .ok_or_else(|| {
                invalid(
                    "validation.invalid_proposal",
                    format!("estimate \"{raw}\" is not one of small, medium, large"),
                    correlation_id,
                )
            })
    }
}

/// Most entries of each list of notes in a plan (requirements, constraints,
/// criteria, ambiguities, decisions, risks, a Task's acceptance criteria).
pub const MAX_NOTES: usize = 12;
/// Longest note, in characters: one line.
pub const MAX_PLAN_NOTE_CHARS: usize = 500;
/// Longest strategy of a plan, in characters.
pub const MAX_STRATEGY_CHARS: usize = 4000;

/// The text of a plan before it is read: what a planner answers and a person
/// edits. Only the fields of `create_objective` a planner may choose, the
/// estimate (ADR 0021, ADR 0031) and, since ADR 0055, the specification,
/// strategy, decisions and risks it reasoned with; a field it does not know
/// is refused. Every field added by ADR 0055 is optional, so an answer of the
/// older shape still reads.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanInput {
    pub title: String,
    pub tasks: Vec<TaskInput>,
    #[serde(default)]
    pub spec: Option<SpecInput>,
    #[serde(default)]
    pub strategy: String,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub risks: Vec<String>,
}

/// The planner's reading of the request (ADR 0055, Task Specification).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecInput {
    #[serde(default)]
    pub objective: String,
    #[serde(default)]
    pub requirements: Vec<String>,
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default)]
    pub done_criteria: Vec<String>,
    pub complexity: Option<String>,
    #[serde(default)]
    pub ambiguities: Vec<String>,
}

/// The Task Specification a plan carries: what the planner understood
/// before splitting the work. Declarative, like the estimate: the person who
/// reviews reads it, the report lists the criteria, nothing routes on it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskSpec {
    pub objective: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done_criteria: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complexity: Option<Estimate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ambiguities: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskInput {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "type")]
    pub task_type: Option<String>,
    pub priority: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub requirements: Vec<String>,
    pub estimate: Option<String>,
    /// The project files the Task is expected to change (ADR 0055): they
    /// become its `paths`, the lease of ADR 0027, when the plan is approved.
    #[serde(default)]
    pub files: Vec<String>,
    /// What must be true when the Task is done, one line each.
    #[serde(default)]
    pub acceptance: Vec<String>,
}

/// One Task of a proposed plan. `key` names it for `depends_on` only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedTask {
    pub key: String,
    pub title: String,
    pub description: String,
    #[serde(rename = "type")]
    pub task_type: TaskType,
    pub priority: TaskPriority,
    pub depends_on: Vec<String>,
    pub requirements: Vec<String>,
    pub estimate: Option<Estimate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acceptance: Vec<String>,
}

/// The content of a proposal: a title and its Tasks, read from a
/// [`PlanInput`] and checked by every rule of `create_objective` before a
/// proposal may hold it, with the reasoning of ADR 0055 when the planner gave
/// it. A plan stored before ADR 0055 reads with that reasoning empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    title: String,
    tasks: Vec<ProposedTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spec: Option<TaskSpec>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    strategy: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    decisions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    risks: Vec<String>,
}

impl Plan {
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn tasks(&self) -> &[ProposedTask] {
        &self.tasks
    }

    pub fn spec(&self) -> Option<&TaskSpec> {
        self.spec.as_ref()
    }

    pub fn strategy(&self) -> &str {
        &self.strategy
    }

    pub fn decisions(&self) -> &[String] {
        &self.decisions
    }

    pub fn risks(&self) -> &[String] {
        &self.risks
    }

    /// Waves, parallelism, critical path and file conflicts of the plan's
    /// Tasks (ADR 0055), computed on each read so it never drifts.
    pub fn graph(&self) -> crate::planning::TaskGraph {
        crate::planning::TaskGraph::of(&self.tasks)
    }

    /// Reads a planner's raw answer (ADR 0021, ADR 0031): one JSON object and
    /// nothing else, whitespace aside, of at most [`MAX_PLAN_BYTES`]. Text
    /// around it, a field it does not know, a wrong type or a requirement of
    /// `workspace_isolation` is `planner.invalid_plan`: where a Task writes is
    /// not the planner's to choose. The rules of creation are
    /// [`Plan::validate`]'s.
    pub fn parse(raw: &str, correlation_id: &CorrelationId) -> Result<Self, CortexError> {
        let refuse = |problem: String| {
            CortexError::new(
                "planner.invalid_plan",
                ErrorCategory::Integration,
                format!("The planner's answer is not a plan: {problem}"),
                correlation_id,
            )
            .with_remediation("Plan again, or list the tasks yourself in create_objective.")
        };
        if raw.len() > MAX_PLAN_BYTES {
            return Err(refuse(format!(
                "it has {} bytes; the most is {MAX_PLAN_BYTES}",
                raw.len()
            )));
        }
        let input: PlanInput =
            serde_json::from_str(raw).map_err(|error| refuse(error.to_string()))?;
        if let Some(task) = input.tasks.iter().find(|task| {
            task.requirements
                .iter()
                .any(|name| name == WORKSPACE_ISOLATION)
        }) {
            return Err(refuse(format!(
                "task \"{}\" asks for {WORKSPACE_ISOLATION}, which a person decides",
                task.key
            )));
        }
        Self::from_input(input, correlation_id)
    }

    /// Reads the text of a plan, from a planner or a person: the type,
    /// priority and estimate of each Task must be known names.
    pub fn from_input(
        input: PlanInput,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        let mut tasks = Vec::with_capacity(input.tasks.len());
        for task in input.tasks {
            tasks.push(ProposedTask {
                task_type: task
                    .task_type
                    .as_deref()
                    .map(|raw| TaskType::parse(raw, correlation_id))
                    .transpose()?
                    .unwrap_or_default(),
                priority: task
                    .priority
                    .as_deref()
                    .map(|raw| TaskPriority::parse(raw, correlation_id))
                    .transpose()?
                    .unwrap_or_default(),
                estimate: task
                    .estimate
                    .as_deref()
                    .map(|raw| Estimate::parse(raw, correlation_id))
                    .transpose()?,
                key: task.key,
                title: task.title,
                description: task.description,
                depends_on: task.depends_on,
                requirements: task.requirements,
                files: task.files,
                acceptance: task.acceptance,
            });
        }
        let spec = input
            .spec
            .map(|spec| {
                Ok::<_, CortexError>(TaskSpec {
                    complexity: spec
                        .complexity
                        .as_deref()
                        .map(|raw| Estimate::parse(raw, correlation_id))
                        .transpose()?,
                    objective: spec.objective,
                    requirements: spec.requirements,
                    constraints: spec.constraints,
                    done_criteria: spec.done_criteria,
                    ambiguities: spec.ambiguities,
                })
            })
            .transpose()?;
        Ok(Self {
            title: input.title,
            tasks,
            spec,
            strategy: input.strategy,
            decisions: input.decisions,
            risks: input.risks,
        })
    }

    /// The draft `create_objective` takes: no Agent, model or timeout, the
    /// default retry policy (the behaviors apply when it is created). The
    /// files a Task is expected to change become its `paths`, the lease of
    /// ADR 0027, so two Tasks that may run at once never write the same file
    /// together (ADR 0055); the lease only makes one wait, it grants nothing.
    /// The Agent's own context is its description, with the Task's
    /// acceptance criteria and files and the plan's constraints and decisions
    /// written after it. The estimate stays behind.
    pub fn draft(&self, project_id: ProjectId) -> ObjectiveDraft {
        ObjectiveDraft {
            project_id,
            title: self.title.clone(),
            tasks: self
                .tasks
                .iter()
                .map(|task| TaskDraft {
                    key: task.key.clone(),
                    title: task.title.clone(),
                    description: self.task_context(task),
                    task_type: task.task_type,
                    priority: task.priority,
                    depends_on: task.depends_on.clone(),
                    assigned_agent_id: None,
                    requirements: task.requirements.clone(),
                    outputs: Vec::new(),
                    paths: task.files.clone(),
                    timeout_secs: None,
                    model: None,
                    retry_policy: RetryPolicy::default(),
                })
                .collect(),
            origin: None,
        }
    }

    /// What the Agent of `task` reads: its description, then only the parts
    /// of the plan that bind it. A plan without them gives the description
    /// unchanged, as before ADR 0055.
    fn task_context(&self, task: &ProposedTask) -> String {
        let mut text = task.description.clone();
        let mut section = |heading: &str, lines: &[String]| {
            if lines.is_empty() {
                return;
            }
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(heading);
            for line in lines {
                text.push_str("\n- ");
                text.push_str(line);
            }
        };
        section("Acceptance criteria:", &task.acceptance);
        section(
            "Files this task is expected to change (another task writing them waits):",
            &task.files,
        );
        if let Some(spec) = &self.spec {
            section("Constraints of the objective:", &spec.constraints);
        }
        section("Decisions of the plan:", &self.decisions);
        text
    }

    /// Checks the plan by every rule of `create_objective`: title, 1 to
    /// `MAX_TASKS_PER_OBJECTIVE` Tasks, unique keys, dependencies inside the
    /// plan, no cycle, field sizes, known requirements, the files as paths;
    /// and the notes of ADR 0055: at most [`MAX_NOTES`] per list, each one
    /// line of 1 to [`MAX_PLAN_NOTE_CHARS`] characters.
    pub fn validate(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let refuse = |problem: String| {
            invalid(
                "validation.invalid_proposal",
                format!("The plan is not valid: {problem}"),
                correlation_id,
            )
        };
        let notes = |label: &str, lines: &[String]| {
            if lines.len() > MAX_NOTES {
                return Err(refuse(format!(
                    "{label} has {} entries; the most is {MAX_NOTES}",
                    lines.len()
                )));
            }
            match lines.iter().find(|line| {
                line.trim().is_empty()
                    || line.chars().count() > MAX_PLAN_NOTE_CHARS
                    || has_control(line, false)
            }) {
                Some(_) => Err(refuse(format!(
                    "each entry of {label} must be one line of 1 to {MAX_PLAN_NOTE_CHARS} characters"
                ))),
                None => Ok(()),
            }
        };
        if let Some(spec) = &self.spec {
            if spec.objective.chars().count() > MAX_STRATEGY_CHARS
                || has_control(&spec.objective, true)
            {
                return Err(refuse(format!(
                    "the objective of the spec must have at most {MAX_STRATEGY_CHARS} characters \
                     and no control characters"
                )));
            }
            notes("spec.requirements", &spec.requirements)?;
            notes("spec.constraints", &spec.constraints)?;
            notes("spec.done_criteria", &spec.done_criteria)?;
            notes("spec.ambiguities", &spec.ambiguities)?;
        }
        if self.strategy.chars().count() > MAX_STRATEGY_CHARS || has_control(&self.strategy, true) {
            return Err(refuse(format!(
                "the strategy must have at most {MAX_STRATEGY_CHARS} characters and no control \
                 characters"
            )));
        }
        notes("decisions", &self.decisions)?;
        notes("risks", &self.risks)?;
        for task in &self.tasks {
            notes(
                &format!("task \"{}\" acceptance", task.key),
                &task.acceptance,
            )?;
        }
        self.draft(project_id.clone()).validate(correlation_id)
    }
}

/// Where a revision comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    /// The planner's own answer, with the runtime and the model that wrote it
    /// when they are known.
    Planner {
        runtime: Option<String>,
        model: Option<String>,
    },
    /// A person's edit of an earlier revision.
    Operator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    /// Waits for a person; the only state that can change.
    Pending,
    /// A person approved it; its Objective exists.
    Approved,
    Rejected,
    /// A person edited it; a newer revision replaces it.
    Superseded,
}

impl ProposalState {
    pub const ALL: [Self; 4] = [
        Self::Pending,
        Self::Approved,
        Self::Rejected,
        Self::Superseded,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Superseded => "superseded",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == raw)
    }
}

/// How and by whom a revision was decided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolution {
    pub at: Timestamp,
    /// The caller: `user`.
    pub by: String,
    /// Why it was rejected, when the person said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The Objective an approval created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective_id: Option<ObjectiveId>,
    /// The revision that replaced it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<ProposalId>,
    pub correlation_id: CorrelationId,
}

/// One immutable revision of a plan for a goal. Its content never changes;
/// only its state does, once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    proposal_id: ProposalId,
    project_id: ProjectId,
    /// The goal the planner was given, as the person typed it (trimmed).
    goal: String,
    /// 1 for the planner's answer, one more for each edit.
    revision: u32,
    /// The revision an edit replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous: Option<ProposalId>,
    plan: Plan,
    source: Source,
    created_at: Timestamp,
    correlation_id: CorrelationId,
    state: ProposalState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resolution: Option<Resolution>,
    /// What Cortex gathered about the project before the planner answered
    /// (ADR 0055); `None` for a proposal stored before it. Edits keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<ContextPackage>,
    /// The Objective whose results this plan continues (ADR 0055): approving
    /// it creates a new Objective and leaves that one as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replans: Option<ObjectiveId>,
}

impl Proposal {
    pub fn proposal_id(&self) -> &ProposalId {
        &self.proposal_id
    }

    pub fn project_id(&self) -> &ProjectId {
        &self.project_id
    }

    pub fn goal(&self) -> &str {
        &self.goal
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    pub fn previous(&self) -> Option<&ProposalId> {
        self.previous.as_ref()
    }

    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }

    pub fn correlation_id(&self) -> &CorrelationId {
        &self.correlation_id
    }

    pub fn state(&self) -> ProposalState {
        self.state
    }

    pub fn resolution(&self) -> Option<&Resolution> {
        self.resolution.as_ref()
    }

    pub fn context(&self) -> Option<&ContextPackage> {
        self.context.as_ref()
    }

    pub fn replans(&self) -> Option<&ObjectiveId> {
        self.replans.as_ref()
    }

    /// The Objective an approval created, if it was approved.
    pub fn objective_id(&self) -> Option<&ObjectiveId> {
        self.resolution
            .as_ref()
            .and_then(|resolution| resolution.objective_id.as_ref())
    }

    fn decide(&mut self, state: ProposalState, resolution: Resolution) {
        self.state = state;
        self.resolution = Some(resolution);
    }
}

/// What the planner's answer becomes: the first revision of a proposal.
#[derive(Debug, Clone)]
pub struct NewProposal {
    pub proposal_id: ProposalId,
    pub project_id: ProjectId,
    pub goal: String,
    pub plan: Plan,
    pub source: Source,
    pub context: Option<ContextPackage>,
    pub replans: Option<ObjectiveId>,
}

/// Every stored proposal, oldest first. The single owner of the transitions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalLog {
    proposals: Vec<Proposal>,
}

impl ProposalLog {
    pub fn proposals(&self) -> &[Proposal] {
        &self.proposals
    }

    pub fn get(&self, proposal_id: &ProposalId) -> Option<&Proposal> {
        self.proposals
            .iter()
            .find(|proposal| &proposal.proposal_id == proposal_id)
    }

    /// Whether a stored log holds together: ids unique, and a resolution
    /// exactly where a proposal is decided, with what its state needs. The
    /// problem otherwise.
    pub fn check(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        for proposal in &self.proposals {
            let id = &proposal.proposal_id;
            if !ids.insert(id.as_str()) {
                return Err(format!("proposal \"{id}\" appears more than once"));
            }
            let held_together = match (&proposal.state, &proposal.resolution) {
                (ProposalState::Pending, None) => true,
                (ProposalState::Approved, Some(resolution)) => resolution.objective_id.is_some(),
                (ProposalState::Rejected, Some(resolution)) => {
                    resolution.objective_id.is_none() && resolution.replaced_by.is_none()
                }
                (ProposalState::Superseded, Some(resolution)) => resolution.replaced_by.is_some(),
                _ => false,
            };
            if !held_together {
                return Err(format!(
                    "proposal \"{id}\" is {} with an inconsistent resolution",
                    proposal.state.as_str()
                ));
            }
        }
        Ok(())
    }

    /// Stores the planner's answer as a pending revision 1. `plan` must obey
    /// every rule of creation, and at most [`MAX_PENDING`] proposals may wait.
    pub fn propose(
        &mut self,
        new: NewProposal,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<Proposal, CortexError> {
        if self.pending() >= MAX_PENDING {
            return Err(invalid(
                "proposal.too_many_pending",
                format!("{MAX_PENDING} proposals already wait for a decision"),
                correlation_id,
            )
            .with_remediation("Approve, reject or edit some of them first."));
        }
        new.plan.validate(&new.project_id, correlation_id)?;
        let proposal = Proposal {
            proposal_id: new.proposal_id,
            project_id: new.project_id,
            goal: new.goal,
            revision: 1,
            previous: None,
            plan: new.plan,
            source: new.source,
            created_at: now,
            correlation_id: correlation_id.clone(),
            state: ProposalState::Pending,
            resolution: None,
            context: new.context,
            replans: new.replans,
        };
        self.proposals.push(proposal.clone());
        Ok(proposal)
    }

    /// The pending proposal `proposal_id`, or why it cannot be decided: it
    /// does not exist (`proposal.not_found`), a newer revision replaced it
    /// (`proposal.superseded`, which names it) or it was already approved or
    /// rejected (`proposal.already_decided`).
    pub fn pending_proposal(
        &self,
        proposal_id: &ProposalId,
        correlation_id: &CorrelationId,
    ) -> Result<&Proposal, CortexError> {
        let proposal = self.get(proposal_id).ok_or_else(|| {
            invalid(
                "proposal.not_found",
                format!("There is no proposal \"{proposal_id}\""),
                correlation_id,
            )
            .with_remediation("List the proposals to see the ids.")
        })?;
        let resolution = proposal.resolution.as_ref();
        match proposal.state {
            ProposalState::Pending => Ok(proposal),
            ProposalState::Superseded => Err(invalid(
                "proposal.superseded",
                format!(
                    "Proposal \"{proposal_id}\" was edited; revision {} replaced it{}",
                    proposal.revision + 1,
                    resolution
                        .and_then(|resolution| resolution.replaced_by.as_ref())
                        .map(|id| format!(" (\"{id}\")"))
                        .unwrap_or_default()
                ),
                correlation_id,
            )
            .with_remediation("Review and decide the newer revision.")),
            ProposalState::Approved | ProposalState::Rejected => Err(invalid(
                "proposal.already_decided",
                format!(
                    "Proposal \"{proposal_id}\" was already {}{}",
                    proposal.state.as_str(),
                    resolution
                        .and_then(|resolution| resolution.objective_id.as_ref())
                        .map(|id| format!(" as objective \"{id}\""))
                        .unwrap_or_default()
                ),
                correlation_id,
            )),
        }
    }

    /// A person's edit: `plan`, which must obey every rule of creation,
    /// becomes a new pending revision and the edited one is superseded. Two
    /// edits of the same revision cannot both succeed: the second finds it
    /// superseded.
    pub fn edit(
        &mut self,
        proposal_id: &ProposalId,
        new_id: ProposalId,
        plan: Plan,
        by: &str,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<Proposal, CortexError> {
        let current = self.pending_proposal(proposal_id, correlation_id)?;
        plan.validate(&current.project_id, correlation_id)?;
        let revised = Proposal {
            proposal_id: new_id.clone(),
            project_id: current.project_id.clone(),
            goal: current.goal.clone(),
            revision: current.revision + 1,
            previous: Some(current.proposal_id.clone()),
            plan,
            source: Source::Operator,
            created_at: now,
            correlation_id: correlation_id.clone(),
            state: ProposalState::Pending,
            resolution: None,
            context: current.context.clone(),
            replans: current.replans.clone(),
        };
        self.decide(
            proposal_id,
            ProposalState::Superseded,
            Resolution {
                at: now,
                by: by.to_owned(),
                reason: None,
                objective_id: None,
                replaced_by: Some(new_id),
                correlation_id: correlation_id.clone(),
            },
        );
        self.proposals.push(revised.clone());
        Ok(revised)
    }

    /// A person's rejection, with the reason they gave (trimmed; blank is
    /// none; at most [`MAX_REASON_CHARS`] characters, no control characters).
    pub fn reject(
        &mut self,
        proposal_id: &ProposalId,
        reason: Option<&str>,
        by: &str,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<Proposal, CortexError> {
        self.pending_proposal(proposal_id, correlation_id)?;
        let reason = reason.map(str::trim).filter(|reason| !reason.is_empty());
        if let Some(reason) = reason
            && (reason.chars().count() > MAX_REASON_CHARS || has_control(reason, false))
        {
            return Err(invalid(
                "validation.invalid_proposal",
                format!(
                    "The reason must have at most {MAX_REASON_CHARS} characters and no control \
                     characters"
                ),
                correlation_id,
            ));
        }
        Ok(self.decide(
            proposal_id,
            ProposalState::Rejected,
            Resolution {
                at: now,
                by: by.to_owned(),
                reason: reason.map(str::to_owned),
                objective_id: None,
                replaced_by: None,
                correlation_id: correlation_id.clone(),
            },
        ))
    }

    /// Records that a person approved the pending proposal and that
    /// `objective_id` is the Objective it became. The caller creates the
    /// Objective, with the same lock held, so one proposal cannot become two.
    pub fn approve(
        &mut self,
        proposal_id: &ProposalId,
        objective_id: ObjectiveId,
        by: &str,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<Proposal, CortexError> {
        self.pending_proposal(proposal_id, correlation_id)?;
        Ok(self.decide(
            proposal_id,
            ProposalState::Approved,
            Resolution {
                at: now,
                by: by.to_owned(),
                reason: None,
                objective_id: Some(objective_id),
                replaced_by: None,
                correlation_id: correlation_id.clone(),
            },
        ))
    }

    /// Drops the oldest decided proposals beyond [`MAX_FINISHED_KEPT`];
    /// pending ones are never dropped. Returns how many went.
    pub fn prune(&mut self) -> usize {
        let finished = self.proposals.len() - self.pending();
        let mut excess = finished.saturating_sub(MAX_FINISHED_KEPT);
        let before = self.proposals.len();
        self.proposals.retain(|proposal| {
            if excess > 0 && proposal.state != ProposalState::Pending {
                excess -= 1;
                false
            } else {
                true
            }
        });
        before - self.proposals.len()
    }

    fn pending(&self) -> usize {
        self.proposals
            .iter()
            .filter(|proposal| proposal.state == ProposalState::Pending)
            .count()
    }

    /// `proposal_id` was checked pending by the caller.
    fn decide(
        &mut self,
        proposal_id: &ProposalId,
        state: ProposalState,
        resolution: Resolution,
    ) -> Proposal {
        let proposal = self
            .proposals
            .iter_mut()
            .find(|proposal| &proposal.proposal_id == proposal_id)
            .expect("a proposal checked pending is stored");
        proposal.decide(state, resolution);
        proposal.clone()
    }
}

fn invalid(
    code: &'static str,
    message: impl Into<String>,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(code, ErrorCategory::User, message, correlation_id)
}

#[cfg(test)]
mod tests;
