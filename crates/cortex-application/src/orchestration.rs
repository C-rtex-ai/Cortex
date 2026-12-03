//! Basic orchestration (TODO S8, ADR 0011): the use cases on Objectives and
//! Tasks, the handling of the facts that end an attempt, and the dispatcher
//! that hands `READY` Tasks to `READY` Agents. The domain `Orchestrator`
//! decides every Task transition; this module only does the I/O around it:
//! it claims the Agent through the Agent Manager (`READY → BUSY`, bound to its
//! Session), sends the Task to the runtime adapter, and reports back what the
//! runtime and the Agent did. No lock of the Core is held while a runtime is
//! called.
//!
//! An attempt ends only on a fact: the end of the turn the Task's input
//! started (`session.turn_completed`/`turn_failed`, which only runtimes that
//! declare `turn_completion` report; the Task of a terminal Agent is typed into
//! its terminal and its turn ends when the terminal has been quiet for
//! [`TERMINAL_QUIET_PERIOD`], ADR 0032), or the Agent leaving `BUSY` another way
//! (stopped, crashed). A structured Agent that accepted the input or went quiet
//! has not finished anything.

use std::collections::HashMap;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cortex_domain::agent::{Agent, AgentFailure, AgentRole, InteractionMode};
use cortex_domain::agent_manager::AgentManager;
use cortex_domain::behavior::BehaviorCatalog;
use cortex_domain::conversation::Conversation;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::{Event, EventSubscriber, event_types};
use cortex_domain::execution::Execution;
use cortex_domain::feed::{FeedEntry, FeedSender};
use cortex_domain::handoff::{
    self, ArtifactState, Checked, Context, Handoff, HandoffOutcome, OutputSealer, render_context,
};
use cortex_domain::ids::{
    AgentId, ConversationId, CorrelationId, ExecutionId, ObjectiveId, ProjectId, RoutingDecisionId,
    TaskId,
};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::model_routing::ModelDecision;
use cortex_domain::orchestrator::Orchestrator;
use cortex_domain::permission::Action;
use cortex_domain::ports::{
    ClockPort, IdPort, LogLevel, LogPort, LogRecord, ProjectRepository, RuntimeRegistryPort,
    TranscriptStore,
};
use cortex_domain::redaction::Redactor;
use cortex_domain::routing::{self, Exclusion, RoutingDecision};
use cortex_domain::runtime::{ProcessStrategy, RuntimeCapabilities, RuntimeSession};
use cortex_domain::scheduler::{Assignment, Candidate, Decision, ParallelLimits, schedule};
use cortex_domain::session::SessionRegistry;
use cortex_domain::task::{
    AttemptEnd, AttemptOutcome, AttemptStart, Cause, FailureClass, Objective, ObjectiveDraft,
    ObjectiveStatus, ResultText, RetryPolicy, Task, TaskDraft, TaskPriority, TaskState, TaskType,
    parse_goal,
};
use cortex_domain::time::Timestamp;
use cortex_domain::verification::{Approver, parse_note};
use cortex_domain::workspace::{Workspace, WorkspacePort};

use crate::CortexApi;
use crate::accounts::Accounts;
use crate::agent::project_not_found;
use crate::context::CallContext;
use crate::feed::keep;
use crate::messages::InboxNotifier;
use crate::model_routing::ModelRouting;
use crate::runtime_errors;
use crate::runtimes::{HealthState, RuntimeHealthBoard};
use crate::settings::offered_models;
use crate::verification::{Run, Verifications, snapshot};

const MODULE: &str = "application.orchestration";
/// How long the terminal of an Agent running a Task prints and is typed into
/// nothing before its turn counts as ended (ADR 0032).
/// shortcut: a fixed period, a prompt waiting for an answer looks like an end; make it a setting when that bites.
pub(crate) const TERMINAL_QUIET_PERIOD: Duration = Duration::from_secs(15);
/// The wait between a pasted Task and the Enter that submits it.
const ENTER_AFTER_PASTE: Duration = Duration::from_millis(400);
/// ESC [ 200 ~ and ESC [ 201 ~ frame a bracketed paste; ENTER is a carriage return.
const PASTE_START: [u8; 6] = [0x1b, b'[', b'2', b'0', b'0', b'~'];
const PASTE_END: [u8; 6] = [0x1b, b'[', b'2', b'0', b'1', b'~'];
const ENTER: u8 = 0x0d;
/// How long the dispatcher waits before another round after one that could
/// not read or record something (short in tests, which inject such faults).
#[cfg(not(test))]
const RETRY_AFTER_ERROR: Duration = Duration::from_secs(5);
#[cfg(test)]
const RETRY_AFTER_ERROR: Duration = Duration::from_millis(100);

/// The orchestration settings of the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrchestrationConfig {
    /// The most Tasks running at once: in all, per project, per runtime
    /// (`orchestrator.max_parallel_tasks*`, ADR 0024).
    pub limits: ParallelLimits,
}

/// Raw input of `create_objective`; every field is validated.
#[derive(Debug, Clone)]
pub struct CreateObjectiveRequest {
    pub project_id: ProjectId,
    pub title: String,
    pub tasks: Vec<CreateTaskRequest>,
}

/// One Task of a `CreateObjectiveRequest`. `key` names it for `depends_on`;
/// `None` takes the default (`implementation`, `normal`, and the retry policy
/// of the behaviors). `max_retries`, when given, wins over the behaviors.
#[derive(Debug, Clone)]
pub struct CreateTaskRequest {
    pub key: String,
    pub title: String,
    pub description: String,
    pub task_type: Option<String>,
    pub priority: Option<String>,
    pub depends_on: Vec<String>,
    pub assigned_agent_id: Option<AgentId>,
    pub requirements: Vec<String>,
    /// Project-relative files the Task produces (S10, ADR 0026).
    pub outputs: Vec<String>,
    /// Project-relative paths the Task writes, leased while it runs (S11,
    /// ADR 0027).
    pub paths: Vec<String>,
    /// The longest an attempt may run (S12, ADR 0028); `None` declares none.
    pub timeout_secs: Option<u32>,
    pub max_retries: Option<u32>,
    /// The model its turns run on (S13.1, ADR 0030); `None` lets Automatic
    /// Decisions or the Default Model choose.
    pub model: Option<String>,
}

/// An Objective as the surfaces show it: its Tasks with why each waits, and
/// its derived status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectiveView {
    pub objective: Objective,
    pub status: ObjectiveStatus,
    pub tasks: Vec<TaskView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskView {
    pub task: Task,
    /// Its Executions, in attempt order.
    pub executions: Vec<Execution>,
    /// Why a `CREATED` or `READY` Task does not run; `None` otherwise, and
    /// for a `READY` Task about to be dispatched.
    pub waiting: Option<Waiting>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub code: &'static str,
    pub message: String,
    /// When the Router was asked: every Agent it excluded and why, by stable
    /// code (ADR 0029). Empty for a wait that is not the Router's.
    pub excluded: Vec<Exclusion>,
}

impl CortexApi {
    /// Turns the user's objective into its Tasks (TODO 8.5): validated
    /// (fields, dependencies inside the objective, no cycle; the project and
    /// every assigned Agent exist, in that project, and can run Tasks), stored,
    /// and the Tasks without dependencies made `READY`. The dispatcher then
    /// hands them to Agents. Nothing is planned by an LLM.
    pub fn create_objective(
        &self,
        request: CreateObjectiveRequest,
    ) -> Result<ObjectiveView, CortexError> {
        self.create_objective_as(&CallContext::DESKTOP, request)
    }

    /// `create_objective` for `context`, a write action. An Orchestrator plans
    /// in its own project only (ADR 0055); another reads as not found.
    pub fn create_objective_as(
        &self,
        context: &CallContext,
        request: CreateObjectiveRequest,
    ) -> Result<ObjectiveView, CortexError> {
        self.run_use_case_as(context, Action::CreateObjective, |correlation_id| {
            if context.is_orchestrator()
                && self.read_scope(context, correlation_id)?.as_ref() != Some(&request.project_id)
            {
                return Err(project_not_found(&request.project_id, correlation_id));
            }
            // An orchestrator researches itself (WIT-58): it reads the project,
            // the code graph and the web; a task is work that changes or
            // verifies the project, never research handed to a worker.
            if context.is_orchestrator()
                && request.tasks.iter().any(|task| {
                    task.task_type
                        .as_deref()
                        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("analysis"))
                })
            {
                return Err(CortexError::new(
                    "orchestrator.research_yourself",
                    ErrorCategory::User,
                    "An orchestrator does its research itself and never plans an analysis task",
                    correlation_id,
                )
                .with_remediation(
                    "Read the project, query the code graph (graph_query, graph_explain, \
                     graph_affected) and search the web yourself, then plan only the tasks that \
                     change or verify the project.",
                ));
            }
            self.create_objective_in(context, request, correlation_id)
        })
    }

    /// The body of `create_objective`, for the use cases that create an
    /// Objective as part of their own authorized action (approving a plan
    /// proposal, ADR 0031): the same checks and the same Objective.
    pub(crate) fn create_objective_in(
        &self,
        context: &CallContext,
        request: CreateObjectiveRequest,
        correlation_id: &CorrelationId,
    ) -> Result<ObjectiveView, CortexError> {
        if self
            .projects
            .get(&request.project_id, correlation_id)?
            .is_none()
        {
            return Err(project_not_found(&request.project_id, correlation_id));
        }
        let mut tasks = Vec::with_capacity(request.tasks.len());
        let models = offered_models(self.runtimes.as_ref());
        for task in request.tasks {
            if let Some(agent_id) = &task.assigned_agent_id {
                self.ensure_can_run_tasks(agent_id, &request.project_id, correlation_id)?;
            }
            // A model no runtime can switch to would only fail at dispatch.
            if let Some(model) = &task.model
                && !models.contains(model)
            {
                return Err(CortexError::new(
                    "validation.invalid_objective",
                    ErrorCategory::User,
                    format!(
                        "task \"{}\" model {model:?} is not one a runtime can switch to ({})",
                        task.key,
                        models.join(", ")
                    ),
                    correlation_id,
                )
                .with_remediation("Leave the model out, or pick one of those."));
            }
            // The retry behavior of the project and of the assigned Agent
            // (TODO 11.3); the Task's own `max_retries` is more specific.
            let policy = self
                .behaviors
                .current()
                .resolve(Some(&request.project_id), task.assigned_agent_id.as_ref())
                .retry_policy();
            tasks.push(TaskDraft {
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
                key: task.key,
                title: task.title,
                description: task.description,
                depends_on: task.depends_on,
                assigned_agent_id: task.assigned_agent_id,
                requirements: task.requirements,
                outputs: task.outputs,
                paths: task.paths,
                timeout_secs: task.timeout_secs,
                model: task.model,
                retry_policy: RetryPolicy {
                    max_retries: task.max_retries.unwrap_or(policy.max_retries),
                    ..policy
                },
            });
        }
        let conversation = self.current_conversation(correlation_id)?;
        let objective = self.orchestrator.create(
            ObjectiveDraft {
                project_id: request.project_id,
                title: request.title,
                tasks,
                origin: context.hook_origin().cloned(),
            },
            &conversation,
            correlation_id,
        )?;
        // The plan and its Tasks are read back from the store before anyone
        // acts on them (WIT-58): agents are released only for what is kept.
        let stored = self
            .orchestrator
            .get(objective.objective_id(), correlation_id)?;
        if stored.tasks().len() != objective.tasks().len() {
            return Err(CortexError::new(
                "objective.not_persisted",
                ErrorCategory::Internal,
                format!(
                    "Objective {} was stored with {} of its {} tasks",
                    objective.objective_id(),
                    stored.tasks().len(),
                    objective.tasks().len()
                ),
                correlation_id,
            ));
        }
        self.log.log(
            LogRecord::new(
                LogLevel::Info,
                MODULE,
                "orchestrator.objective_created",
                correlation_id,
            )
            .field("objective_id", objective.objective_id().as_str())
            .field(
                "tasks",
                u32::try_from(objective.tasks().len()).unwrap_or(u32::MAX),
            ),
        );
        self.view(objective, correlation_id)
    }

    /// Asks the planner to split `goal` into the Tasks of an Objective of the
    /// project (F14, ADR 0021) and returns its draft, checked by every rule
    /// of `create_objective`. Nothing is stored: the Objective exists only
    /// once `create_objective` gets the draft. No lock of the Core is held
    /// while the planner runs, which may take minutes.
    pub fn plan_objective(
        &self,
        project_id: &ProjectId,
        goal: &str,
    ) -> Result<ObjectiveDraft, CortexError> {
        self.plan_objective_as(&CallContext::DESKTOP, project_id, goal)
    }

    /// `plan_objective` for `context`, a control action: it starts a runtime
    /// session.
    pub fn plan_objective_as(
        &self,
        context: &CallContext,
        project_id: &ProjectId,
        goal: &str,
    ) -> Result<ObjectiveDraft, CortexError> {
        self.run_use_case_as(context, Action::PlanObjective, |correlation_id| {
            let goal = parse_goal(goal, correlation_id)?;
            let project = self
                .projects
                .get(project_id, correlation_id)?
                .ok_or_else(|| project_not_found(project_id, correlation_id))?;
            let answer = self.planner.propose(goal, &project, correlation_id)?;
            let draft = ObjectiveDraft::from_plan(&answer, project_id.clone(), correlation_id)?;
            self.log.log(
                LogRecord::new(
                    LogLevel::Info,
                    MODULE,
                    "orchestrator.objective_planned",
                    correlation_id,
                )
                .field("project_id", project_id.as_str())
                .field(
                    "tasks",
                    u32::try_from(draft.tasks.len()).unwrap_or(u32::MAX),
                ),
            );
            Ok(draft)
        })
    }

    /// Every conversation with the orchestrator, oldest first; the last one is
    /// the current chat.
    pub fn list_conversations(&self) -> Result<Vec<Conversation>, CortexError> {
        self.run_use_case_as(
            &CallContext::DESKTOP,
            Action::ListConversations,
            |correlation_id| self.conversations.list(correlation_id),
        )
    }

    /// Starts a new conversation: the Objectives given from now on go to it,
    /// and the earlier ones stay in the history.
    pub fn create_conversation(&self) -> Result<Conversation, CortexError> {
        self.run_use_case_as(
            &CallContext::DESKTOP,
            Action::CreateConversation,
            |correlation_id| {
                let _writer = self
                    .conversation_writer
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                self.new_conversation(self.clock.now(), correlation_id)
            },
        )
    }

    /// The conversation new Objectives go to: the current one, or a first one
    /// when there is none yet.
    fn current_conversation(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<ConversationId, CortexError> {
        let _writer = self
            .conversation_writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match self.conversations.list(correlation_id)?.last() {
            Some(current) => Ok(current.conversation_id().clone()),
            None => Ok(self
                .new_conversation(self.clock.now(), correlation_id)?
                .conversation_id()
                .clone()),
        }
    }

    fn new_conversation(
        &self,
        created_at: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<Conversation, CortexError> {
        let conversation =
            Conversation::new(ConversationId::generate(self.ids.as_ref()), created_at);
        self.conversations.insert(&conversation, correlation_id)?;
        Ok(conversation)
    }

    /// Gives the Objectives written before conversations a chat: the oldest
    /// one if there is any, else a new one dated at the first of them. The
    /// boot runs it once, before anything reads the Objectives. Returns how
    /// many were given one.
    pub fn adopt_unassigned_objectives(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<usize, CortexError> {
        let _writer = self
            .conversation_writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let earliest = self
            .orchestrator
            .list(correlation_id)?
            .iter()
            .filter(|objective| objective.conversation_id().is_none())
            .map(|objective| objective.created_at())
            .min();
        let Some(created_at) = earliest else {
            return Ok(0);
        };
        let target = match self.conversations.list(correlation_id)?.first() {
            Some(oldest) => oldest.conversation_id().clone(),
            None => self
                .new_conversation(created_at, correlation_id)?
                .conversation_id()
                .clone(),
        };
        self.orchestrator.adopt_into(&target, correlation_id)
    }

    /// Every Objective with its Tasks, oldest first.
    pub fn list_objectives(&self) -> Result<Vec<ObjectiveView>, CortexError> {
        self.list_objectives_as(&CallContext::DESKTOP)
    }

    pub fn list_objectives_as(
        &self,
        context: &CallContext,
    ) -> Result<Vec<ObjectiveView>, CortexError> {
        self.run_use_case_as(context, Action::ListTasks, |correlation_id| {
            let scope = self.read_scope(context, correlation_id)?;
            let mut objectives = self.orchestrator.list(correlation_id)?;
            if let Some(project) = scope {
                objectives.retain(|objective| objective.project_id() == &project);
            }
            let facts = self.dispatch_facts(&objectives, correlation_id)?;
            Ok(objectives
                .iter()
                .map(|objective| facts.view(objective))
                .collect())
        })
    }

    /// One Task, with its attempts and why it waits.
    pub fn get_task(&self, task_id: &TaskId) -> Result<TaskView, CortexError> {
        self.get_task_as(&CallContext::DESKTOP, task_id)
    }

    pub fn get_task_as(
        &self,
        context: &CallContext,
        task_id: &TaskId,
    ) -> Result<TaskView, CortexError> {
        self.run_use_case_as(context, Action::GetTask, |correlation_id| {
            let scope = self.read_scope(context, correlation_id)?;
            let objective = self.orchestrator.objective_of(task_id, correlation_id)?;
            if scope.is_some_and(|project| objective.project_id() != &project) {
                return Err(Task::not_found_error(task_id, correlation_id));
            }
            task_view(
                self.view(objective, correlation_id)?,
                task_id,
                correlation_id,
            )
        })
    }

    /// Cancels the Task (TODO 8.8) and every Task that depends on it. A
    /// running attempt ends `CANCELLED` at once; its Agent is released when
    /// no turn of it runs, else its turn is interrupted and the Agent is
    /// released when that turn ends (or stopped if the interrupt fails).
    /// Idempotent on a `CANCELLED` Task; `task.state_conflict` on one that
    /// completed or failed.
    pub fn cancel_task(&self, task_id: &TaskId) -> Result<TaskView, CortexError> {
        self.cancel_task_as(&CallContext::DESKTOP, task_id)
    }

    /// `cancel_task` for `context`, a control action.
    pub fn cancel_task_as(
        &self,
        context: &CallContext,
        task_id: &TaskId,
    ) -> Result<TaskView, CortexError> {
        self.run_use_case_as(context, Action::CancelTask, |correlation_id| {
            let cancellation = self.orchestrator.cancel_task(
                task_id,
                "cancelled by the user",
                Some(&approver_of(context)),
                correlation_id,
            )?;
            for attempt in &cancellation.interrupted {
                self.end_cancelled_attempt(
                    &attempt.agent_id,
                    &attempt.execution_id,
                    "task cancelled",
                    correlation_id,
                );
            }
            task_view(
                self.view(cancellation.objective, correlation_id)?,
                task_id,
                correlation_id,
            )
        })
    }

    /// Cancels every Task of the Objective that has not ended, like
    /// `cancel_task`.
    pub fn cancel_objective(
        &self,
        objective_id: &ObjectiveId,
    ) -> Result<ObjectiveView, CortexError> {
        self.cancel_objective_as(&CallContext::DESKTOP, objective_id)
    }

    /// `cancel_objective` for `context`, a control action.
    pub fn cancel_objective_as(
        &self,
        context: &CallContext,
        objective_id: &ObjectiveId,
    ) -> Result<ObjectiveView, CortexError> {
        self.run_use_case_as(context, Action::CancelObjective, |correlation_id| {
            let cancellation = self.orchestrator.cancel_objective(
                objective_id,
                "cancelled by the user",
                Some(&approver_of(context)),
                correlation_id,
            )?;
            for attempt in &cancellation.interrupted {
                self.end_cancelled_attempt(
                    &attempt.agent_id,
                    &attempt.execution_id,
                    "task cancelled",
                    correlation_id,
                );
            }
            self.view(cancellation.objective, correlation_id)
        })
    }

    /// A person approves a `BLOCKED` Task (ADR 0020 §2.5): `COMPLETED` with
    /// the candidate result of its last attempt and the approval as its
    /// evidence; the decision is recorded and logged.
    pub fn approve_task(
        &self,
        task_id: &TaskId,
        seen: Option<&ExecutionId>,
        note: Option<&str>,
    ) -> Result<TaskView, CortexError> {
        self.approve_task_as(&CallContext::DESKTOP, task_id, seen, note)
    }

    /// `approve_task` for `context`, a control action: the desktop and the
    /// MCP decide alike, and Agents and hooks are refused. `seen` is the
    /// attempt the caller looked at (see `Orchestrator::approve_task`).
    pub fn approve_task_as(
        &self,
        context: &CallContext,
        task_id: &TaskId,
        seen: Option<&ExecutionId>,
        note: Option<&str>,
    ) -> Result<TaskView, CortexError> {
        self.run_use_case_as(context, Action::ApproveTask, |correlation_id| {
            let note = valid_note(note, correlation_id)?;
            let approver = approver_of(context);
            let objective =
                self.orchestrator
                    .approve_task(task_id, seen, &approver, note, correlation_id)?;
            self.log_decision("approve", task_id, &approver, correlation_id);
            task_view(
                self.view(objective, correlation_id)?,
                task_id,
                correlation_id,
            )
        })
    }

    /// A person asks for a new attempt of a `BLOCKED` Task (ADR 0020 §2.5).
    pub fn retry_task(
        &self,
        task_id: &TaskId,
        seen: Option<&ExecutionId>,
        note: Option<&str>,
    ) -> Result<TaskView, CortexError> {
        self.retry_task_as(&CallContext::DESKTOP, task_id, seen, note)
    }

    /// `retry_task` for `context`, a control action.
    pub fn retry_task_as(
        &self,
        context: &CallContext,
        task_id: &TaskId,
        seen: Option<&ExecutionId>,
        note: Option<&str>,
    ) -> Result<TaskView, CortexError> {
        self.run_use_case_as(context, Action::RetryTask, |correlation_id| {
            let note = valid_note(note, correlation_id)?;
            let approver = approver_of(context);
            let objective =
                self.orchestrator
                    .retry_task(task_id, seen, &approver, note, correlation_id)?;
            self.log_decision("retry", task_id, &approver, correlation_id);
            task_view(
                self.view(objective, correlation_id)?,
                task_id,
                correlation_id,
            )
        })
    }

    /// A person brings the result of a `COMPLETED` Task that ran isolated into
    /// its project folder (ADR 0027): the changes of the worktree of the
    /// attempt that completed it are committed on the Task's own branch and
    /// staged in the project folder, never committed there. The integration
    /// is recorded on the Task, then the worktree, now clean, is removed; its
    /// branch stays. Refused with nothing changed when the Task cannot be
    /// integrated, or when the project folder has staged changes, a conflict
    /// or a local change the integration would overwrite.
    pub fn integrate_task(
        &self,
        task_id: &TaskId,
        note: Option<&str>,
    ) -> Result<TaskView, CortexError> {
        self.integrate_task_as(&CallContext::DESKTOP, task_id, note)
    }

    /// `integrate_task` for `context`, a control action: the desktop and the
    /// MCP decide alike, and Agents and hooks are refused.
    pub fn integrate_task_as(
        &self,
        context: &CallContext,
        task_id: &TaskId,
        note: Option<&str>,
    ) -> Result<TaskView, CortexError> {
        self.run_use_case_as(context, Action::IntegrateTask, |correlation_id| {
            let note = valid_note(note, correlation_id)?;
            let approver = approver_of(context);
            let objective = self.orchestrator.objective_of(task_id, correlation_id)?;
            let (task, execution_id, workspace) =
                objective.workspace_to_integrate(task_id, correlation_id)?;
            let (execution_id, workspace) = (execution_id.clone(), workspace.clone());
            let project = self
                .projects
                .get(task.project_id(), correlation_id)?
                .ok_or_else(|| project_not_found(task.project_id(), correlation_id))?;
            let message = format!(
                "cortex: {} (task {task_id}, execution {execution_id})",
                task.title()
            );
            let integrated = self.workspaces.integrate(
                project.root_path(),
                task_id,
                &workspace,
                &message,
                correlation_id,
            )?;
            let objective = self
                .orchestrator
                .record_integration(
                    task_id,
                    &execution_id,
                    integrated,
                    &approver,
                    note,
                    correlation_id,
                )
                // The changes are staged already: say so where it is looked for.
                .inspect_err(|error| {
                    log_problem(
                        self.log.as_ref(),
                        "workspace.integration_not_recorded",
                        None,
                        error,
                    );
                })?;
            self.log_decision("integrate", task_id, &approver, correlation_id);
            if let Err(error) =
                self.workspaces
                    .remove(project.root_path(), task_id, &workspace, correlation_id)
            {
                log_problem(self.log.as_ref(), "workspace.not_removed", None, &error);
            }
            task_view(
                self.view(objective, correlation_id)?,
                task_id,
                correlation_id,
            )
        })
    }

    /// The audit record of a person's decision (I21).
    pub(crate) fn log_decision(
        &self,
        decision: &str,
        task_id: &TaskId,
        approver: &Approver,
        correlation_id: &CorrelationId,
    ) {
        self.log.log(
            LogRecord::new(
                LogLevel::Info,
                MODULE,
                "task.human_decision",
                correlation_id,
            )
            .field("decision", decision)
            .field("task_id", task_id.as_str())
            .field("origin", approver.origin.as_str())
            .field("caller", approver.caller.as_str()),
        );
    }

    pub(crate) fn wake_dispatcher(&self) {
        self.dispatcher.wake();
    }

    /// Stops the Agent if it still hosts the attempt (its turn may have ended
    /// meanwhile and the Agent taken another Task), and closes its session.
    pub(crate) fn stop_agent_of_attempt(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        reason: &str,
        correlation_id: &CorrelationId,
    ) {
        match self.agents.request_stop_if(
            agent_id,
            |agent| agent.current_execution_id() == Some(execution_id),
            reason,
            correlation_id,
        ) {
            Ok(cortex_domain::agent_manager::StopRequest::Stopping(_)) => {
                if let Err(error) = self.close_session(agent_id, correlation_id) {
                    log_problem(
                        self.log.as_ref(),
                        "orchestrator.stop_failed",
                        Some(agent_id),
                        &error,
                    );
                }
            }
            Ok(_) => {}
            Err(error) => log_problem(
                self.log.as_ref(),
                "orchestrator.stop_failed",
                Some(agent_id),
                &error,
            ),
        }
    }

    /// The Agent of an attempt a person's decision ended (a cancellation, or
    /// a pause that interrupts; `reason` says which): released at once when
    /// none of its turns runs; otherwise the turn is interrupted, and the end
    /// of that turn releases it. A runtime that cannot interrupt, or an
    /// interrupt that fails, stops the Agent instead: the decision never
    /// leaves the work running. An interrupt that is accepted but does not
    /// end the turn is the Supervisor's to stop, once the shutdown grace has
    /// passed (S15, ADR 0033). While the attempt's verification runs, the
    /// Verifier ends its tree and releases the Agent itself (ADR 0020).
    pub(crate) fn end_cancelled_attempt(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        reason: &str,
        correlation_id: &CorrelationId,
    ) {
        if self.verifications.cancel(execution_id) {
            return;
        }
        let released = release(
            &self.agents,
            &self.sessions,
            self.log.as_ref(),
            agent_id,
            execution_id,
            reason,
            correlation_id,
        );
        if released {
            return;
        }
        // Only a turn of this attempt is interrupted: once the session has
        // ended or the attempt's binding is gone, nothing of it runs.
        let interrupted = match self.sessions.bound_runtime(agent_id, execution_id) {
            None => return,
            Some(runtime) => runtime.interrupt(correlation_id),
        };
        if let Err(error) = interrupted {
            log_problem(
                self.log.as_ref(),
                "orchestrator.interrupt_failed",
                Some(agent_id),
                &error,
            );
            self.stop_agent_of_attempt(
                agent_id,
                execution_id,
                &format!("{reason}: interrupt failed"),
                correlation_id,
            );
        }
    }

    /// Refuses an assigned Agent that could never run a Task of `project_id`.
    pub(crate) fn ensure_can_run_tasks(
        &self,
        agent_id: &AgentId,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let agent = self.agents.get(agent_id, correlation_id)?;
        let capabilities = self
            .runtimes
            .runtime(agent.runtime_id())
            .map(|runtime| runtime.capabilities())
            .unwrap_or_default();
        let problem = if agent.project_id() != project_id {
            Some("belongs to another project")
        } else if agent.role() == AgentRole::Orchestrator {
            Some("has the orchestrator role, which only coordinates agents")
        } else if agent.interaction() == InteractionMode::Structured
            && !capabilities.turn_completion
        {
            Some("runs on a runtime that does not report the end of a turn")
        } else {
            None
        };
        match problem {
            None => Ok(()),
            Some(problem) => Err(CortexError::new(
                "task.agent_not_eligible",
                ErrorCategory::User,
                format!(
                    "Agent \"{}\" ({}) {problem} and cannot run tasks",
                    agent.display_name(),
                    agent.agent_id()
                ),
                correlation_id,
            )
            .with_remediation(
                "Assign an agent of the same project whose runtime reports the end of a turn, or leave the task unassigned.",
            )),
        }
    }

    pub(crate) fn view(
        &self,
        objective: Objective,
        correlation_id: &CorrelationId,
    ) -> Result<ObjectiveView, CortexError> {
        let objectives = self.orchestrator.list(correlation_id)?;
        let facts = self.dispatch_facts(&objectives, correlation_id)?;
        Ok(facts.view(&objective))
    }

    /// The scheduler's decisions now, from the same facts the dispatcher
    /// reads (TODO 8.5: the reason a Task waits is visible).
    fn dispatch_facts(
        &self,
        objectives: &[Objective],
        correlation_id: &CorrelationId,
    ) -> Result<DispatchFacts, CortexError> {
        let candidates = candidates(
            &self.agents.list(correlation_id)?,
            &self.sessions,
            self.runtimes.as_ref(),
            &self.runtime_health,
            &self.accounts,
            self.clock.now(),
            correlation_id,
        );
        let waiting = schedule(
            objectives,
            &candidates,
            self.orchestrator.limits(),
            self.clock.now(),
            |task| routing_policy(&self.behaviors.current(), task),
            correlation_id,
        )
        .into_iter()
        .filter_map(|decided| match decided.decision {
            Decision::Wait(reason) => Some((
                decided.task_id,
                Waiting {
                    code: reason.code(),
                    message: reason.message(),
                    excluded: decided
                        .route
                        .map(|route| route.excluded)
                        .unwrap_or_default(),
                },
            )),
            _ => None,
        })
        .collect();
        Ok(DispatchFacts { waiting })
    }
}

/// What the views need besides the Objectives.
struct DispatchFacts {
    /// Why each waiting Task waits.
    waiting: HashMap<TaskId, Waiting>,
}

impl DispatchFacts {
    fn view(&self, objective: &Objective) -> ObjectiveView {
        ObjectiveView {
            status: objective.status(),
            tasks: objective
                .tasks()
                .iter()
                .map(|task| TaskView {
                    waiting: self.waiting.get(task.task_id()).cloned(),
                    task: task.clone(),
                    executions: objective
                        .executions_of(task.task_id())
                        .into_iter()
                        .cloned()
                        .collect(),
                })
                .collect(),
            objective: objective.clone(),
        }
    }
}

pub(crate) fn task_view(
    objective: ObjectiveView,
    task_id: &TaskId,
    correlation_id: &CorrelationId,
) -> Result<TaskView, CortexError> {
    objective
        .tasks
        .into_iter()
        .find(|view| view.task.task_id() == task_id)
        .ok_or_else(|| Task::not_found_error(task_id, correlation_id))
}

/// What the Router knows about every Agent that can take a Task, in creation
/// order. An Orchestrator only coordinates (ADR 0035), so it is never one.
fn candidates(
    agents: &[Agent],
    sessions: &SessionRegistry,
    runtimes: &dyn RuntimeRegistryPort,
    health: &RuntimeHealthBoard,
    accounts: &Accounts,
    now: Timestamp,
    correlation_id: &CorrelationId,
) -> Vec<Candidate> {
    agents
        .iter()
        .filter(|agent| agent.role() == AgentRole::Worker)
        .map(|agent| {
            let held = accounts.unavailable_reason(agent, now, correlation_id);
            candidate(agent, sessions, runtimes, health, held)
        })
        .collect()
}

/// What the Router knows about `agent` now: its runtime's declarations and
/// last known health come from the runtime registry and the health board,
/// never from a check made here. A live Session proves its runtime runs
/// whatever an older check said: a `READY` or `BUSY` Agent of a persistent
/// runtime keeps its process. A per-turn runtime has no process between
/// turns, so a check that failed after the Agent's last change (ADR 0029)
/// says its next turn cannot start, and excludes it too.
fn candidate(
    agent: &Agent,
    sessions: &SessionRegistry,
    runtimes: &dyn RuntimeRegistryPort,
    health: &RuntimeHealthBoard,
    // Why its account cannot take work now (ADR 0059).
    held: Option<String>,
) -> Candidate {
    let runtime = runtimes.runtime(agent.runtime_id());
    let capabilities = runtime.as_ref().map(|runtime| runtime.capabilities());
    let known = health.health(agent.runtime_id().as_str());
    let live = matches!(agent.state(), AgentState::Ready | AgentState::Busy);
    let per_turn = capabilities
        .as_ref()
        .is_some_and(|declared| declared.process_strategy == ProcessStrategy::PerTurn);
    let failed_since = known
        .checked_at
        .is_some_and(|checked| checked > agent.updated_at());
    Candidate {
        agent_id: agent.agent_id().clone(),
        project_id: agent.project_id().clone(),
        runtime_id: agent.runtime_id().clone(),
        state: agent.state(),
        capabilities: declared_by(agent, capabilities.as_ref()),
        idle: sessions.is_idle(agent.agent_id()),
        runtime_registered: runtime.is_some(),
        runtime_unavailable: (known.state == HealthState::Unavailable
            && (!live || (per_turn && failed_since)))
            .then(|| {
                known
                    .code
                    .clone()
                    .unwrap_or_else(|| "health check failed".to_owned())
            })
            .or(held),
    }
}

/// What the Agent offers a Task. A task typed into a terminal gets no stream,
/// interrupt, handoff, model switch or heartbeat, and its end is the quiet
/// period of the terminal (ADR 0032).
fn declared_by(agent: &Agent, capabilities: Option<&RuntimeCapabilities>) -> Vec<&'static str> {
    let declared = capabilities
        .map(RuntimeCapabilities::declared)
        .unwrap_or_default();
    if agent.interaction() == InteractionMode::Structured {
        return declared;
    }
    declared
        .into_iter()
        .filter(|name| *name == "interactive_terminal")
        .chain(["turn_completion"])
        .collect()
}

/// Types a Task into the terminal of a session and presses Enter. The paste is
/// bracketed, so the lines of a Task do not submit it one by one.
fn type_task(
    runtime: &dyn RuntimeSession,
    input: &str,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let Some(terminal) = runtime.terminal() else {
        return Err(cortex_domain::runtime::unsupported_in_terminal_mode(
            correlation_id,
        ));
    };
    terminal.write(
        &[&PASTE_START[..], input.as_bytes(), &PASTE_END[..]].concat(),
        correlation_id,
    )?;
    thread::sleep(ENTER_AFTER_PASTE);
    terminal.write(&[ENTER], correlation_id)
}

/// The routing policy of `task`: the behaviors of its project (TODO S12).
fn routing_policy(
    behaviors: &BehaviorCatalog,
    task: &Task,
) -> cortex_domain::routing::RoutingPolicy {
    behaviors
        .resolve(Some(task.project_id()), None)
        .routing_policy(task.task_type())
}

/// The Agent the Router chose for `task_id` failed a hard filter when read
/// again before its claim (ADR 0029): a lost race, refused like one.
fn stale_candidate(
    task_id: &TaskId,
    exclusion: &Exclusion,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "routing.candidate_stale",
        ErrorCategory::User,
        format!(
            "agent {} no longer passes the route decided for task {task_id}: {} ({})",
            exclusion.agent_id,
            exclusion.message,
            exclusion.code.as_str()
        ),
        correlation_id,
    )
}

/// `BUSY → READY` for the attempt, once its Session has no turn of it
/// running. Whether the Agent was released.
pub(crate) fn release(
    agents: &AgentManager,
    sessions: &SessionRegistry,
    log: &dyn LogPort,
    agent_id: &AgentId,
    execution_id: &ExecutionId,
    reason: &str,
    correlation_id: &CorrelationId,
) -> bool {
    match agents.release_execution(
        agent_id,
        execution_id,
        reason,
        correlation_id,
        || sessions.turns_done(agent_id, execution_id),
        || sessions.unbind(agent_id, execution_id),
    ) {
        Ok(released) => released.is_some(),
        Err(error) => {
            log_problem(log, "orchestrator.release_failed", Some(agent_id), &error);
            false
        }
    }
}

/// Who decided, as the Core resolved the caller (ADR 0020 §2.5).
pub(crate) fn approver_of(context: &CallContext) -> Approver {
    Approver {
        origin: context.origin().as_str().to_owned(),
        caller: context.caller().describe(),
    }
}

pub(crate) fn valid_note(
    note: Option<&str>,
    correlation_id: &CorrelationId,
) -> Result<Option<String>, CortexError> {
    parse_note(note).map_err(|reason| {
        CortexError::new(
            "validation.invalid_arguments",
            ErrorCategory::User,
            format!("The note is not valid: {reason}"),
            correlation_id,
        )
    })
}

fn log_problem(
    log: &dyn LogPort,
    event: &'static str,
    agent_id: Option<&AgentId>,
    error: &CortexError,
) {
    let mut record = LogRecord::new(LogLevel::Error, MODULE, event, error.correlation_id())
        .field("code", error.code())
        .field("message", error.message());
    if let Some(agent_id) = agent_id {
        record = record.field("agent_id", agent_id.as_str());
    }
    log.log(record);
}

/// The class of a failure to instruct a runtime: an integration problem, a
/// runtime still busy with a turn or a session that moved may pass; anything
/// else will not.
fn class_of(error: &CortexError) -> FailureClass {
    match (error.category(), error.code()) {
        (ErrorCategory::Integration, _)
        | (_, "runtime.turn_in_progress" | "agent.state_conflict") => FailureClass::Retryable,
        (ErrorCategory::User | ErrorCategory::Internal, _) => FailureClass::Fatal,
    }
}

/// How an attempt ends when its Agent no longer hosts it (Plan §9.7): a stop
/// cancels it (the Task waits again without spending a retry); a crash or a
/// failure of the Agent crashes or fails it, retryable; an Agent back in
/// `READY`, or gone, means the fact that ended the attempt was lost, which
/// the retry policy treats like a crash.
fn end_without_agent(
    state: Option<AgentState>,
    reason: &str,
    failure_code: Option<&str>,
) -> AttemptEnd {
    match state {
        Some(AgentState::Stopping | AgentState::Stopped) => AttemptEnd {
            outcome: AttemptOutcome::Cancelled,
            cause: Some(Cause::new("agent.stopped", reason)),
            failure_class: None,
            result: None,
        },
        Some(AgentState::Failed) => AttemptEnd {
            outcome: AttemptOutcome::Failed,
            cause: Some(Cause::new(failure_code.unwrap_or("agent.failed"), reason)),
            failure_class: Some(FailureClass::Retryable),
            result: None,
        },
        Some(AgentState::Crashed) => AttemptEnd {
            outcome: AttemptOutcome::Crashed,
            cause: Some(Cause::new(failure_code.unwrap_or("agent.crashed"), reason)),
            failure_class: Some(FailureClass::Retryable),
            result: None,
        },
        _ => AttemptEnd {
            outcome: AttemptOutcome::Crashed,
            cause: Some(Cause::new(
                "orchestrator.attempt_lost",
                "The agent no longer hosts the attempt and its end was not recorded",
            )),
            failure_class: Some(FailureClass::Retryable),
            result: None,
        },
    }
}

/// The parts of the Core the orchestration works with, shared by the facts
/// handler and the dispatcher thread.
pub(crate) struct Orchestration {
    pub(crate) orchestrator: Arc<Orchestrator>,
    pub(crate) agents: Arc<AgentManager>,
    pub(crate) sessions: Arc<SessionRegistry>,
    pub(crate) runtimes: Arc<dyn RuntimeRegistryPort>,
    pub(crate) clock: Arc<dyn ClockPort>,
    pub(crate) ids: Arc<dyn IdPort>,
    pub(crate) log: Arc<dyn LogPort>,
    /// Held by a round from its read to its last claim (ADR 0024): rounds
    /// never decide on what another one is claiming, and none holds it while
    /// a runtime is called.
    pub(crate) claiming: Mutex<()>,
    pub(crate) signal: Arc<Signal>,
    /// For the routing policy of each Task (TODO 11.3, S12).
    pub(crate) behaviors: Arc<crate::LiveBehaviors>,
    /// The last known health of each runtime, a hard filter of the Router.
    pub(crate) health: Arc<RuntimeHealthBoard>,
    /// The verifications of attempts whose turn ended well (ADR 0020).
    pub(crate) verifications: Arc<Verifications>,
    /// Adds the count of waiting messages to the Task's turn (ADR 0025).
    pub(crate) notifier: Arc<InboxNotifier>,
    /// Checks the artifacts a Task receives against the project's files
    /// (S10, ADR 0026).
    pub(crate) sealer: Arc<dyn OutputSealer>,
    /// Where the projects' folders are.
    pub(crate) projects: Arc<dyn ProjectRepository>,
    /// The worktrees isolated Tasks run in (S11, ADR 0027).
    pub(crate) workspaces: Arc<dyn WorkspacePort>,
    /// The model of each attempt's turn (S13.1, ADR 0030).
    pub(crate) models: Arc<ModelRouting>,
    /// Where the Task a turn starts with is kept for the console feed.
    pub(crate) transcripts: Arc<dyn TranscriptStore>,
    /// For the report of a failed turn (WIT-58): its fact and the notice to
    /// the project's coordinator.
    pub(crate) api: Weak<CortexApi>,
    /// Which account each Agent runs on (WIT-60): one that cannot take work
    /// leaves the routing.
    pub(crate) accounts: Arc<Accounts>,
}

/// Turns the facts that end an attempt into Orchestrator decisions, and
/// wakes the dispatcher when an Agent or a Task may have become available.
/// It runs on the publisher's thread, inside the command that published: it
/// only records (no runtime is called) and never stops an Agent.
pub(crate) struct TaskFacts(pub(crate) Arc<Orchestration>);

impl EventSubscriber for TaskFacts {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        let orchestration = &self.0;
        match event.event_type {
            event_types::SESSION_TURN_COMPLETED | event_types::SESSION_TURN_FAILED => {
                if let Some(execution_id) = text(event, "execution_id") {
                    orchestration.turn_ended(event, &ExecutionId::from_string(execution_id));
                } else if event.event_type == event_types::SESSION_TURN_FAILED {
                    // A turn outside any Task (a chat): reported, nothing retried.
                    orchestration.report_failure(event, runtime_errors::kind_of(event), None);
                }
                orchestration.signal.wake();
            }
            event_types::AGENT_STATE_CHANGED => {
                if text(event, "from") == Some("BUSY")
                    && text(event, "to") != Some("READY")
                    && let Some(execution_id) = text(event, "execution_id")
                {
                    orchestration.left_busy(event, &ExecutionId::from_string(execution_id));
                }
                orchestration.signal.wake();
            }
            // A runtime that became available may route a waiting Task.
            event_types::AGENT_REMOVED
            | event_types::SESSION_CLOSED
            | event_types::SESSION_LOST
            | event_types::TASK_READY
            // A resumed Objective, or a Task moved to another Agent, may be
            // dispatchable now (S15).
            | event_types::OBJECTIVE_RESUMED
            | event_types::TASK_REASSIGNED
            | event_types::RUNTIME_HEALTH_CHANGED => orchestration.signal.wake(),
            _ => {}
        }
        Ok(())
    }
}

fn text<'a>(event: &'a Event, field: &str) -> Option<&'a str> {
    event.payload.get(field).and_then(|value| value.as_str())
}

impl Orchestration {
    /// The turn of the attempt ended: the Orchestrator decides the Task, then
    /// the Agent is released (its Session has no turn of the attempt left).
    /// A turn of an attempt the user already cancelled only releases it.
    fn turn_ended(&self, event: &Event, execution_id: &ExecutionId) {
        let recorded = if event.event_type == event_types::SESSION_TURN_COMPLETED {
            let candidate = ResultText {
                text: text(event, "result").map(str::to_owned),
                truncated: event
                    .payload
                    .get("result_truncated")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
            };
            match self.verify_turn(event, execution_id, candidate) {
                Some(recorded) => recorded,
                // The Verifier holds the attempt now and releases its Agent.
                None => return,
            }
        } else {
            // Classified, sent to another model or runtime after a limit or a
            // refused credential, and reported at once (WIT-58, ADR 0057).
            let kind = runtime_errors::kind_of(event);
            let turn = self.failed_turn(
                execution_id,
                kind,
                text(event, "message").unwrap_or("The turn failed"),
                &event.correlation_id,
            );
            let recorded = self
                .orchestrator
                .finish_attempt_with_fallback(
                    execution_id,
                    turn.end.clone(),
                    turn.fallback.clone(),
                    &event.correlation_id,
                )
                .map(drop);
            self.report_failure(event, kind, Some(&turn));
            recorded
        };
        if let Err(error) = recorded {
            log_problem(
                self.log.as_ref(),
                "orchestrator.fact_not_recorded",
                None,
                &error,
            );
        }
        if let Some(agent_id) = text(event, "agent_id") {
            release(
                &self.agents,
                &self.sessions,
                self.log.as_ref(),
                &AgentId::from_string(agent_id),
                execution_id,
                "task attempt ended",
                &event.correlation_id,
            );
        }
    }

    /// The turn of the running attempt ended well (ADR 0020): its project's
    /// verification starts, or, without one, the Task waits for a person.
    /// `None` when the Verifier took the attempt and will release its Agent;
    /// otherwise what was recorded, after which the Agent is released.
    fn verify_turn(
        &self,
        event: &Event,
        execution_id: &ExecutionId,
        candidate: ResultText,
    ) -> Option<Result<(), CortexError>> {
        let correlation_id = &event.correlation_id;
        let (task, attempt) = match self.running_task(execution_id, correlation_id) {
            Ok(Some(running)) => running,
            Ok(None) => return Some(Ok(())),
            Err(error) => return Some(Err(error)),
        };
        let Some(spec) = self.verifications.spec_for(task.project_id()) else {
            return Some(
                self.orchestrator
                    .complete_without_verification(execution_id, candidate, correlation_id)
                    .map(drop),
            );
        };
        match self.orchestrator.begin_verification(
            execution_id,
            snapshot(&spec),
            candidate,
            correlation_id,
        ) {
            Ok(true) => {
                // Refused once the Core drains: the stop of the Agent then
                // ends the attempt, so the Agent is not released here either.
                self.verifications.start(Run {
                    execution_id: execution_id.clone(),
                    task_id: task.task_id().clone(),
                    agent_id: attempt.agent_id().clone(),
                    session_id: attempt.session_id().clone(),
                    project_id: task.project_id().clone(),
                    spec,
                    // What an isolated attempt did is in its worktree.
                    workspace: attempt.workspace().map(|workspace| workspace.path.clone()),
                });
                None
            }
            Ok(false) => Some(Ok(())),
            Err(error) => Some(Err(error)),
        }
    }

    /// The running Execution `execution_id` and its Task.
    fn running_task(
        &self,
        execution_id: &ExecutionId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<(Task, Execution)>, CortexError> {
        Ok(self
            .orchestrator
            .list(correlation_id)?
            .iter()
            .find_map(|objective| {
                let execution = objective
                    .execution(execution_id)
                    .filter(|execution| execution.is_running())?;
                let task = objective.task(execution.task_id())?;
                Some((task.clone(), execution.clone()))
            }))
    }

    /// The Agent left `BUSY` without the turn's end: stopped (the attempt is
    /// `CANCELLED`, the Task waits again) or crashed/failed (the retry
    /// policy decides). A verification of the attempt ends its tree.
    fn left_busy(&self, event: &Event, execution_id: &ExecutionId) {
        let reason = text(event, "reason").unwrap_or("the agent left BUSY");
        let to = match text(event, "to") {
            Some("STOPPING") => AgentState::Stopping,
            Some("CRASHED") => AgentState::Crashed,
            Some("FAILED") => AgentState::Failed,
            _ => return,
        };
        let end = end_without_agent(Some(to), reason, text(event, "failure_code"));
        if let Err(error) =
            self.orchestrator
                .finish_attempt(execution_id, end, &event.correlation_id)
        {
            log_problem(
                self.log.as_ref(),
                "orchestrator.fact_not_recorded",
                None,
                &error,
            );
        }
        self.verifications.cancel(execution_id);
    }

    /// One pass of the dispatcher: the light reconciliation of attempts whose
    /// Agent no longer hosts them (a fact that could not be recorded), the
    /// claim of every assignment of the dispatch rule now, then the
    /// instruction of each claimed attempt. The read, the decisions and the
    /// claims happen under `claiming`, so concurrent rounds never decide on
    /// what another one is claiming and a repeated fact finds its Task
    /// already taken (ADR 0024); only the instructions call runtimes, after
    /// it is released. Returns how long until a Task's backoff ends (`None`:
    /// nothing scheduled) and whether something failed, after which the next
    /// round waits `RETRY_AFTER_ERROR` instead of following every wake-up.
    fn round(&self) -> Round {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        let claiming = self.claiming.lock().unwrap_or_else(PoisonError::into_inner);
        let read = self
            .orchestrator
            .list(&correlation_id)
            .and_then(|objectives| {
                self.agents
                    .list(&correlation_id)
                    .map(|agents| (objectives, agents))
            });
        let (objectives, agents) = match read {
            Ok(read) => read,
            Err(error) => {
                log_problem(
                    self.log.as_ref(),
                    "orchestrator.dispatch_failed",
                    None,
                    &error,
                );
                return Round {
                    next: None,
                    trouble: true,
                };
            }
        };
        let mut trouble = !self.sweep(&objectives, &agents, &correlation_id);
        let now = self.clock.now();
        let candidates = candidates(
            &agents,
            &self.sessions,
            self.runtimes.as_ref(),
            &self.health,
            &self.accounts,
            now,
            &correlation_id,
        );
        let mut claimed = Vec::new();
        for decided in schedule(
            &objectives,
            &candidates,
            self.orchestrator.limits(),
            now,
            |task| routing_policy(&self.behaviors.current(), task),
            &correlation_id,
        ) {
            let Decision::Dispatch(assignment) = decided.decision else {
                continue;
            };
            // The tree of an earlier verification of the Task is still ending:
            // a new attempt waits for it to leave the folder (ADR 0020).
            if self.verifications.runs_for(&assignment.task_id) {
                continue;
            }
            let task = objectives
                .iter()
                .flat_map(|objective| objective.tasks())
                .find(|task| *task.task_id() == assignment.task_id)
                .expect("the scheduler assigns only the tasks it was given");
            match self.claim(&assignment, task, &correlation_id) {
                Ok(attempt) => claimed.push(attempt),
                Err(Unclaimed::Lost) => {}
                Err(Unclaimed::Trouble) => trouble = true,
            }
        }
        drop(claiming);
        let models = self.models_of(&claimed, &correlation_id);
        for (attempt, model) in claimed.into_iter().zip(models) {
            let (agent_id, execution_id) = (attempt.agent_id.clone(), attempt.execution_id.clone());
            // A defect while instructing one attempt never strands the
            // others claimed with it: it ends this one, and the round goes on.
            trouble |= !panic::catch_unwind(AssertUnwindSafe(|| {
                self.instruct(attempt, model, &correlation_id)
            }))
            .unwrap_or_else(|_| {
                self.fail(
                    &agent_id,
                    &execution_id,
                    &panicked("instructing the attempt", &correlation_id),
                    &correlation_id,
                );
                false
            });
        }
        let next = objectives
            .iter()
            .flat_map(|objective| objective.tasks())
            .filter(|task| task.status() == TaskState::Ready)
            .filter_map(Task::not_before)
            .filter(|at| *at > now)
            .min()
            .map(|at| {
                Duration::from_millis(
                    u64::try_from(at.as_unix_millis() - now.as_unix_millis()).unwrap_or(0),
                )
            });
        Round { next, trouble }
    }

    /// Ends every running attempt whose Agent no longer hosts it (Plan §31.3:
    /// the reconciliation of a divergence). It happens only when the fact
    /// that ended the attempt could not be recorded: the dispatcher runs
    /// alone, so no attempt of its own is half-made here, and every other
    /// path ends the attempt before or as the Agent leaves `BUSY`. Whether
    /// every end was recorded.
    fn sweep(
        &self,
        objectives: &[Objective],
        agents: &[Agent],
        correlation_id: &CorrelationId,
    ) -> bool {
        let mut recorded = true;
        for attempt in objectives
            .iter()
            .flat_map(Objective::executions)
            .filter(|execution| execution.is_running())
        {
            let agent = agents
                .iter()
                .find(|agent| agent.agent_id() == attempt.agent_id());
            if agent
                .is_some_and(|agent| agent.current_execution_id() == Some(attempt.execution_id()))
            {
                continue;
            }
            let end = end_without_agent(
                agent.map(Agent::state),
                "reconciled: the agent no longer hosts the attempt",
                agent.and_then(Agent::last_failure).map(AgentFailure::code),
            );
            if let Err(error) =
                self.orchestrator
                    .finish_attempt(attempt.execution_id(), end, correlation_id)
            {
                log_problem(
                    self.log.as_ref(),
                    "orchestrator.fact_not_recorded",
                    Some(attempt.agent_id()),
                    &error,
                );
                recorded = false;
            }
            self.verifications.cancel(attempt.execution_id());
        }
        recorded
    }

    /// The Agent of a started attempt no longer hosts it (stopped, crashed or
    /// failed before the Task was sent): the attempt ends as that fact says.
    fn lost(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        correlation_id: &CorrelationId,
    ) -> bool {
        let agent = self.agents.get(agent_id, correlation_id).ok();
        let end = end_without_agent(
            agent.as_ref().map(Agent::state),
            "the agent left BUSY before the task was sent",
            agent
                .as_ref()
                .and_then(Agent::last_failure)
                .map(AgentFailure::code),
        );
        match self
            .orchestrator
            .finish_attempt(execution_id, end, correlation_id)
        {
            Ok(_) => true,
            Err(error) => {
                log_problem(
                    self.log.as_ref(),
                    "orchestrator.fact_not_recorded",
                    Some(agent_id),
                    &error,
                );
                false
            }
        }
    }

    /// Whether the Agent is still `BUSY` with the attempt.
    fn hosts(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        correlation_id: &CorrelationId,
    ) -> bool {
        self.agents
            .get(agent_id, correlation_id)
            .is_ok_and(|agent| agent.current_execution_id() == Some(execution_id))
    }

    /// Claims the attempt before any runtime is called: the Agent (`READY →
    /// BUSY`, bound to its Session), then the Task (`READY → RUNNING`, within
    /// the ceilings, ADR 0024). The Execution it starts is the reservation:
    /// it holds the Agent and the place until it ends. A step that loses a
    /// race (the Agent moved, the Task was cancelled or lost its place)
    /// undoes the one before it. The Router decided on what the round read
    /// first: under the Agent Manager's lock, the Agent read again must still
    /// pass every hard filter, or nothing is reserved and the next round
    /// decides again (`routing.candidate_stale`, ADR 0029); another Agent
    /// never takes its place here.
    fn claim(
        &self,
        assignment: &Assignment,
        task: &Task,
        correlation_id: &CorrelationId,
    ) -> Result<Claimed, Unclaimed> {
        let Assignment {
            task_id,
            agent_id,
            route,
        } = assignment;
        let execution_id = ExecutionId::generate(self.ids.as_ref());
        // Recorded with the attempt it starts, and published with it.
        let routing = RoutingDecision {
            decision_id: RoutingDecisionId::generate(self.ids.as_ref()),
            task_id: task_id.clone(),
            decided_at: self.clock.now(),
            correlation_id: correlation_id.clone(),
            route: route.clone(),
        };
        let mut bound = None;
        let claimed = self.agents.request_busy(
            agent_id,
            &execution_id,
            "task dispatched",
            correlation_id,
            |agent| {
                let held =
                    self.accounts
                        .unavailable_reason(agent, self.clock.now(), correlation_id);
                let now = candidate(
                    agent,
                    &self.sessions,
                    self.runtimes.as_ref(),
                    &self.health,
                    held,
                );
                let policy = routing_policy(&self.behaviors.current(), task);
                if let Some(exclusion) = routing::recheck(task, &now, route.mode, &policy) {
                    return Err(stale_candidate(task_id, &exclusion, correlation_id));
                }
                bound = Some(self.sessions.bind_execution(
                    agent.agent_id(),
                    &execution_id,
                    task_id,
                    correlation_id,
                )?);
                Ok(())
            },
        );
        let agent = match claimed {
            Ok(agent) => agent,
            Err(error) => {
                if bound.is_some() {
                    self.sessions.unbind(agent_id, &execution_id);
                }
                self.log_skipped(task_id, agent_id, &error);
                // A refused claim is a lost race; a failed write is trouble.
                return Err(if error.category() == ErrorCategory::User {
                    Unclaimed::Lost
                } else {
                    Unclaimed::Trouble
                });
            }
        };
        let ticket = bound.expect("a claimed agent was bound");
        let started = self.orchestrator.start_attempt(
            task_id,
            AttemptStart {
                execution_id: execution_id.clone(),
                agent_id: agent_id.clone(),
                runtime_id: agent.runtime_id().clone(),
                session_id: ticket.session_id.clone(),
                process_refs: ticket.runtime.process_id().into_iter().collect(),
                routing: Some(routing),
            },
            correlation_id,
        );
        match started {
            Ok(Some(objective)) => Ok(Claimed {
                task_id: task_id.clone(),
                agent_id: agent_id.clone(),
                execution_id,
                objective,
            }),
            Ok(None) => {
                self.release(
                    agent_id,
                    &execution_id,
                    "task no longer startable",
                    correlation_id,
                );
                Err(Unclaimed::Lost)
            }
            Err(error) => {
                log_problem(
                    self.log.as_ref(),
                    "orchestrator.dispatch_failed",
                    Some(agent_id),
                    &error,
                );
                self.release(
                    agent_id,
                    &execution_id,
                    "attempt not recorded",
                    correlation_id,
                );
                Err(Unclaimed::Trouble)
            }
        }
    }

    /// The model of each claimed attempt (S13.1, ADR 0030), in their order. The
    /// router is slow on a CPU: the attempts ask it at once, so the round waits
    /// for the slowest answer, not for their sum.
    fn models_of(
        &self,
        claimed: &[Claimed],
        correlation_id: &CorrelationId,
    ) -> Vec<Option<ModelDecision>> {
        let model_of = |attempt: &Claimed| {
            let runtime = attempt
                .objective
                .executions_of(&attempt.task_id)
                .into_iter()
                .find(|execution| execution.execution_id() == &attempt.execution_id)
                .and_then(|execution| self.runtimes.runtime(execution.runtime_id()))?;
            self.models.decide(
                &attempt.objective,
                &attempt.task_id,
                &attempt.execution_id,
                runtime.as_ref(),
                correlation_id,
            )
        };
        if claimed.len() < 2 {
            return claimed.iter().map(model_of).collect();
        }
        thread::scope(|scope| {
            let asked: Vec<_> = claimed
                .iter()
                .map(|attempt| {
                    thread::Builder::new()
                        .name("cortex-model-decision".to_owned())
                        .spawn_scoped(scope, || model_of(attempt))
                        .map_err(|_| attempt)
                })
                .collect();
            asked
                .into_iter()
                // A thread the OS refused, or one that panicked, decides here.
                .map(|asked| match asked {
                    Ok(handle) => handle.join().ok().flatten(),
                    Err(attempt) => model_of(attempt),
                })
                .collect()
        })
    }

    /// Sends the Task of a claimed attempt. A failed send ends the attempt
    /// `FAILED` and the retry policy decides. `false` when something could
    /// not be recorded.
    fn instruct(
        &self,
        claimed: Claimed,
        model: Option<ModelDecision>,
        correlation_id: &CorrelationId,
    ) -> bool {
        let Claimed {
            task_id,
            agent_id,
            execution_id,
            objective,
        } = claimed;
        let (task_id, agent_id) = (&task_id, &agent_id);
        // A stop or a crash since the claim (before the attempt started, its
        // end found no attempt to end) ends it now, as the Agent's state says.
        if !self.hosts(agent_id, &execution_id, correlation_id) {
            return self.lost(agent_id, &execution_id, correlation_id);
        }
        let context = match self.handoff_context(
            &objective,
            task_id,
            agent_id,
            &execution_id,
            correlation_id,
        ) {
            Ok(context) => context,
            // The Task never goes to a runtime that cannot take its handoffs
            // without them.
            Err(error) => return self.fail(agent_id, &execution_id, &error, correlation_id),
        };
        let workspace = match self.workspace(&objective, task_id, &execution_id, correlation_id) {
            Ok(workspace) => workspace,
            // `workspace.*`: the Task waits BLOCKED for a person.
            Err(error) => return self.fail(agent_id, &execution_id, &error, correlation_id),
        };
        let instruction = objective
            .instruction_for(task_id, &context.text)
            .expect("the started task is in its objective");
        let input = self.notifier.notify(agent_id, &instruction, correlation_id);
        let turn = match self
            .sessions
            .begin_turn(agent_id, Some(&execution_id), correlation_id)
        {
            Ok(turn) => turn,
            Err(error) => {
                if !self.hosts(agent_id, &execution_id, correlation_id) {
                    return self.lost(agent_id, &execution_id, correlation_id);
                }
                return self.fail(agent_id, &execution_id, &error, correlation_id);
            }
        };
        // The user may have cancelled the Task between its start and now.
        if !self.still_running(task_id, &execution_id, correlation_id) {
            self.sessions.abandon_turn(agent_id, &turn.session_id);
            self.release(agent_id, &execution_id, "task cancelled", correlation_id);
            return true;
        }
        // A terminal session cannot switch model: its Task never carries one.
        let terminal = turn.runtime.terminal().is_some();
        // The model goes to the session at the turn boundary, before the turn,
        // and is recorded with what the runtime resolved it to.
        if let Some(decision) = model.filter(|_| !terminal) {
            let switched = panic::catch_unwind(AssertUnwindSafe(|| {
                turn.runtime.set_model(&decision.model, correlation_id)
            }))
            .unwrap_or_else(|_| Err(panicked("switching the model", correlation_id)));
            let decision = ModelDecision {
                resolved: switched.as_ref().ok().cloned().flatten(),
                ..decision
            };
            if let Err(error) =
                self.orchestrator
                    .record_model(&execution_id, decision, correlation_id)
            {
                log_problem(
                    self.log.as_ref(),
                    "orchestrator.fact_not_recorded",
                    Some(agent_id),
                    &error,
                );
            }
            if let Err(error) = switched {
                self.sessions.abandon_turn(agent_id, &turn.session_id);
                return self.fail(agent_id, &execution_id, &error, correlation_id);
            }
        }
        // Before the send, so the feed shows the Task ahead of what it causes.
        // It is the instruction without the notice of the inbox. Recording
        // never fails and never holds the send.
        keep(
            &self.sessions,
            self.transcripts.as_ref(),
            &Redactor::default(),
            agent_id,
            Some(&turn.session_id),
            FeedEntry::Message {
                from: FeedSender::Task {
                    task_id: task_id.as_str().to_owned(),
                    title: objective
                        .task(task_id)
                        .map(|task| task.title().to_owned())
                        .unwrap_or_default(),
                },
                text: instruction,
                voice: None,
            },
        );
        // An adapter that panics refuses the Task like one that errs, so its
        // turn is given back and the Agent released.
        let sent = panic::catch_unwind(AssertUnwindSafe(|| match &workspace {
            _ if terminal => type_task(turn.runtime.as_ref(), &input, correlation_id),
            Some(workspace) => turn
                .runtime
                .send_in(&input, &workspace.path, correlation_id),
            None => turn.runtime.send(&input, correlation_id),
        }))
        .unwrap_or_else(|_| Err(panicked("sending the task", correlation_id)));
        match sent {
            Ok(()) => {
                // A cancellation that came between the check above and the
                // send could not interrupt a turn that had not started yet.
                if !terminal
                    && !self.still_running(task_id, &execution_id, correlation_id)
                    && let Err(error) = turn.runtime.interrupt(correlation_id)
                {
                    log_problem(
                        self.log.as_ref(),
                        "orchestrator.interrupt_failed",
                        Some(agent_id),
                        &error,
                    );
                }
                if let Some(process_id) = turn.runtime.process_id()
                    && let Err(error) =
                        self.orchestrator
                            .add_process_ref(&execution_id, process_id, correlation_id)
                {
                    log_problem(
                        self.log.as_ref(),
                        "orchestrator.fact_not_recorded",
                        Some(agent_id),
                        &error,
                    );
                }
                self.log.log(
                    LogRecord::new(
                        LogLevel::Info,
                        MODULE,
                        "orchestrator.task_dispatched",
                        correlation_id,
                    )
                    .field("task_id", task_id.as_str())
                    .field("agent_id", agent_id.as_str())
                    .field("execution_id", execution_id.as_str()),
                );
                true
            }
            Err(error) => {
                self.sessions.abandon_turn(agent_id, &turn.session_id);
                self.fail(agent_id, &execution_id, &error, correlation_id)
            }
        }
    }

    /// The worktree the attempt of an isolated Task runs in (ADR 0027): the
    /// Task's own, prepared from its project's repository with what earlier
    /// attempts left in it, and recorded on the Execution, its owner, before
    /// the turn is sent. `None` for a Task that runs in the project folder.
    ///
    /// shortcut: it is prepared on the dispatcher's thread, so a slow first
    /// checkout holds back the other instructions of the round; move it to a
    /// worker when large repositories are in use.
    fn workspace(
        &self,
        objective: &Objective,
        task_id: &TaskId,
        execution_id: &ExecutionId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Workspace>, CortexError> {
        let Some(task) = objective
            .task(task_id)
            .filter(|task| task.requires_isolation())
        else {
            return Ok(None);
        };
        let project = self
            .projects
            .get(task.project_id(), correlation_id)?
            .ok_or_else(|| project_not_found(task.project_id(), correlation_id))?;
        let earlier = objective
            .executions_of(task_id)
            .into_iter()
            .rev()
            .find_map(Execution::workspace);
        let workspace =
            self.workspaces
                .prepare(project.root_path(), task_id, earlier, correlation_id)?;
        self.orchestrator
            .record_workspace(execution_id, workspace.clone(), correlation_id)?;
        self.log.log(
            LogRecord::new(
                LogLevel::Info,
                MODULE,
                "orchestrator.workspace_prepared",
                correlation_id,
            )
            .field("task_id", task_id.as_str())
            .field("execution_id", execution_id.as_str())
            .field("branch", workspace.branch.as_str())
            .field("base", workspace.base.as_str()),
        );
        Ok(Some(workspace))
    }

    /// The block of handoffs the Task's input carries (S10, ADR 0026): one
    /// per dependency, from the attempt that completed it, each artifact
    /// checked against the project's files just now. Empty for a Task without
    /// dependencies. `handoff.unsupported` when the Agent's runtime does not
    /// declare `context_handoff`: the scheduler never routes such a Task
    /// there, so this is the guard for a runtime that changed since.
    fn handoff_context(
        &self,
        objective: &Objective,
        task_id: &TaskId,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        correlation_id: &CorrelationId,
    ) -> Result<Context, CortexError> {
        let incoming = objective.incoming_handoffs(task_id);
        if incoming.is_empty() {
            return Ok(Context::default());
        }
        let agent = self.agents.get(agent_id, correlation_id)?;
        let supported = self
            .runtimes
            .runtime(agent.runtime_id())
            .is_some_and(|runtime| runtime.capabilities().context_handoff);
        if !supported {
            return Err(CortexError::new(
                "handoff.unsupported",
                ErrorCategory::User,
                format!(
                    "Runtime \"{}\" does not declare `{}`, so it cannot take the results of the tasks this one depends on",
                    agent.runtime_id(),
                    handoff::CAPABILITY
                ),
                correlation_id,
            )
            .with_remediation("Run the task on a runtime that declares `context_handoff`."));
        }
        let mut changed = 0;
        let mut unavailable = 0;
        let mut undelivered = 0;
        let checked: Vec<Checked> = incoming
            .into_iter()
            .map(|incoming| {
                let artifacts: Vec<ArtifactState> = match &incoming.handoff {
                    Ok(Handoff {
                        outcome: HandoffOutcome::Completed(delivery),
                        ..
                    }) => delivery
                        .artifacts
                        .iter()
                        .map(|artifact| {
                            self.sealer.check(
                                objective.project_id(),
                                incoming.workspace.as_deref(),
                                artifact,
                            )
                        })
                        .collect(),
                    Ok(_) | Err(_) => {
                        undelivered += 1;
                        Vec::new()
                    }
                };
                changed += artifacts
                    .iter()
                    .filter(|state| **state == ArtifactState::Changed)
                    .count();
                unavailable += artifacts
                    .iter()
                    .filter(|state| matches!(state, ArtifactState::Unavailable(_)))
                    .count();
                Checked {
                    incoming,
                    artifacts,
                }
            })
            .collect();
        let context = render_context(&checked);
        let clean = changed + unavailable + undelivered + context.omitted == 0;
        self.log.log(
            LogRecord::new(
                if clean {
                    LogLevel::Info
                } else {
                    LogLevel::Warn
                },
                MODULE,
                "orchestrator.context_prepared",
                correlation_id,
            )
            .field("task_id", task_id.as_str())
            .field("execution_id", execution_id.as_str())
            .field("handoffs", checked.len().to_string())
            .field("bytes", context.text.len().to_string())
            .field("omitted", context.omitted.to_string())
            .field("undelivered", undelivered.to_string())
            .field("artifacts_changed", changed.to_string())
            .field("artifacts_unavailable", unavailable.to_string()),
        );
        Ok(context)
    }

    /// The attempt could not be instructed: it ends `FAILED` with the cause,
    /// and the Agent is released. `false` when the end could not be recorded.
    fn fail(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        error: &CortexError,
        correlation_id: &CorrelationId,
    ) -> bool {
        log_problem(
            self.log.as_ref(),
            "orchestrator.instruct_failed",
            Some(agent_id),
            error,
        );
        if let Err(recorded) = self.orchestrator.finish_attempt(
            execution_id,
            AttemptEnd {
                outcome: AttemptOutcome::Failed,
                cause: Some(Cause::from_error(error)),
                failure_class: Some(class_of(error)),
                result: None,
            },
            correlation_id,
        ) {
            log_problem(
                self.log.as_ref(),
                "orchestrator.fact_not_recorded",
                Some(agent_id),
                &recorded,
            );
            return false;
        }
        self.release(
            agent_id,
            execution_id,
            "task not instructed",
            correlation_id,
        );
        true
    }

    fn release(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        reason: &str,
        correlation_id: &CorrelationId,
    ) {
        release(
            &self.agents,
            &self.sessions,
            self.log.as_ref(),
            agent_id,
            execution_id,
            reason,
            correlation_id,
        );
    }

    fn still_running(
        &self,
        task_id: &TaskId,
        execution_id: &ExecutionId,
        correlation_id: &CorrelationId,
    ) -> bool {
        self.orchestrator
            .objective_of(task_id, correlation_id)
            .ok()
            .and_then(|objective| {
                objective
                    .running_execution(task_id)
                    .map(|execution| execution.execution_id() == execution_id)
            })
            .unwrap_or(false)
    }

    fn log_skipped(&self, task_id: &TaskId, agent_id: &AgentId, error: &CortexError) {
        self.log.log(
            LogRecord::new(
                LogLevel::Info,
                MODULE,
                "orchestrator.dispatch_skipped",
                error.correlation_id(),
            )
            .field("task_id", task_id.as_str())
            .field("agent_id", agent_id.as_str())
            .field("code", error.code())
            .field("message", error.message()),
        );
    }
}

/// An attempt a round claimed: its Agent is `BUSY` with it and bound to its
/// Session, its Task `RUNNING`; no runtime was called for it yet.
struct Claimed {
    task_id: TaskId,
    agent_id: AgentId,
    execution_id: ExecutionId,
    /// As the start stored it.
    objective: Objective,
}

/// Why an assignment was not claimed; what its claim took was given back.
enum Unclaimed {
    /// It lost a race.
    Lost,
    /// Something could not be recorded.
    Trouble,
}

/// The cause of an attempt a defect (a panic) kept from being instructed.
fn panicked(what: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "orchestrator.instruct_panicked",
        ErrorCategory::Internal,
        format!("The task was not sent: a defect while {what}"),
        correlation_id,
    )
}

/// The outcome of one round of the dispatcher.
struct Round {
    /// Until the earliest backoff of a `READY` Task ends.
    next: Option<Duration>,
    /// Something could not be read or recorded.
    trouble: bool,
}

/// How long `DRAINING` waits for the round in progress.
const PAUSE_TIMEOUT: Duration = Duration::from_secs(30);

/// What the dispatcher may do (Plan §6.6): nothing before the Core is
/// `READY`, nothing new once it drains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Paused,
    Running,
    Stopped,
}

struct SignalState {
    mode: Mode,
    /// Something changed since the last round.
    pending: bool,
    /// A round is in progress.
    in_round: bool,
}

/// Wakes the dispatcher. Waking only sets a flag, so a burst of facts costs
/// one round, and it never blocks the publisher.
pub(crate) struct Signal {
    state: Mutex<SignalState>,
    changed: Condvar,
}

impl Signal {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(SignalState {
                mode: Mode::Paused,
                pending: false,
                in_round: false,
            }),
            changed: Condvar::new(),
        }
    }

    pub(crate) fn wake(&self) {
        let mut state = self.lock();
        state.pending = true;
        self.changed.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, SignalState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The dispatcher thread (one per Core). It runs a round when woken or when
/// a backoff ends, only while the Core is `READY`.
pub(crate) struct Dispatcher {
    orchestration: Arc<Orchestration>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Dispatcher {
    pub(crate) fn start(orchestration: Arc<Orchestration>) -> Self {
        let worker = Arc::clone(&orchestration);
        let thread = thread::Builder::new()
            .name("cortex-dispatcher".to_owned())
            .spawn(move || run(&worker))
            .ok();
        if thread.is_none() {
            orchestration.log.log(
                LogRecord::new(
                    LogLevel::Error,
                    MODULE,
                    "orchestrator.dispatcher_not_started",
                    &CorrelationId::generate(orchestration.ids.as_ref()),
                )
                .field("message", "the dispatcher thread could not be created"),
            );
        }
        Self {
            orchestration,
            thread: Mutex::new(thread),
        }
    }

    /// Asks for a round: something may have become available.
    pub(crate) fn wake(&self) {
        self.orchestration.signal.wake();
    }

    /// The Core is `READY`: dispatch from now on.
    pub(crate) fn resume(&self) {
        let signal = &self.orchestration.signal;
        let mut state = signal.lock();
        if state.mode == Mode::Paused {
            state.mode = Mode::Running;
            state.pending = true;
            signal.changed.notify_all();
        }
    }

    /// The Core drains: no new dispatch, and the round in progress is over
    /// when this returns, or `PAUSE_TIMEOUT` passed (a runtime that hangs in
    /// `send`): the shutdown goes on and stops every Agent anyway.
    pub(crate) fn pause(&self) {
        let signal = &self.orchestration.signal;
        let mut state = signal.lock();
        if state.mode == Mode::Running {
            state.mode = Mode::Paused;
        }
        let (_state, waited) = signal
            .changed
            .wait_timeout_while(state, PAUSE_TIMEOUT, |state| state.in_round)
            .unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            self.orchestration.log.log(LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "orchestrator.pause_timeout",
                &CorrelationId::generate(self.orchestration.ids.as_ref()),
            ));
        }
    }

    /// Ends the thread and waits for it. Idempotent.
    pub(crate) fn stop(&self) {
        {
            let signal = &self.orchestration.signal;
            let mut state = signal.lock();
            state.mode = Mode::Stopped;
            signal.changed.notify_all();
        }
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

impl Drop for Dispatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
impl Dispatcher {
    /// Waits until no round runs or is asked for, at most 5 s: a test that
    /// counts ids or events starts from a quiet Core.
    pub(crate) fn wait_quiet(&self) {
        let signal = &self.orchestration.signal;
        let state = signal.lock();
        let _quiet = signal
            .changed
            .wait_timeout_while(state, Duration::from_secs(5), |state| {
                state.mode == Mode::Running && (state.pending || state.in_round)
            })
            .unwrap_or_else(PoisonError::into_inner);
    }
}

fn run(orchestration: &Orchestration) {
    let signal = &orchestration.signal;
    let mut next: Option<Duration> = None;
    // After a round in trouble, wake-ups wait until then.
    let mut cooldown: Option<Instant> = None;
    loop {
        {
            let mut state = signal.lock();
            loop {
                let cooling = cooldown.filter(|until| *until > Instant::now());
                match state.mode {
                    Mode::Stopped => return,
                    Mode::Running if state.pending && cooling.is_none() => break,
                    Mode::Running if cooling.is_some() => {
                        let until = cooling.expect("checked above");
                        let (woken, _) = signal
                            .changed
                            .wait_timeout(state, until.saturating_duration_since(Instant::now()))
                            .unwrap_or_else(PoisonError::into_inner);
                        state = woken;
                        if Instant::now() >= until {
                            state.pending = true;
                            cooldown = None;
                        }
                    }
                    Mode::Running => {
                        if let Some(timeout) = next {
                            let (woken, waited) = signal
                                .changed
                                .wait_timeout(state, timeout)
                                .unwrap_or_else(PoisonError::into_inner);
                            state = woken;
                            if waited.timed_out() {
                                state.pending = true;
                                next = None;
                            }
                        } else {
                            state = signal
                                .changed
                                .wait(state)
                                .unwrap_or_else(PoisonError::into_inner);
                        }
                    }
                    Mode::Paused => {
                        state = signal
                            .changed
                            .wait(state)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                }
            }
            state.pending = false;
            state.in_round = true;
        }
        // A panic in a round (an adapter's bug) must neither end dispatching
        // nor leave `in_round` set, which `pause` waits on.
        let round =
            panic::catch_unwind(AssertUnwindSafe(|| orchestration.round())).unwrap_or_else(|_| {
                orchestration.log.log(LogRecord::new(
                    LogLevel::Error,
                    MODULE,
                    "orchestrator.round_panicked",
                    &CorrelationId::generate(orchestration.ids.as_ref()),
                ));
                Round {
                    next: None,
                    trouble: true,
                }
            });
        next = round.next;
        cooldown = round.trouble.then(|| Instant::now() + RETRY_AFTER_ERROR);
        let mut state = signal.lock();
        state.in_round = false;
        signal.changed.notify_all();
    }
}

#[cfg(test)]
mod tests;
