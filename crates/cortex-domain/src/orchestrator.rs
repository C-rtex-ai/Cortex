//! Orchestrator: the only owner of the Task Lifecycle (Plan §5.6, §9.3,
//! §16.7; TODO 8.2, 8.5, 8.7). It decides, deterministically and without an
//! LLM, which Task becomes `READY`, what happens when an attempt ends (the
//! retry policy), and how a failure or a cancellation propagates to the
//! dependents; which `READY` Task goes to which `READY` Agent is the
//! [`crate::scheduler`]'s decision (ADR 0023). It never starts, instructs or
//! stops anything: the Application layer does that through the Agent
//! Manager, the Session registry and the runtime adapters, and reports back
//! the facts.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};

use crate::error::{CortexError, ErrorCategory};
use crate::event::{Event, Outbox, event_types};
use crate::execution::Execution;
use crate::flow::{CANCELLED_CAUSE, PAUSED_CAUSE, PausePolicy, Reassignment};
use crate::handoff::{Handoff, HandoffOutcome, NoOutputs, OutputSealer};
use crate::ids::{
    AgentId, ConversationId, CorrelationId, EventId, ExecutionId, ObjectiveId, ProcessId, TaskId,
};
use crate::model_routing::ModelDecision;
use crate::ports::{ClockPort, EventBusPort, IdPort, JitterPort, NoJitter, ObjectiveRepository};
use crate::routing::{RouteChoice, RoutingDecision};
use crate::runtime_error::{self, Fallback};
use crate::scheduler::{self, Load, ParallelLimits};
use crate::supervision;
use crate::task::{
    AttemptEnd, AttemptOutcome, AttemptStart, Cause, FailureClass, Objective, ObjectiveDraft,
    ResultText, Task, TaskResult, TaskState,
};
use crate::time::Timestamp;
use crate::verification::{
    Approver, DecisionKind, Evidence, HumanDecision, OutputTail, SpecSnapshot, VerificationOutcome,
    VerificationRecord, VerificationStatus,
};
use crate::workspace::{self, Integrated, Integration, WORKSPACE_CAUSE_PREFIX, Workspace};

/// The cause of a Task whose turn ended in a project without verification.
pub const NOT_CONFIGURED: &str = "verification.not_configured";
/// The prefix of every cause a verification gives; only such a `BLOCKED`
/// Task may be approved.
pub const VERIFICATION_CAUSE_PREFIX: &str = "verification.";

const SOURCE: &str = "Orchestrator";

/// An attempt a cancellation ended while it ran: its Agent is still `BUSY`
/// and must be released (or its turn interrupted) by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterruptedAttempt {
    pub task_id: TaskId,
    pub execution_id: ExecutionId,
    pub agent_id: AgentId,
}

/// The outcome of a cancellation, or of a pause that interrupts: the
/// Objective as written, and the attempts that ended while they ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cancellation {
    pub objective: Objective,
    pub interrupted: Vec<InterruptedAttempt>,
}

/// Mutations read, check and write the Objective under `mutation`, so two
/// facts about the same Task apply one after the other and a late fact finds
/// the attempt already ended. Events are queued in the [`Outbox`] once the
/// write succeeded and delivered after the lock is released, in commit order
/// (Plan §18.5); a subscriber may call back into the Orchestrator. It calls
/// no other component under its lock.
pub struct Orchestrator {
    objectives: Arc<dyn ObjectiveRepository>,
    events: Arc<dyn EventBusPort>,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdPort>,
    /// No attempt starts past them, whoever asks (ADR 0024).
    limits: ParallelLimits,
    /// Seals the outputs of an approved attempt into its handoff (ADR 0026).
    sealer: Arc<dyn OutputSealer>,
    /// Spreads the backoff of a retry (S12, ADR 0028).
    jitter: Arc<dyn JitterPort>,
    mutation: Mutex<()>,
    outbox: Outbox,
}

impl Orchestrator {
    pub fn new(
        objectives: Arc<dyn ObjectiveRepository>,
        events: Arc<dyn EventBusPort>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdPort>,
    ) -> Self {
        Self {
            objectives,
            events,
            clock,
            ids,
            limits: ParallelLimits::UNLIMITED,
            sealer: Arc::new(NoOutputs),
            jitter: Arc::new(NoJitter),
            mutation: Mutex::new(()),
            outbox: Outbox::default(),
        }
    }

    /// Who spreads the backoff of a retry. Without one, a retry waits its
    /// whole backoff.
    pub fn with_jitter(mut self, jitter: Arc<dyn JitterPort>) -> Self {
        self.jitter = jitter;
        self
    }

    /// Who seals the declared outputs of a Task when it is approved. Without
    /// one, every output is handed over as refused.
    pub fn with_sealer(mut self, sealer: Arc<dyn OutputSealer>) -> Self {
        self.sealer = sealer;
        self
    }

    /// The ceilings of running Tasks `start_attempt` holds to.
    pub fn with_limits(mut self, limits: ParallelLimits) -> Self {
        self.limits = limits;
        self
    }

    pub fn limits(&self) -> &ParallelLimits {
        &self.limits
    }

    /// Validates and stores the Objective in `conversation_id`, then moves every
    /// Task without dependencies to `READY`. Publishes `task.created` for each
    /// Task, then `task.ready`.
    pub fn create(
        &self,
        draft: ObjectiveDraft,
        conversation_id: &ConversationId,
        correlation_id: &CorrelationId,
    ) -> Result<Objective, CortexError> {
        let now = self.clock.now();
        let mut objective = Objective::plan(draft, self.ids.as_ref(), now, correlation_id)?;
        objective.assign_conversation(conversation_id.clone());
        let mut changes: Vec<Change> = objective.tasks().iter().map(Change::created).collect();
        promote_ready(&mut objective, now, &mut changes, correlation_id)?;
        {
            let _guard = lock(&self.mutation);
            self.objectives.insert(&objective, correlation_id)?;
            self.enqueue(changes, now, correlation_id);
        }
        self.flush();
        Ok(objective)
    }

    /// Gives every Objective that names no conversation the one `conversation_id`
    /// names: the boot does it once, for the Objectives written before
    /// conversations. Returns how many.
    pub fn adopt_into(
        &self,
        conversation_id: &ConversationId,
        correlation_id: &CorrelationId,
    ) -> Result<usize, CortexError> {
        let _guard = lock(&self.mutation);
        let mut adopted = 0;
        for mut objective in self.objectives.list(correlation_id)? {
            if objective.conversation_id().is_some() {
                continue;
            }
            objective.assign_conversation(conversation_id.clone());
            self.objectives.update(&objective, correlation_id)?;
            adopted += 1;
        }
        Ok(adopted)
    }

    /// Every Objective, oldest first.
    pub fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Objective>, CortexError> {
        self.objectives.list(correlation_id)
    }

    pub fn get(
        &self,
        objective_id: &ObjectiveId,
        correlation_id: &CorrelationId,
    ) -> Result<Objective, CortexError> {
        self.objectives
            .get(objective_id, correlation_id)?
            .ok_or_else(|| Objective::not_found_error(objective_id, correlation_id))
    }

    /// The Objective the Task belongs to; `task.not_found` if none.
    pub fn objective_of(
        &self,
        task_id: &TaskId,
        correlation_id: &CorrelationId,
    ) -> Result<Objective, CortexError> {
        self.objectives
            .list(correlation_id)?
            .into_iter()
            .find(|objective| objective.task(task_id).is_some())
            .ok_or_else(|| Task::not_found_error(task_id, correlation_id))
    }

    /// `READY → RUNNING` with a new Execution, if the Task is still `READY`,
    /// past its backoff, every Task it depends on is `COMPLETED`, no running
    /// Task of its project holds a lease its `paths` overlap (ADR 0027), and
    /// one more running Task of its project on `start.runtime_id` stays within
    /// the [`ParallelLimits`]. `Ok(None)` means it no longer is (cancelled,
    /// another dispatch took it, the place or the paths): nothing changed.
    /// Checked and written under the lock, so concurrent starts never pass a
    /// ceiling together, and the lease is taken in the write that starts the
    /// attempt. An `execution_id` already
    /// used by any Objective is refused (`execution.duplicate_id`): a retry
    /// is a new Execution. Publishes `task.started`.
    pub fn start_attempt(
        &self,
        task_id: &TaskId,
        start: AttemptStart,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Objective>, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let now = self.clock.now();
            let objectives = self.objectives.list(correlation_id)?;
            if objectives
                .iter()
                .any(|objective| objective.execution(&start.execution_id).is_some())
            {
                return Err(Execution::duplicate_id_error(
                    &start.execution_id,
                    correlation_id,
                ));
            }
            let load = Load::of(&objectives);
            let leased = objectives
                .iter()
                .find_map(|objective| objective.task(task_id))
                .is_some_and(|task| scheduler::lease_holder(&objectives, task).is_some());
            let mut objective = objectives
                .into_iter()
                .find(|objective| objective.task(task_id).is_some())
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            // A paused Objective starts nothing, whoever decided to: a round
            // that read it before the pause finds it here (S15, ADR 0033).
            if objective.flow().is_paused() {
                return Ok(None);
            }
            // A dependent never starts before every Task it depends on is
            // `COMPLETED`, whatever made it `READY` (ADR 0023); no Task starts
            // past a ceiling, whatever the caller decided (ADR 0024), nor on
            // paths another running Task writes (ADR 0027).
            if leased
                || !objective.task(task_id).is_some_and(|task| {
                    task.is_due(now)
                        && scheduler::dependencies_completed(&objective, task)
                        && load
                            .refusal(&self.limits, task.project_id(), &start.runtime_id)
                            .is_none()
                })
            {
                return Ok(None);
            }
            let task = objective
                .task_mut(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            let from = task
                .move_to(TaskState::Running, None, now)
                .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
            let execution_id = start.execution_id.clone();
            objective.start_execution(task_id, start, now, correlation_id)?;
            let (Some(task), Some(attempt)) =
                (objective.task(task_id), objective.execution(&execution_id))
            else {
                return Err(Task::not_found_error(task_id, correlation_id));
            };
            let mut fields = json!({
                "execution_id": attempt.execution_id().as_str(),
                "attempt_number": attempt.attempt_number(),
                "agent_id": attempt.agent_id().as_str(),
            });
            let routed = attempt
                .routing()
                .map(|decision| Change::routed(task, attempt, decision));
            if let Some(decision) = attempt.routing() {
                fields["routing_decision_ref"] = json!(decision.decision_id.as_str());
            }
            let mut change = Change::moved(task, from, "attempt started");
            for key in [
                "execution_id",
                "attempt_number",
                "agent_id",
                "routing_decision_ref",
            ] {
                if let Some(value) = fields.get(key) {
                    change.payload[key] = value.clone();
                }
            }
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(
                routed.into_iter().chain([change]).collect(),
                now,
                correlation_id,
            );
            objective
        };
        self.flush();
        Ok(Some(updated))
    }

    /// Adds a process the running attempt `execution_id` used (the turn's
    /// process of a per-turn runtime). An attempt that already ended is
    /// immutable: nothing changes then. Publishes nothing.
    pub fn add_process_ref(
        &self,
        execution_id: &ExecutionId,
        process_id: ProcessId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let _guard = lock(&self.mutation);
        let Some((mut objective, _)) = self.running(execution_id, correlation_id)? else {
            return Ok(());
        };
        let added = objective
            .running_execution_mut(execution_id)
            .is_some_and(|execution| execution.add_process(process_id));
        if added {
            self.objectives.update(&objective, correlation_id)?;
        }
        Ok(())
    }

    /// Records the worktree the running attempt `execution_id` runs in (ADR
    /// 0027), before its turn is sent: the owner of the worktree, persisted.
    /// An attempt that ended, or recorded one already, is left as it is.
    /// Publishes nothing.
    pub fn record_workspace(
        &self,
        execution_id: &ExecutionId,
        workspace: Workspace,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let _guard = lock(&self.mutation);
        let Some((mut objective, _)) = self.running(execution_id, correlation_id)? else {
            return Ok(());
        };
        let recorded = objective
            .running_execution_mut(execution_id)
            .is_some_and(|execution| execution.set_workspace(workspace));
        if recorded {
            self.objectives.update(&objective, correlation_id)?;
        }
        Ok(())
    }

    /// Records the model the running attempt `execution_id` runs on and why
    /// (S13.1, ADR 0030), before its turn is sent. An attempt that ended, or
    /// recorded one already, is left as it is. Publishes nothing.
    pub fn record_model(
        &self,
        execution_id: &ExecutionId,
        decision: ModelDecision,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let _guard = lock(&self.mutation);
        let Some((mut objective, _)) = self.running(execution_id, correlation_id)? else {
            return Ok(());
        };
        let recorded = objective
            .running_execution_mut(execution_id)
            .is_some_and(|execution| execution.set_model(decision));
        if recorded {
            self.objectives.update(&objective, correlation_id)?;
        }
        Ok(())
    }

    /// A person brought the changes of the workspace of `execution_id` into
    /// the project folder (ADR 0027): the integration is kept on its Task,
    /// once, and `task.integrated` published. Refused as
    /// [`Objective::workspace_to_integrate`] says when the Task is not
    /// `COMPLETED`, its result did not come from `execution_id` in a
    /// workspace, or it was integrated already.
    pub fn record_integration(
        &self,
        task_id: &TaskId,
        execution_id: &ExecutionId,
        integrated: Integrated,
        approver: &Approver,
        note: Option<String>,
        correlation_id: &CorrelationId,
    ) -> Result<Objective, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let mut objective = self.objective_of(task_id, correlation_id)?;
            let (_, completed_by, _) = objective.workspace_to_integrate(task_id, correlation_id)?;
            if completed_by != execution_id {
                return Err(workspace::not_integrable(
                    task_id,
                    "its result comes from another attempt than the one integrated",
                    correlation_id,
                ));
            }
            let now = self.clock.now();
            let integration = Integration {
                execution_id: execution_id.clone(),
                commit: integrated.commit,
                files: integrated.files,
                approver: approver.clone(),
                integrated_at: now,
                note,
            };
            let task = objective
                .task_mut(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            let change = Change::integrated(task, &integration);
            task.set_integration(integration);
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(vec![change], now, correlation_id);
            objective
        };
        self.flush();
        Ok(updated)
    }

    /// Ends the running attempt `execution_id` and decides the Task's next
    /// state (Plan §15.3, I-T12): `COMPLETED` with the result; back to
    /// `READY` after a cancelled attempt (its Agent was stopped) or after a
    /// retryable failure while the retry policy allows it, then no earlier
    /// than the backoff; otherwise `FAILED`, and every Task that depends on
    /// it, directly or not, fails with `task.dependency_failed`. A completed
    /// Task makes `READY` the dependents whose dependencies are all
    /// `COMPLETED`. `Ok(None)` means the attempt is unknown or already ended
    /// (a late fact): nothing changes.
    pub fn finish_attempt(
        &self,
        execution_id: &ExecutionId,
        end: AttemptEnd,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Objective>, CortexError> {
        self.finish_attempt_with_fallback(execution_id, end, None, correlation_id)
    }

    /// [`Self::finish_attempt`] for an attempt that failed on a limit or a
    /// refused credential (WIT-58): when the Task goes back to `READY`, it
    /// records `fallback`, which the Router and the model of the next turn
    /// follow, and the next attempt waits for no backoff.
    pub fn finish_attempt_with_fallback(
        &self,
        execution_id: &ExecutionId,
        end: AttemptEnd,
        fallback: Option<Fallback>,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Objective>, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let Some((mut objective, task_id)) = self.running(execution_id, correlation_id)? else {
                return Ok(None);
            };
            let now = self.clock.now();
            let mut changes = Vec::new();
            end_attempt(
                &mut objective,
                &task_id,
                execution_id,
                &end,
                None,
                fallback,
                now,
                self.jitter.as_ref(),
                &mut changes,
                correlation_id,
            )?;
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(changes, now, correlation_id);
            objective
        };
        self.flush();
        Ok(Some(updated))
    }

    /// The turn of the running attempt `execution_id` ended well in a project
    /// with a verification (ADR 0020): the attempt keeps running, now in its
    /// verification (`PENDING`), with the spec it will run and the turn's
    /// result as the candidate. Publishes `verification.started`. `false`
    /// when the attempt is not running any more or already verifies (a late
    /// or repeated fact): nothing changes.
    pub fn begin_verification(
        &self,
        execution_id: &ExecutionId,
        spec: SpecSnapshot,
        candidate_result: ResultText,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        {
            let _guard = lock(&self.mutation);
            let Some((mut objective, task_id)) = self.running(execution_id, correlation_id)? else {
                return Ok(false);
            };
            let now = self.clock.now();
            let started = objective
                .running_execution_mut(execution_id)
                .ok_or_else(|| Task::not_found_error(&task_id, correlation_id))?
                .set_verification(VerificationRecord::pending(spec, candidate_result));
            if !started {
                return Ok(false);
            }
            let change = Change::verification(
                &objective,
                &task_id,
                execution_id,
                event_types::VERIFICATION_STARTED,
                correlation_id,
            )?;
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(vec![change], now, correlation_id);
        }
        self.flush();
        Ok(true)
    }

    /// The Verifier took the verification of `execution_id`: `PENDING →
    /// RUNNING`. `false` when it is not pending any more (the attempt ended:
    /// it must not launch anything). Publishes nothing.
    pub fn mark_verification_running(
        &self,
        execution_id: &ExecutionId,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        let _guard = lock(&self.mutation);
        let Some((mut objective, _)) = self.running(execution_id, correlation_id)? else {
            return Ok(false);
        };
        let now = self.clock.now();
        let Some(record) = objective
            .running_execution_mut(execution_id)
            .and_then(Execution::open_verification_mut)
            .filter(|record| record.status == VerificationStatus::Pending)
        else {
            return Ok(false);
        };
        record.status = VerificationStatus::Running;
        record.started_at = Some(now);
        self.objectives.update(&objective, correlation_id)?;
        Ok(true)
    }

    /// The verification of `execution_id` ended on its own (ADR 0020 §2.2):
    /// it passed, and the Task is `COMPLETED` with the candidate result and
    /// the evidence; it failed or timed out, a retryable failure the retry
    /// policy decides on (past it, `BLOCKED`); it could not run, `BLOCKED`
    /// at once. Publishes `verification.finished`, then the Task's event.
    /// `Ok(None)` when the attempt already ended (cancelled, its Agent
    /// stopped or crashed): the earlier decision stands.
    pub fn finish_verification(
        &self,
        execution_id: &ExecutionId,
        outcome: VerificationOutcome,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Objective>, CortexError> {
        if !outcome.status.is_natural_end() {
            return Err(CortexError::new(
                "verification.invalid_outcome",
                ErrorCategory::Internal,
                format!(
                    "A verification cannot end {} by itself",
                    outcome.status.as_str()
                ),
                correlation_id,
            ));
        }
        let updated = {
            let _guard = lock(&self.mutation);
            let Some((mut objective, task_id)) = self.running(execution_id, correlation_id)? else {
                return Ok(None);
            };
            let now = self.clock.now();
            let Some(record) = objective
                .running_execution_mut(execution_id)
                .and_then(Execution::open_verification_mut)
                .filter(|record| record.status.is_open())
            else {
                return Ok(None);
            };
            let spec = record.spec.clone();
            let cause = match outcome.status {
                VerificationStatus::Passed => None,
                _ => Some(outcome.cause.clone().unwrap_or_else(|| {
                    verification_cause(outcome.status, spec.as_ref(), &outcome)
                })),
            };
            record.status = outcome.status;
            record.exit_code = outcome.exit_code;
            record.duration_ms = outcome.duration_ms;
            record.process_id.clone_from(&outcome.process_id);
            record.stdout.clone_from(&outcome.stdout);
            record.stderr.clone_from(&outcome.stderr);
            record.cause.clone_from(&cause);
            record.finished_at = Some(now);
            let candidate = record.candidate_result.clone();
            let finished = Change::verification(
                &objective,
                &task_id,
                execution_id,
                event_types::VERIFICATION_FINISHED,
                correlation_id,
            )?;
            let (end, evidence) = match outcome.status {
                VerificationStatus::Passed => (
                    AttemptEnd {
                        outcome: AttemptOutcome::Completed,
                        cause: None,
                        failure_class: None,
                        result: candidate,
                    },
                    Some(Evidence::Verification {
                        execution_id: execution_id.clone(),
                        fingerprint: spec
                            .as_ref()
                            .map(|spec| spec.fingerprint.clone())
                            .unwrap_or_default(),
                        exit_code: outcome
                            .exit_code
                            .or(spec.as_ref().map(|spec| spec.expected_exit_code))
                            .unwrap_or_default(),
                    }),
                ),
                VerificationStatus::NotRun => (
                    AttemptEnd {
                        outcome: AttemptOutcome::Failed,
                        cause,
                        failure_class: Some(FailureClass::UserActionRequired),
                        result: None,
                    },
                    None,
                ),
                _ => (
                    AttemptEnd {
                        outcome: AttemptOutcome::Failed,
                        cause,
                        failure_class: Some(FailureClass::Retryable),
                        result: None,
                    },
                    None,
                ),
            };
            let mut changes = vec![finished];
            end_attempt(
                &mut objective,
                &task_id,
                execution_id,
                &end,
                evidence,
                None,
                now,
                self.jitter.as_ref(),
                &mut changes,
                correlation_id,
            )?;
            if outcome.status == VerificationStatus::Passed {
                self.publish_handoff(
                    &mut objective,
                    &task_id,
                    execution_id,
                    now,
                    &mut changes,
                    correlation_id,
                )?;
            }
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(changes, now, correlation_id);
            objective
        };
        self.flush();
        Ok(Some(updated))
    }

    /// The turn of the running attempt `execution_id` ended well in a project
    /// without verification (ADR 0020 §2.4, strict): the attempt is
    /// `COMPLETED`, its result kept as the candidate, and the Task `BLOCKED`
    /// until a person decides. `Ok(None)` for a late fact.
    pub fn complete_without_verification(
        &self,
        execution_id: &ExecutionId,
        candidate_result: ResultText,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Objective>, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let Some((mut objective, task_id)) = self.running(execution_id, correlation_id)? else {
                return Ok(None);
            };
            let now = self.clock.now();
            let recorded = objective
                .running_execution_mut(execution_id)
                .ok_or_else(|| Task::not_found_error(&task_id, correlation_id))?
                .set_verification(VerificationRecord::not_configured(
                    candidate_result.clone(),
                    now,
                ));
            if !recorded {
                return Ok(None);
            }
            let mut changes = Vec::new();
            end_attempt(
                &mut objective,
                &task_id,
                execution_id,
                &AttemptEnd {
                    outcome: AttemptOutcome::Completed,
                    cause: None,
                    failure_class: None,
                    result: Some(candidate_result),
                },
                None,
                None,
                now,
                self.jitter.as_ref(),
                &mut changes,
                correlation_id,
            )?;
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(changes, now, correlation_id);
            objective
        };
        self.flush();
        Ok(Some(updated))
    }

    /// A person approves the `BLOCKED` Task (ADR 0020 §2.5): `COMPLETED`,
    /// with the candidate result of its last attempt and the approval as its
    /// evidence, and the decision recorded. Only a Task blocked by its
    /// verification may be approved; `task.state_conflict` otherwise.
    ///
    /// `seen` is the attempt the person looked at. When given, a Task whose
    /// last attempt is another one is refused (`task.state_conflict`), and
    /// asking again for an approval already recorded for it returns the Task
    /// as it is, with no second decision.
    pub fn approve_task(
        &self,
        task_id: &TaskId,
        seen: Option<&ExecutionId>,
        approver: &Approver,
        note: Option<String>,
        correlation_id: &CorrelationId,
    ) -> Result<Objective, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let mut objective = self.objective_of(task_id, correlation_id)?;
            let now = self.clock.now();
            let task = objective
                .task(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            if already_decided(task, DecisionKind::Approve, seen) {
                return Ok(objective);
            }
            let blocked_cause = blocked_cause_of(task, "approved", correlation_id)?;
            let last = objective.last_execution(task_id);
            check_seen(task, last, seen, correlation_id)?;
            if !blocked_cause.starts_with(VERIFICATION_CAUSE_PREFIX) {
                return Err(CortexError::new(
                    "task.state_conflict",
                    ErrorCategory::User,
                    format!(
                        "Task \"{}\" ({}) is BLOCKED by {blocked_cause}, which an approval does not resolve",
                        task.title(),
                        task.task_id()
                    ),
                    correlation_id,
                )
                .with_remediation("Retry the task or cancel it."));
            }
            let last = last.ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            let execution_id = last.execution_id().clone();
            let candidate = last
                .verification()
                .and_then(|record| record.candidate_result.clone())
                .unwrap_or(ResultText {
                    text: None,
                    truncated: false,
                });
            let record = decision(
                DecisionKind::Approve,
                task,
                Some(&execution_id),
                &blocked_cause,
                approver,
                note,
                now,
            );
            let task = objective
                .task_mut(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            task.push_decision(record);
            task.set_result(TaskResult {
                execution_id: execution_id.clone(),
                text: candidate.text,
                truncated: candidate.truncated,
                evidence: Some(Evidence::HumanApproval {
                    approver: approver.clone(),
                    decided_at: now,
                }),
            });
            let from = task
                .move_to(TaskState::Completed, None, now)
                .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
            let mut change = Change::moved(task, from, "approved by a person");
            change.payload["evidence"] = json!("human_approval");
            change.payload["decision"] = json!(DecisionKind::Approve.as_str());
            let mut changes = vec![change];
            self.publish_handoff(
                &mut objective,
                task_id,
                &execution_id,
                now,
                &mut changes,
                correlation_id,
            )?;
            promote_ready(&mut objective, now, &mut changes, correlation_id)?;
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(changes, now, correlation_id);
            objective
        };
        self.flush();
        Ok(updated)
    }

    /// A person asks for a new attempt of the `BLOCKED` Task (ADR 0020
    /// §2.5): `READY` at once, the decision recorded. The retry policy no
    /// longer protects it: a failure of what follows blocks it again.
    /// `task.state_conflict` unless it is `BLOCKED`. `seen` works as in
    /// [`Self::approve_task`].
    pub fn retry_task(
        &self,
        task_id: &TaskId,
        seen: Option<&ExecutionId>,
        approver: &Approver,
        note: Option<String>,
        correlation_id: &CorrelationId,
    ) -> Result<Objective, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let mut objective = self.objective_of(task_id, correlation_id)?;
            let now = self.clock.now();
            let task = objective
                .task(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            if already_decided(task, DecisionKind::Retry, seen) {
                return Ok(objective);
            }
            let blocked_cause = blocked_cause_of(task, "retried", correlation_id)?;
            let last = objective.last_execution(task_id);
            check_seen(task, last, seen, correlation_id)?;
            let record = decision(
                DecisionKind::Retry,
                task,
                last.map(Execution::execution_id),
                &blocked_cause,
                approver,
                note,
                now,
            );
            let task = objective
                .task_mut(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            task.push_decision(record);
            // A person asked again (a credential fixed, a limit reset): an
            // earlier fallback no longer steers it (WIT-58).
            task.set_fallback(None);
            let from = task
                .move_to(
                    TaskState::Ready,
                    Some(Cause::new(
                        "task.retried_by_user",
                        "A person asked for a new attempt",
                    )),
                    now,
                )
                .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
            let mut change = Change::moved(task, from, "retried by a person");
            change.payload["decision"] = json!(DecisionKind::Retry.as_str());
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(vec![change], now, correlation_id);
            objective
        };
        self.flush();
        Ok(updated)
    }

    /// The user cancels a Task (TODO 8.8): its running attempt, if any, ends
    /// `CANCELLED` (returned in `interrupted`, its Agent still to release),
    /// the Task becomes `CANCELLED`, and so does every Task that depends on
    /// it, directly or not (`task.dependency_cancelled`): they could never
    /// run. Idempotent on a `CANCELLED` Task; `task.state_conflict` on a
    /// `COMPLETED` or `FAILED` one.
    pub fn cancel_task(
        &self,
        task_id: &TaskId,
        reason: &str,
        approver: Option<&Approver>,
        correlation_id: &CorrelationId,
    ) -> Result<Cancellation, CortexError> {
        let cancellation = {
            let _guard = lock(&self.mutation);
            let mut objective = self.objective_of(task_id, correlation_id)?;
            let task = objective
                .task(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            match task.status() {
                TaskState::Cancelled => {
                    return Ok(Cancellation {
                        objective,
                        interrupted: Vec::new(),
                    });
                }
                TaskState::Completed | TaskState::Failed => {
                    return Err(already_ended(task, correlation_id));
                }
                TaskState::Created | TaskState::Ready | TaskState::Running | TaskState::Blocked => {
                }
            }
            let now = self.clock.now();
            let mut changes = Vec::new();
            let mut interrupted = Vec::new();
            cancel_one(
                &mut objective,
                task_id,
                Cause::new(CANCELLED_CAUSE, reason),
                approver,
                now,
                &mut changes,
                &mut interrupted,
                correlation_id,
            )?;
            end_dependents(
                &mut objective,
                task_id,
                TaskState::Cancelled,
                &Cause::new(
                    "task.dependency_cancelled",
                    "A task it depends on was cancelled",
                ),
                now,
                &mut changes,
                correlation_id,
            )?;
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(changes, now, correlation_id);
            Cancellation {
                objective,
                interrupted,
            }
        };
        self.flush();
        Ok(cancellation)
    }

    /// Cancels every Task of the Objective that has not ended, like
    /// [`Self::cancel_task`], and ends a pause: the decision is one more
    /// generation of its flow (S15, ADR 0033). Idempotent: an Objective with
    /// nothing left to cancel is returned as it is.
    pub fn cancel_objective(
        &self,
        objective_id: &ObjectiveId,
        reason: &str,
        approver: Option<&Approver>,
        correlation_id: &CorrelationId,
    ) -> Result<Cancellation, CortexError> {
        let cancellation = {
            let _guard = lock(&self.mutation);
            let mut objective = self.get(objective_id, correlation_id)?;
            let open: Vec<TaskId> = objective
                .tasks()
                .iter()
                .filter(|task| !task.status().is_terminal())
                .map(|task| task.task_id().clone())
                .collect();
            let now = self.clock.now();
            let mut changes = Vec::new();
            let mut interrupted = Vec::new();
            for task_id in &open {
                cancel_one(
                    &mut objective,
                    task_id,
                    Cause::new(CANCELLED_CAUSE, reason),
                    approver,
                    now,
                    &mut changes,
                    &mut interrupted,
                    correlation_id,
                )?;
            }
            if !changes.is_empty() {
                objective
                    .flow_mut()
                    .cancel(Some(reason.to_owned()), approver, now)
                    .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
                changes.insert(
                    0,
                    Change::flow(
                        event_types::OBJECTIVE_CANCELLED,
                        "cancelled by a person",
                        &objective,
                        approver,
                        json!({ "interrupted": execution_ids(&interrupted) }),
                    ),
                );
                self.objectives.update(&objective, correlation_id)?;
                self.enqueue(changes, now, correlation_id);
            }
            Cancellation {
                objective,
                interrupted,
            }
        };
        self.flush();
        Ok(cancellation)
    }

    /// A person pauses the Objective (S15, ADR 0033): none of its Tasks
    /// starts until [`Self::resume_objective`], and every Task keeps its own
    /// state. With [`PausePolicy::Interrupt`] the attempts whose turn runs
    /// also end `CANCELLED` (returned in `interrupted`, their Agents still to
    /// release) and their Tasks wait again without spending a retry; a
    /// verification that already runs is no turn, and ends by itself. With
    /// `Drain` the attempts end by themselves. Idempotent: pausing a paused
    /// Objective changes nothing, except `Interrupt` over a `Drain` pause,
    /// which interrupts what still runs. `objective.state_conflict` when
    /// every Task has ended.
    pub fn pause_objective(
        &self,
        objective_id: &ObjectiveId,
        policy: PausePolicy,
        reason: Option<String>,
        approver: &Approver,
        correlation_id: &CorrelationId,
    ) -> Result<Cancellation, CortexError> {
        let outcome = {
            let _guard = lock(&self.mutation);
            let mut objective = self.get(objective_id, correlation_id)?;
            if objective
                .tasks()
                .iter()
                .all(|task| task.status().is_terminal())
            {
                return Err(nothing_open(&objective, "paused", correlation_id));
            }
            let now = self.clock.now();
            let changed = objective
                .flow_mut()
                .pause(policy, reason, approver, now)
                .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
            if !changed {
                return Ok(Cancellation {
                    objective,
                    interrupted: Vec::new(),
                });
            }
            let mut changes = Vec::new();
            let mut interrupted = Vec::new();
            if policy == PausePolicy::Interrupt {
                let turns: Vec<InterruptedAttempt> = objective
                    .executions()
                    .iter()
                    .filter(|execution| {
                        execution.is_running() && execution.verification().is_none()
                    })
                    .map(|execution| InterruptedAttempt {
                        task_id: execution.task_id().clone(),
                        execution_id: execution.execution_id().clone(),
                        agent_id: execution.agent_id().clone(),
                    })
                    .collect();
                for attempt in turns {
                    end_attempt(
                        &mut objective,
                        &attempt.task_id,
                        &attempt.execution_id,
                        &AttemptEnd {
                            outcome: AttemptOutcome::Cancelled,
                            cause: Some(Cause::new(
                                PAUSED_CAUSE,
                                "The objective was paused and the attempt interrupted",
                            )),
                            failure_class: None,
                            result: None,
                        },
                        None,
                        None,
                        now,
                        self.jitter.as_ref(),
                        &mut changes,
                        correlation_id,
                    )?;
                    interrupted.push(attempt);
                }
            }
            changes.insert(
                0,
                Change::flow(
                    event_types::OBJECTIVE_PAUSED,
                    "paused by a person",
                    &objective,
                    Some(approver),
                    json!({
                        "policy": policy.as_str(),
                        "interrupted": execution_ids(&interrupted),
                    }),
                ),
            );
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(changes, now, correlation_id);
            Cancellation {
                objective,
                interrupted,
            }
        };
        self.flush();
        Ok(outcome)
    }

    /// A person resumes a paused Objective (S15, ADR 0033): its Tasks may
    /// start again, and the graph is read afresh, so every `CREATED` Task
    /// whose dependencies all completed is `READY`. Which Task runs, where and
    /// when is the scheduler's decision at the next round: capabilities,
    /// backoffs and limits are checked then, not remembered from before the
    /// pause. Idempotent: resuming an Objective that runs changes nothing.
    pub fn resume_objective(
        &self,
        objective_id: &ObjectiveId,
        reason: Option<String>,
        approver: &Approver,
        correlation_id: &CorrelationId,
    ) -> Result<Objective, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let mut objective = self.get(objective_id, correlation_id)?;
            let now = self.clock.now();
            let changed = objective
                .flow_mut()
                .resume(reason, approver, now)
                .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
            if !changed {
                return Ok(objective);
            }
            let mut changes = vec![Change::flow(
                event_types::OBJECTIVE_RESUMED,
                "resumed by a person",
                &objective,
                Some(approver),
                json!({}),
            )];
            promote_ready(&mut objective, now, &mut changes, correlation_id)?;
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(changes, now, correlation_id);
            objective
        };
        self.flush();
        Ok(updated)
    }

    /// A person moves a Task that waits to another Agent, or to none (any
    /// eligible Agent may run it), recording from whom to whom and why (S15,
    /// ADR 0033). Only a `CREATED`, `READY` or `BLOCKED` Task can move, and
    /// the state of the Task does not change: a `BLOCKED` one is still
    /// decided with `retry_task`. Whether the Agent of its last attempt let go
    /// of it is the caller's to check, since the Orchestrator does not know
    /// Agents. `seen` is the attempt the person looked at, and works as in
    /// [`Self::approve_task`]: a Task whose last attempt is another one is
    /// refused (`task.state_conflict`), and asking again for a move already
    /// recorded, or to the Agent it has, changes nothing.
    pub fn reassign_task(
        &self,
        task_id: &TaskId,
        to: Option<AgentId>,
        seen: Option<&ExecutionId>,
        reason: Option<String>,
        approver: &Approver,
        correlation_id: &CorrelationId,
    ) -> Result<Objective, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let mut objective = self.objective_of(task_id, correlation_id)?;
            let now = self.clock.now();
            let task = objective
                .task(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            let repeated = seen.is_some()
                && task
                    .reassignments()
                    .iter()
                    .any(|moved| moved.execution_id.as_ref() == seen && moved.to == to);
            if repeated || task.assigned_agent_id() == to.as_ref() {
                return Ok(objective);
            }
            if !matches!(
                task.status(),
                TaskState::Created | TaskState::Ready | TaskState::Blocked
            ) || objective.running_execution(task_id).is_some()
            {
                return Err(CortexError::new(
                    "task.state_conflict",
                    ErrorCategory::User,
                    format!(
                        "Task \"{}\" ({}) is {} and cannot be moved to another agent",
                        task.title(),
                        task.task_id(),
                        task.status().as_str()
                    ),
                    correlation_id,
                )
                .with_remediation(
                    "Only a task that waits can be reassigned: let its attempt end, or cancel the task.",
                ));
            }
            let last = objective.last_execution(task_id);
            check_seen(task, last, seen, correlation_id)?;
            let record = Reassignment {
                from: task.assigned_agent_id().cloned(),
                to,
                execution_id: last.map(|execution| execution.execution_id().clone()),
                reason,
                decided_by: approver.clone(),
                decided_at: now,
            };
            let task = objective
                .task_mut(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            task.reassign(record.clone());
            let change = Change::reassigned(task, &record);
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(vec![change], now, correlation_id);
            objective
        };
        self.flush();
        Ok(updated)
    }

    /// Boot reconciliation (TODO 8.9, Plan §31.3): no Session survives a
    /// restart, so the running Execution of every `RUNNING` Task ends
    /// `CRASHED` with `recovery.cortex_restart` (retryable) and the retry
    /// policy decides, as for any crash; a `RUNNING` Task without a running
    /// Execution goes back to `READY`. Returns the Tasks it changed.
    /// Idempotent. Only the boot recovery calls it, while the Core is
    /// `STARTING`.
    pub fn reconcile_after_restart(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<TaskId>, CortexError> {
        let mut reconciled = Vec::new();
        for objective in self.objectives.list(correlation_id)? {
            for task in objective.tasks() {
                if task.status() != TaskState::Running {
                    continue;
                }
                let finished = match objective.running_execution(task.task_id()) {
                    Some(execution) => self
                        .finish_attempt(
                            execution.execution_id(),
                            AttemptEnd {
                                outcome: AttemptOutcome::Crashed,
                                cause: Some(Cause::new(
                                    "recovery.cortex_restart",
                                    "Cortex restarted while the attempt ran",
                                )),
                                failure_class: Some(FailureClass::Retryable),
                                result: None,
                            },
                            correlation_id,
                        )?
                        .is_some(),
                    None => self.requeue_without_attempt(task.task_id(), correlation_id)?,
                };
                if finished {
                    reconciled.push(task.task_id().clone());
                }
            }
        }
        Ok(reconciled)
    }

    fn requeue_without_attempt(
        &self,
        task_id: &TaskId,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        {
            let _guard = lock(&self.mutation);
            let mut objective = self.objective_of(task_id, correlation_id)?;
            let now = self.clock.now();
            if objective.running_execution(task_id).is_some() {
                return Ok(false);
            }
            let Some(task) = objective.task_mut(task_id) else {
                return Ok(false);
            };
            if task.status() != TaskState::Running {
                return Ok(false);
            }
            let from = task
                .move_to(
                    TaskState::Ready,
                    Some(Cause::new(
                        "recovery.task_without_attempt",
                        "The task was running without an attempt",
                    )),
                    now,
                )
                .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
            let change = Change::moved(task, from, "recovered after restart");
            self.objectives.update(&objective, correlation_id)?;
            self.enqueue(vec![change], now, correlation_id);
        }
        self.flush();
        Ok(true)
    }

    /// The Objective and Task whose Execution `execution_id` is running.
    fn running(
        &self,
        execution_id: &ExecutionId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<(Objective, TaskId)>, CortexError> {
        for objective in self.objectives.list(correlation_id)? {
            let found = objective
                .execution(execution_id)
                .filter(|execution| execution.is_running())
                .map(|execution| execution.task_id().clone());
            if let Some(task_id) = found {
                return Ok(Some((objective, task_id)));
            }
        }
        Ok(None)
    }

    /// Publishes the handoff of the attempt that just completed `task_id`
    /// (S10, ADR 0026), in the write that completes the Task, so a dependent
    /// never becomes `READY` without it: seals the outputs the Task declared
    /// and gives the Execution its envelope. Nothing when the Task has no
    /// evidence; the caller holds `mutation` and writes the Objective.
    fn publish_handoff(
        &self,
        objective: &mut Objective,
        task_id: &TaskId,
        execution_id: &ExecutionId,
        now: Timestamp,
        changes: &mut Vec<Change>,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let task = objective
            .task(task_id)
            .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
        let Some(evidence) = task.result().and_then(|result| result.evidence.clone()) else {
            return Ok(());
        };
        let execution = objective
            .execution(execution_id)
            .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
        // The outputs of an isolated attempt are in its worktree, not in the
        // project folder until a person integrates them (ADR 0027).
        let sealed = if task.outputs().is_empty() {
            Vec::new()
        } else {
            let workspace = execution
                .workspace()
                .map(|workspace| workspace.path.as_path());
            self.sealer
                .seal(task.project_id(), workspace, task.outputs())
        };
        let handoff = Handoff::completed(objective, task, execution, evidence, sealed, now);
        let change = Change::handoff(task, &handoff);
        let published = objective
            .execution_mut(execution_id)
            .is_some_and(|execution| execution.publish_handoff(handoff));
        if published {
            // Right after the Task's completion, before its dependents are ready.
            let after = changes
                .iter()
                .rposition(|queued| queued.event_type == event_types::TASK_COMPLETED)
                .map_or(changes.len(), |completed| completed + 1);
            changes.insert(after, change);
        }
        Ok(())
    }

    fn flush(&self) {
        self.outbox.flush(self.events.as_ref());
    }

    /// Queues the events of a mutation whose write succeeded; the caller
    /// holds `mutation`.
    fn enqueue(&self, changes: Vec<Change>, now: Timestamp, correlation_id: &CorrelationId) {
        for change in changes {
            self.outbox.push(Event {
                event_id: EventId::generate(self.ids.as_ref()),
                event_type: change.event_type,
                timestamp: now,
                source: SOURCE,
                correlation_id: correlation_id.clone(),
                payload: change.payload,
            });
        }
    }
}

/// One event of a mutation in progress.
struct Change {
    event_type: &'static str,
    payload: Value,
}

impl Change {
    fn created(task: &Task) -> Self {
        Self {
            event_type: event_types::TASK_CREATED,
            payload: with_origin(
                task,
                json!({
                    "task_id": task.task_id().as_str(),
                    "objective_id": task.objective_id().as_str(),
                    "project_id": task.project_id().as_str(),
                    "title": task.title(),
                }),
            ),
        }
    }

    /// `routing.decision` for the attempt `decision` started (Plan §22.5):
    /// what was considered, excluded and selected, and why. The full record
    /// stays in the Execution.
    fn routed(task: &Task, attempt: &Execution, decision: &RoutingDecision) -> Self {
        let route = &decision.route;
        let choice = |choice: &RouteChoice| {
            json!({
                "agent_id": choice.agent_id.as_str(),
                "runtime_id": choice.runtime_id.as_str(),
            })
        };
        let excluded: Vec<Value> = route
            .excluded
            .iter()
            .map(|exclusion| {
                let mut excluded = json!({
                    "agent_id": exclusion.agent_id.as_str(),
                    "runtime_id": exclusion.runtime_id.as_str(),
                    "code": exclusion.code.as_str(),
                });
                if let Some(rule) = &exclusion.rule {
                    excluded["rule"] = json!(rule);
                }
                excluded
            })
            .collect();
        Self {
            event_type: event_types::ROUTING_DECISION,
            payload: with_origin(
                task,
                json!({
                    "decision_id": decision.decision_id.as_str(),
                    "task_id": task.task_id().as_str(),
                    "objective_id": task.objective_id().as_str(),
                    "execution_id": attempt.execution_id().as_str(),
                    "mode": route.mode.as_str(),
                    "considered": route.considered.len(),
                    "excluded": excluded,
                    "selected": route.selected.as_ref().map(choice),
                    "fallbacks": route.fallbacks.iter().map(choice).collect::<Vec<_>>(),
                    "rule_applied": route.rule_applied,
                    "reasons": route.reasons,
                }),
            ),
        }
    }

    /// `verification.started` or `verification.finished` for the Execution
    /// `execution_id` of the Task `task_id` (ADR 0020): its status, exit
    /// code, duration and fingerprint; never its output nor its command line.
    fn verification(
        objective: &Objective,
        task_id: &TaskId,
        execution_id: &ExecutionId,
        event_type: &'static str,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        let task = objective
            .task(task_id)
            .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
        let record = objective
            .execution(execution_id)
            .and_then(Execution::verification);
        Ok(Self {
            event_type,
            payload: with_origin(
                task,
                json!({
                    "task_id": task.task_id().as_str(),
                    "objective_id": task.objective_id().as_str(),
                    "execution_id": execution_id.as_str(),
                    "status": record.map(|record| record.status.as_str()),
                    "exit_code": record.and_then(|record| record.exit_code),
                    "duration_ms": record.and_then(|record| record.duration_ms),
                    "fingerprint": record.and_then(VerificationRecord::fingerprint),
                }),
            ),
        })
    }

    /// `handoff.published` for the Execution `handoff` comes from: how many
    /// artifacts it seals and refuses, never their paths nor digests.
    fn handoff(task: &Task, handoff: &Handoff) -> Self {
        let (artifacts, refused) = match &handoff.outcome {
            HandoffOutcome::Completed(delivery) => {
                (delivery.artifacts.len(), delivery.refused.len())
            }
            _ => (0, 0),
        };
        Self {
            event_type: event_types::HANDOFF_PUBLISHED,
            payload: with_origin(
                task,
                json!({
                    "task_id": task.task_id().as_str(),
                    "objective_id": task.objective_id().as_str(),
                    "execution_id": handoff.source.execution_id.as_str(),
                    "attempt_number": handoff.source.attempt_number,
                    "version": handoff.version,
                    "artifacts": artifacts,
                    "refused": refused,
                }),
            ),
        }
    }

    fn integrated(task: &Task, integration: &Integration) -> Self {
        Self {
            event_type: event_types::TASK_INTEGRATED,
            payload: with_origin(
                task,
                json!({
                    "task_id": task.task_id().as_str(),
                    "objective_id": task.objective_id().as_str(),
                    "execution_id": integration.execution_id.as_str(),
                    "commit": integration.commit,
                    "files": integration.files,
                    "origin": integration.approver.origin,
                    "caller": integration.approver.caller,
                }),
            ),
        }
    }

    /// A person's decision about the flow of `objective`, already applied: it
    /// carries the generation it made, and who decided. `extra` adds the
    /// fields of that kind of decision. The person's own words stay in the
    /// Objective.
    fn flow(
        event_type: &'static str,
        reason: &str,
        objective: &Objective,
        by: Option<&Approver>,
        extra: Value,
    ) -> Self {
        let mut payload = json!({
            "objective_id": objective.objective_id().as_str(),
            "generation": objective.flow().generation(),
            "reason": reason,
        });
        if let Some(by) = by {
            payload["decided_by"] = json!({ "origin": by.origin, "caller": by.caller });
        }
        if let (Value::Object(fields), Some(object)) = (extra, payload.as_object_mut()) {
            object.extend(fields);
        }
        Self {
            event_type,
            payload,
        }
    }

    /// The event of `task`, just moved to another Agent.
    fn reassigned(task: &Task, record: &Reassignment) -> Self {
        let payload = json!({
            "task_id": task.task_id().as_str(),
            "objective_id": task.objective_id().as_str(),
            "from": record.from.as_ref().map(AgentId::as_str),
            "to": record.to.as_ref().map(AgentId::as_str),
            "execution_id": record.execution_id.as_ref().map(ExecutionId::as_str),
            "reason": "reassigned by a person",
            "decided_by": {
                "origin": record.decided_by.origin,
                "caller": record.decided_by.caller,
            },
        });
        Self {
            event_type: event_types::TASK_REASSIGNED,
            payload: with_origin(task, payload),
        }
    }

    /// The event of `task`, which just moved from `from`.
    fn moved(task: &Task, from: TaskState, reason: &str) -> Self {
        let to = task.status();
        let mut payload = json!({
            "task_id": task.task_id().as_str(),
            "objective_id": task.objective_id().as_str(),
            "from": from.as_str(),
            "to": to.as_str(),
            "reason": reason,
        });
        if let Some(cause) = task.cause() {
            payload["cause_code"] = json!(cause.code);
        }
        Self {
            event_type: task_state_event_type(to),
            payload: with_origin(task, payload),
        }
    }
}

/// The mark of origin (TODO 11.2): the event of a Task a hook created names
/// the chain of hooks behind it, so the Hooks Engine can stop a loop.
fn with_origin(task: &Task, mut payload: Value) -> Value {
    if let Some(origin) = task.origin() {
        payload["hook_origin"] = origin.to_json();
    }
    payload
}

/// The event announcing that a Task entered `state`.
pub fn task_state_event_type(state: TaskState) -> &'static str {
    match state {
        TaskState::Created => event_types::TASK_CREATED,
        TaskState::Ready => event_types::TASK_READY,
        TaskState::Running => event_types::TASK_STARTED,
        TaskState::Blocked => event_types::TASK_BLOCKED,
        TaskState::Completed => event_types::TASK_COMPLETED,
        TaskState::Failed => event_types::TASK_FAILED,
        TaskState::Cancelled => event_types::TASK_CANCELLED,
    }
}

/// The Task's next state after its running attempt ended with `end`, the
/// cause it keeps, and the reason of the event (ADR 0020). A completed
/// attempt completes the Task only with `evidence`; without it the Task is
/// `BLOCKED` until a person decides. A failure the retry policy would end in
/// `FAILED` blocks the Task instead when a verification or the Task's
/// workspace (ADR 0027) caused it, or a person asked for the attempt: a
/// person can still decide. So does an attempt the Supervisor ended in a Task
/// that writes the project folder (ADR 0028): what it did there before it
/// stopped is nobody's, so it is not retried unseen.
fn next_after(
    task: &Task,
    failures: u32,
    end: &AttemptEnd,
    has_evidence: bool,
) -> (TaskState, Option<Cause>, &'static str) {
    if end.outcome == AttemptOutcome::Completed {
        return if has_evidence {
            (
                TaskState::Completed,
                None,
                "attempt completed with evidence",
            )
        } else {
            (
                TaskState::Blocked,
                Some(Cause::new(
                    NOT_CONFIGURED,
                    "The project has no verification configured, so the result is not \
                     verified: approve it, retry the task or cancel it",
                )),
                "turn completed without verification",
            )
        };
    }
    let caused_by = |prefix: &str| {
        end.cause
            .as_ref()
            .is_some_and(|cause| cause.code.starts_with(prefix))
    };
    if caused_by(supervision::CAUSE_PREFIX) && task.writes_shared_folder() {
        return (
            TaskState::Blocked,
            end.cause.clone(),
            "the supervisor ended an attempt that may have changed the project folder",
        );
    }
    let (next, cause, reason) = retry_decision(task, failures, end);
    if next != TaskState::Failed {
        return (next, cause, reason);
    }
    if caused_by(VERIFICATION_CAUSE_PREFIX) {
        (
            TaskState::Blocked,
            end.cause.clone().or(cause),
            "the verification did not pass and is not retried",
        )
    } else if caused_by(WORKSPACE_CAUSE_PREFIX) {
        // Its worktree may hold what earlier attempts did (ADR 0027): a
        // person decides, never a failure that ends the dependents.
        (
            TaskState::Blocked,
            end.cause.clone().or(cause),
            "the task's workspace needs a person",
        )
    } else if task.was_retried_by_a_person() {
        (
            TaskState::Blocked,
            end.cause.clone().or(cause),
            "the attempt a person asked for did not succeed",
        )
    } else {
        (next, cause, reason)
    }
}

/// What the retry policy alone decides after `end`, the Task having had
/// `failures` failed or crashed Executions (Plan §15.3, I-T12).
fn retry_decision(
    task: &Task,
    failures: u32,
    end: &AttemptEnd,
) -> (TaskState, Option<Cause>, &'static str) {
    match end.outcome {
        AttemptOutcome::Completed => (TaskState::Completed, None, "attempt completed"),
        AttemptOutcome::Cancelled => (
            TaskState::Ready,
            end.cause.clone(),
            "attempt cancelled; the task waits for an agent",
        ),
        AttemptOutcome::Failed | AttemptOutcome::Crashed => {
            let retryable = end.failure_class == Some(FailureClass::Retryable);
            let fallback = end
                .cause
                .as_ref()
                .is_some_and(|cause| runtime_error::is_fallback_code(&cause.code));
            if retryable && fallback {
                // The caller found another model or runtime and bounds the
                // fallbacks (`runtime_error::MAX_FALLBACKS`), not the policy.
                (
                    TaskState::Ready,
                    end.cause.clone(),
                    "fallback to another model or runtime",
                )
            } else if retryable && !task.retry_policy().retry_on.covers(end.outcome) {
                (
                    TaskState::Failed,
                    end.cause.clone(),
                    "the retry policy does not retry this class of failure",
                )
            } else if retryable && failures <= task.retry_policy().max_retries {
                (TaskState::Ready, end.cause.clone(), "retry after a failure")
            } else if retryable {
                let last = end
                    .cause
                    .as_ref()
                    .map_or_else(String::new, |cause| format!(": {}", cause.message));
                (
                    TaskState::Failed,
                    Some(Cause::new(
                        "task.retries_exhausted",
                        format!(
                            "{failures} attempt(s) failed, the retry policy allows {} retr{}{last}",
                            task.retry_policy().max_retries,
                            if task.retry_policy().max_retries == 1 {
                                "y"
                            } else {
                                "ies"
                            }
                        ),
                    )),
                    "retries exhausted",
                )
            } else {
                (
                    TaskState::Failed,
                    end.cause.clone(),
                    "the failure is not retryable",
                )
            }
        }
    }
}

/// Ends the running attempt `execution_id` of `task_id` with `end` and moves
/// the Task as [`next_after`] decides (`evidence` is what completes it), with
/// the effects on its dependents: `READY` after a completion, `FAILED` after
/// a failure. The caller holds `mutation` and writes the Objective.
#[allow(clippy::too_many_arguments)]
fn end_attempt(
    objective: &mut Objective,
    task_id: &TaskId,
    execution_id: &ExecutionId,
    end: &AttemptEnd,
    evidence: Option<Evidence>,
    fallback: Option<Fallback>,
    now: Timestamp,
    jitter: &dyn JitterPort,
    changes: &mut Vec<Change>,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let execution = objective
        .running_execution_mut(execution_id)
        .filter(|execution| execution.task_id() == task_id)
        .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
    execution
        .finish(end, now)
        .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
    let attempt_number = execution.attempt_number();
    let failures = objective.failures(task_id);
    let task = objective
        .task_mut(task_id)
        .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
    let (next, cause, reason) = next_after(task, failures, end, evidence.is_some());
    if next == TaskState::Completed {
        let result = end.result.clone().unwrap_or(ResultText {
            text: None,
            truncated: false,
        });
        task.set_result(TaskResult {
            execution_id: execution_id.clone(),
            text: result.text,
            truncated: result.truncated,
            evidence: evidence.clone(),
        });
    }
    let from = task
        .move_to(next, cause, now)
        .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
    let mut recorded_fallback = None;
    if next == TaskState::Ready
        && let Some(fallback) = fallback
    {
        // A fallback runs at once, on another model or runtime (WIT-58).
        recorded_fallback = serde_json::to_value(&fallback).ok();
        task.set_fallback(Some(fallback));
        task.set_not_before(None);
    } else if next == TaskState::Ready && end.outcome != AttemptOutcome::Cancelled {
        let delay = task
            .retry_policy()
            .jittered_delay_after(failures, jitter.permille());
        task.set_not_before(Some(Timestamp::from_unix_millis(
            now.as_unix_millis()
                .saturating_add(i64::try_from(delay).unwrap_or(i64::MAX)),
        )));
    }
    let mut change = Change::moved(task, from, reason);
    change.payload["execution_id"] = json!(execution_id.as_str());
    change.payload["attempt_number"] = json!(attempt_number);
    change.payload["attempt_outcome"] = json!(end.outcome.as_str());
    if let Some(fallback) = recorded_fallback {
        change.payload["fallback"] = fallback;
    }
    if let Some(evidence) = &evidence {
        change.payload["evidence"] = json!(evidence.kind());
    }
    if let Some(not_before) = task.not_before() {
        change.payload["not_before"] = json!(not_before.to_rfc3339());
    }
    changes.push(change);
    match next {
        TaskState::Completed => {
            promote_ready(objective, now, changes, correlation_id)?;
        }
        TaskState::Failed => {
            end_dependents(
                objective,
                task_id,
                TaskState::Failed,
                &Cause::new("task.dependency_failed", "A task it depends on failed"),
                now,
                changes,
                correlation_id,
            )?;
        }
        _ => {}
    }
    Ok(())
}

/// The cause of a verification that did not pass, for people (ADR 0020
/// §2.2): the command, what it did against what was expected and, when it
/// printed something, its last line (stderr first), already redacted.
fn verification_cause(
    status: VerificationStatus,
    spec: Option<&SpecSnapshot>,
    outcome: &VerificationOutcome,
) -> Cause {
    let command = spec.map_or_else(|| "the verification".to_owned(), SpecSnapshot::display);
    let last = [outcome.stderr.as_ref(), outcome.stdout.as_ref()]
        .into_iter()
        .flatten()
        .find_map(last_line)
        .map(|line| format!(": {line}"))
        .unwrap_or_default();
    match status {
        VerificationStatus::TimedOut => Cause::new(
            "verification.timed_out",
            format!(
                "`{command}` did not finish within {} s{last}",
                spec.map_or(0, |spec| spec.timeout_secs)
            ),
        ),
        VerificationStatus::NotRun => Cause::new(
            "verification.not_run",
            format!("`{command}` could not run{last}"),
        ),
        _ => Cause::new(
            "verification.failed",
            format!(
                "`{command}` exited with {} (expected {}){last}",
                outcome
                    .exit_code
                    .map_or_else(|| "no exit code".to_owned(), |code| code.to_string()),
                spec.map_or(0, |spec| spec.expected_exit_code)
            ),
        ),
    }
}

fn last_line(tail: &OutputTail) -> Option<String> {
    tail.text
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map(|line| line.chars().take(400).collect())
}

/// The cause that holds the `BLOCKED` Task; `task.state_conflict` when it is
/// not `BLOCKED` (`action` says what was asked).
fn blocked_cause_of(
    task: &Task,
    action: &str,
    correlation_id: &CorrelationId,
) -> Result<String, CortexError> {
    if task.status() != TaskState::Blocked {
        return Err(CortexError::new(
            "task.state_conflict",
            ErrorCategory::User,
            format!(
                "Task \"{}\" ({}) is {}: only a BLOCKED task can be {action}",
                task.title(),
                task.task_id(),
                task.status().as_str()
            ),
            correlation_id,
        )
        .with_remediation("Refresh the task list."));
    }
    Ok(task
        .cause()
        .map(|cause| cause.code.clone())
        .unwrap_or_default())
}

/// A person asking again for a decision already recorded for the attempt
/// they saw (`seen`) repeats it: the Task has nothing new to do.
fn already_decided(task: &Task, kind: DecisionKind, seen: Option<&ExecutionId>) -> bool {
    seen.is_some_and(|seen| {
        task.decisions().iter().any(|decision| {
            decision.decision == kind && decision.execution_id.as_ref() == Some(seen)
        })
    })
}

/// `task.state_conflict` when the person saw an attempt (`seen`) that is no
/// longer the Task's `last`: they would decide on a result they did not read.
fn check_seen(
    task: &Task,
    last: Option<&Execution>,
    seen: Option<&ExecutionId>,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let Some(seen) = seen else {
        return Ok(());
    };
    if last.is_some_and(|last| last.execution_id() == seen) {
        return Ok(());
    }
    Err(CortexError::new(
        "task.state_conflict",
        ErrorCategory::User,
        format!(
            "Task \"{}\" ({}) has moved on from the attempt {seen}",
            task.title(),
            task.task_id()
        ),
        correlation_id,
    )
    .with_remediation("Refresh the task list and decide again."))
}

/// The decision of a person about `task`, whose last attempt was `last`.
fn decision(
    kind: DecisionKind,
    task: &Task,
    last: Option<&ExecutionId>,
    blocked_cause: &str,
    approver: &Approver,
    note: Option<String>,
    now: Timestamp,
) -> HumanDecision {
    HumanDecision {
        decision: kind,
        task_id: task.task_id().clone(),
        objective_id: task.objective_id().clone(),
        execution_id: last.cloned(),
        blocked_cause: blocked_cause.to_owned(),
        approver: approver.clone(),
        decided_at: now,
        note,
    }
}

/// Moves to `READY` every `CREATED` Task whose dependencies are all
/// `COMPLETED` (Plan §16.4).
fn promote_ready(
    objective: &mut Objective,
    now: Timestamp,
    changes: &mut Vec<Change>,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let completed: HashSet<TaskId> = objective
        .tasks()
        .iter()
        .filter(|task| task.status() == TaskState::Completed)
        .map(|task| task.task_id().clone())
        .collect();
    for task in objective.tasks_mut() {
        if task.status() != TaskState::Created
            || !task.dependencies().iter().all(|d| completed.contains(d))
        {
            continue;
        }
        let from = task
            .move_to(TaskState::Ready, None, now)
            .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
        let reason = if task.dependencies().is_empty() {
            "no dependencies"
        } else {
            "dependencies completed"
        };
        changes.push(Change::moved(task, from, reason));
    }
    Ok(())
}

/// Ends with `to` every Task that depends on `task_id`, directly or not, and
/// has not ended: they can never start (I-T10).
fn end_dependents(
    objective: &mut Objective,
    task_id: &TaskId,
    to: TaskState,
    cause: &Cause,
    now: Timestamp,
    changes: &mut Vec<Change>,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    for dependent in objective.dependents_of(task_id) {
        let Some(task) = objective.task_mut(&dependent) else {
            continue;
        };
        if task.status().is_terminal() {
            continue;
        }
        let from = task
            .move_to(to, Some(cause.clone()), now)
            .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
        changes.push(Change::moved(task, from, &cause.message));
    }
    Ok(())
}

/// `CANCELLED` for one Task that has not ended, and its running attempt.
#[allow(clippy::too_many_arguments)]
fn cancel_one(
    objective: &mut Objective,
    task_id: &TaskId,
    cause: Cause,
    approver: Option<&Approver>,
    now: Timestamp,
    changes: &mut Vec<Change>,
    interrupted: &mut Vec<InterruptedAttempt>,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let Some(task) = objective.task(task_id) else {
        return Ok(());
    };
    if task.status().is_terminal() {
        return Ok(());
    }
    let record = match approver {
        Some(approver) if task.status() == TaskState::Blocked => {
            let blocked_cause = task
                .cause()
                .map(|cause| cause.code.clone())
                .unwrap_or_default();
            Some(decision(
                DecisionKind::Cancel,
                task,
                objective
                    .last_execution(task_id)
                    .map(Execution::execution_id),
                &blocked_cause,
                approver,
                None,
                now,
            ))
        }
        _ => None,
    };
    if let Some(execution_id) = objective
        .running_execution(task_id)
        .map(|execution| execution.execution_id().clone())
        && let Some(execution) = objective.running_execution_mut(&execution_id)
    {
        execution
            .finish(
                &AttemptEnd {
                    outcome: AttemptOutcome::Cancelled,
                    cause: Some(cause.clone()),
                    failure_class: None,
                    result: None,
                },
                now,
            )
            .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
        interrupted.push(InterruptedAttempt {
            task_id: task_id.clone(),
            execution_id,
            agent_id: execution.agent_id().clone(),
        });
    }
    let Some(task) = objective.task_mut(task_id) else {
        return Ok(());
    };
    if let Some(record) = record {
        task.push_decision(record);
    }
    let from = task
        .move_to(TaskState::Cancelled, Some(cause), now)
        .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
    changes.push(Change::moved(task, from, "cancelled"));
    Ok(())
}

/// The ids of the attempts a control decision interrupted, for its event.
fn execution_ids(interrupted: &[InterruptedAttempt]) -> Vec<&str> {
    interrupted
        .iter()
        .map(|attempt| attempt.execution_id.as_str())
        .collect()
}

/// An Objective whose Tasks all ended has nothing a pause could hold.
fn nothing_open(objective: &Objective, what: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "objective.state_conflict",
        ErrorCategory::User,
        format!(
            "Objective \"{}\" ({}) has no task left to run, so it cannot be {what}",
            objective.title(),
            objective.objective_id()
        ),
        correlation_id,
    )
    .with_remediation(
        "An objective whose tasks all ended stays as it is; create a new objective to redo it.",
    )
}

fn already_ended(task: &Task, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "task.state_conflict",
        ErrorCategory::User,
        format!(
            "Task \"{}\" ({}) is {} and cannot be cancelled",
            task.title(),
            task.task_id(),
            task.status().as_str()
        ),
        correlation_id,
    )
    .with_remediation("A task that ended stays as it is; create a new objective to redo it.")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handoff::{
        Artifact, ArtifactState, Gap, HANDOFF_VERSION, Refusal, RefusedOutput, render_context,
    };
    use crate::ids::{ProjectId, RuntimeId, SessionId};
    use crate::supervision::Breach;
    use crate::task::{ObjectiveStatus, RetryPolicy, TaskDraft, TaskPriority, TaskType};
    use crate::testing::{
        FakeClock, FixedJitter, InMemoryObjectiveRepository, RecordingEventBus, ScriptedSealer,
        SequentialIds,
    };

    struct Fixture {
        orchestrator: Orchestrator,
        repository: Arc<InMemoryObjectiveRepository>,
        bus: Arc<RecordingEventBus>,
        clock: Arc<FakeClock>,
        executions: SequentialIds,
    }

    impl Fixture {
        fn new() -> Self {
            Self::sealing(Arc::new(ScriptedSealer::new()))
        }

        /// A Core whose approved Tasks seal their outputs with `sealer`.
        fn sealing(sealer: Arc<ScriptedSealer>) -> Self {
            let repository = Arc::new(InMemoryObjectiveRepository::new());
            let bus = Arc::new(RecordingEventBus::new());
            let clock = Arc::new(FakeClock::new(1_000));
            Self {
                orchestrator: Orchestrator::new(
                    repository.clone(),
                    bus.clone(),
                    clock.clone(),
                    Arc::new(SequentialIds::new("id")),
                )
                .with_sealer(sealer),
                repository,
                bus,
                clock,
                executions: SequentialIds::new("exec"),
            }
        }

        fn create(&self, tasks: Vec<TaskDraft>) -> Objective {
            self.orchestrator
                .create(
                    ObjectiveDraft {
                        project_id: ProjectId::from_string("project-1"),
                        title: "Objective".to_owned(),
                        tasks,
                        origin: None,
                    },
                    &ConversationId::from_string("conversation-1"),
                    &cid(),
                )
                .unwrap()
        }

        fn task(&self, objective: &Objective, index: usize) -> Task {
            self.orchestrator
                .get(objective.objective_id(), &cid())
                .unwrap()
                .tasks()[index]
                .clone()
        }

        /// The Executions of the `index`th Task, as stored.
        fn attempts(&self, objective: &Objective, index: usize) -> Vec<Execution> {
            attempts(
                &self
                    .orchestrator
                    .get(objective.objective_id(), &cid())
                    .unwrap(),
                index,
            )
        }

        fn start(&self, task: &Task, agent: &str) -> ExecutionId {
            let execution_id = ExecutionId::generate(&self.executions);
            self.orchestrator
                .start_attempt(task.task_id(), start(&execution_id, agent), &cid())
                .unwrap()
                .expect("the task is due");
            execution_id
        }

        fn finish(&self, execution_id: &ExecutionId, end: AttemptEnd) -> Option<Objective> {
            self.orchestrator
                .finish_attempt(execution_id, end, &cid())
                .unwrap()
        }

        /// The turn of the attempt ended with `text` and the project's
        /// verification passed: the only way a Task completes on its own.
        fn complete(&self, execution_id: &ExecutionId, text: &str) -> Option<Objective> {
            self.verify(execution_id, text);
            self.orchestrator
                .finish_verification(execution_id, passed(), &cid())
                .unwrap()
        }

        /// The turn ended with `text`; the verification is `RUNNING`.
        fn verify(&self, execution_id: &ExecutionId, text: &str) {
            assert!(
                self.orchestrator
                    .begin_verification(execution_id, spec(), result(text), &cid())
                    .unwrap()
            );
            assert!(
                self.orchestrator
                    .mark_verification_running(execution_id, &cid())
                    .unwrap()
            );
        }

        fn types(&self) -> Vec<String> {
            self.bus
                .published()
                .iter()
                .map(|e| e.event_type.to_owned())
                .collect()
        }
    }

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    /// The Executions of the `index`th Task of `objective`, in attempt order.
    fn attempts(objective: &Objective, index: usize) -> Vec<Execution> {
        objective
            .executions_of(objective.tasks()[index].task_id())
            .into_iter()
            .cloned()
            .collect()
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

    fn start(execution_id: &ExecutionId, agent: &str) -> AttemptStart {
        AttemptStart {
            execution_id: execution_id.clone(),
            agent_id: AgentId::from_string(agent),
            runtime_id: RuntimeId::parse("test-runtime", &cid()).unwrap(),
            session_id: SessionId::from_string("session-1"),
            process_refs: vec![ProcessId::from_string("process-1")],
            routing: None,
        }
    }

    fn spec() -> SpecSnapshot {
        SpecSnapshot {
            command: vec!["npm".to_owned(), "test".to_owned()],
            expected_exit_code: 0,
            timeout_secs: 600,
            env_allow: Vec::new(),
            fingerprint: "sha256:spec".to_owned(),
        }
    }

    fn result(text: &str) -> ResultText {
        ResultText {
            text: Some(text.to_owned()),
            truncated: false,
        }
    }

    fn passed() -> VerificationOutcome {
        VerificationOutcome {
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
        }
    }

    fn ended(status: VerificationStatus, exit_code: Option<i32>) -> VerificationOutcome {
        VerificationOutcome {
            status,
            exit_code,
            duration_ms: Some(900),
            process_id: Some(ProcessId::from_string("verify-1")),
            stdout: None,
            stderr: Some(OutputTail {
                text: "1 failing\nAssertionError: 'a' == 'b'\n".to_owned(),
                truncated: false,
                total_bytes: 36,
            }),
            cause: None,
        }
    }

    fn person() -> Approver {
        Approver {
            origin: "desktop".to_owned(),
            caller: "user".to_owned(),
        }
    }

    fn completed(text: &str) -> AttemptEnd {
        AttemptEnd {
            outcome: AttemptOutcome::Completed,
            cause: None,
            failure_class: None,
            result: Some(ResultText {
                text: Some(text.to_owned()),
                truncated: false,
            }),
        }
    }

    fn failed(class: FailureClass) -> AttemptEnd {
        AttemptEnd {
            outcome: AttemptOutcome::Failed,
            cause: Some(Cause::new("runtime.turn_failed", "the runtime said no")),
            failure_class: Some(class),
            result: None,
        }
    }

    fn stopped() -> AttemptEnd {
        AttemptEnd {
            outcome: AttemptOutcome::Cancelled,
            cause: Some(Cause::new("agent.stopped", "stop requested")),
            failure_class: None,
            result: None,
        }
    }

    #[test]
    fn creating_makes_ready_only_the_tasks_without_dependencies_and_announces_each() {
        let fixture = Fixture::new();

        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"]), draft("c", &[])]);

        let states: Vec<_> = objective.tasks().iter().map(Task::status).collect();
        assert_eq!(
            states,
            [TaskState::Ready, TaskState::Created, TaskState::Ready]
        );
        assert_eq!(
            fixture.types(),
            [
                "task.created",
                "task.created",
                "task.created",
                "task.ready",
                "task.ready"
            ]
        );
        let events = fixture.bus.published();
        assert!(events.iter().all(|event| {
            event.source == "Orchestrator" && event.correlation_id == events[0].correlation_id
        }));
        assert_eq!(events[3].payload["from"], "CREATED");
        assert_eq!(events[3].payload["to"], "READY");
        assert_eq!(fixture.repository.list(&cid()).unwrap(), [objective]);
    }

    #[test]
    fn a_completed_task_keeps_its_result_and_releases_the_dependents() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![
            draft("a", &[]),
            draft("b", &["a"]),
            draft("c", &["a"]),
        ]);
        let a = fixture.task(&objective, 0);
        let execution = fixture.start(&a, "agent-1");
        assert_eq!(fixture.task(&objective, 0).status(), TaskState::Running);
        fixture.bus.clear();

        let updated = fixture.complete(&execution, "done").unwrap();

        let a = &updated.tasks()[0];
        assert_eq!(a.status(), TaskState::Completed);
        let result = a.result().unwrap();
        assert_eq!(result.text.as_deref(), Some("done"));
        assert_eq!(result.execution_id, execution);
        assert_eq!(
            result.evidence,
            Some(Evidence::Verification {
                execution_id: execution.clone(),
                fingerprint: "sha256:spec".to_owned(),
                exit_code: 0,
            })
        );
        assert_eq!(
            attempts(&updated, 0)[0].outcome(),
            Some(AttemptOutcome::Completed)
        );
        assert_eq!(updated.tasks()[1].status(), TaskState::Ready);
        assert_eq!(updated.tasks()[2].status(), TaskState::Ready);
        assert_eq!(
            fixture.types(),
            [
                "verification.started",
                "verification.finished",
                "task.completed",
                "handoff.published",
                "task.ready",
                "task.ready"
            ]
        );
        let completed = &fixture.bus.published()[2];
        assert_eq!(completed.payload["execution_id"], execution.as_str());
        assert_eq!(completed.payload["evidence"], "verification");
    }

    #[test]
    fn a_task_whose_dependency_is_not_completed_does_not_start() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let b = fixture.task(&objective, 1);

        let started = fixture
            .orchestrator
            .start_attempt(
                b.task_id(),
                start(&ExecutionId::from_string("x"), "agent-1"),
                &cid(),
            )
            .unwrap();

        assert_eq!(started, None);
        assert_eq!(fixture.task(&objective, 1).status(), TaskState::Created);
    }

    #[test]
    fn a_retryable_failure_is_retried_after_the_backoff_with_a_new_attempt() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let first = fixture.start(&fixture.task(&objective, 0), "agent-1");

        let after = fixture
            .finish(&first, failed(FailureClass::Retryable))
            .unwrap();
        let task = &after.tasks()[0];
        assert_eq!(task.status(), TaskState::Ready);
        assert_eq!(task.not_before(), Some(Timestamp::from_unix_millis(6_000)));
        assert!(!task.is_due(Timestamp::from_unix_millis(5_999)));
        let first_attempt = attempts(&after, 0)[0].clone();

        fixture.clock.set(6_000);
        let second = fixture.start(&fixture.task(&objective, 0), "agent-2");
        let done = fixture.complete(&second, "ok").unwrap();

        let task = &done.tasks()[0];
        assert_eq!(task.status(), TaskState::Completed);
        let executions = attempts(&done, 0);
        assert_eq!(executions.len(), 2);
        assert_eq!(
            executions[0], first_attempt,
            "the first attempt never changes"
        );
        assert_eq!(executions[1].attempt_number(), 2);
        assert_eq!(executions[1].agent_id().as_str(), "agent-2");
        assert_ne!(
            executions[1].execution_id(),
            first_attempt.execution_id(),
            "a retry is a new Execution"
        );
        assert_eq!(
            executions[1].parent_execution_id(),
            Some(first_attempt.execution_id())
        );
    }

    #[test]
    fn exhausting_the_retries_fails_the_task_and_every_dependent_without_a_loop() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![
            draft("a", &[]),
            draft("b", &["a"]),
            draft("c", &["b"]),
        ]);
        let mut attempts = 0;
        loop {
            fixture.clock.advance(120_000);
            let task = fixture.task(&objective, 0);
            if task.status() != TaskState::Ready {
                break;
            }
            let execution = fixture.start(&task, "agent-1");
            fixture.finish(&execution, failed(FailureClass::Retryable));
            attempts += 1;
            assert!(attempts <= 10, "the retry policy must end the loop");
        }

        let ended = fixture
            .orchestrator
            .get(objective.objective_id(), &cid())
            .unwrap();
        let a = &ended.tasks()[0];
        assert_eq!(attempts, 2, "max_retries 1 allows 2 attempts");
        assert_eq!(a.status(), TaskState::Failed);
        assert_eq!(a.cause().unwrap().code, "task.retries_exhausted");
        for dependent in &ended.tasks()[1..] {
            assert_eq!(dependent.status(), TaskState::Failed);
            assert_eq!(dependent.cause().unwrap().code, "task.dependency_failed");
        }
        assert_eq!(ended.status(), ObjectiveStatus::Failed);
    }

    #[test]
    fn a_fatal_failure_fails_the_task_at_once() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");

        let ended = fixture
            .finish(&execution, failed(FailureClass::Fatal))
            .unwrap();

        assert_eq!(ended.tasks()[0].status(), TaskState::Failed);
        assert_eq!(
            ended.tasks()[0].cause().unwrap().code,
            "runtime.turn_failed"
        );
    }

    #[test]
    fn a_stopped_agent_cancels_the_attempt_and_the_task_waits_again_without_spending_a_retry() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");

        let after = fixture.finish(&execution, stopped()).unwrap();

        let task = &after.tasks()[0];
        assert_eq!(task.status(), TaskState::Ready);
        assert_eq!(task.not_before(), None);
        assert_eq!(after.failures(task.task_id()), 0);
        assert_eq!(
            attempts(&after, 0)[0].outcome(),
            Some(AttemptOutcome::Cancelled)
        );
        assert_eq!(task.cause().unwrap().code, "agent.stopped");
    }

    #[test]
    fn a_late_fact_about_an_ended_attempt_changes_nothing() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.complete(&execution, "first");
        let before = fixture.task(&objective, 0);
        fixture.bus.clear();

        let late = fixture.finish(&execution, failed(FailureClass::Retryable));
        fixture
            .orchestrator
            .add_process_ref(&execution, ProcessId::from_string("late"), &cid())
            .unwrap();

        assert_eq!(late, None);
        assert_eq!(fixture.task(&objective, 0), before);
        assert!(fixture.bus.published().is_empty());
    }

    #[test]
    fn cancelling_ends_the_running_attempt_and_the_dependents_and_is_idempotent() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"]), draft("c", &[])]);
        let a = fixture.task(&objective, 0);
        let execution = fixture.start(&a, "agent-1");

        let cancellation = fixture
            .orchestrator
            .cancel_task(a.task_id(), "cancelled by the user", None, &cid())
            .unwrap();

        assert_eq!(
            cancellation.interrupted,
            [InterruptedAttempt {
                task_id: a.task_id().clone(),
                execution_id: execution.clone(),
                agent_id: AgentId::from_string("agent-1"),
            }]
        );
        let tasks = cancellation.objective.tasks();
        assert_eq!(tasks[0].status(), TaskState::Cancelled);
        assert_eq!(
            attempts(&cancellation.objective, 0)[0].outcome(),
            Some(AttemptOutcome::Cancelled)
        );
        assert_eq!(tasks[1].status(), TaskState::Cancelled);
        assert_eq!(tasks[1].cause().unwrap().code, "task.dependency_cancelled");
        assert_eq!(
            tasks[2].status(),
            TaskState::Ready,
            "an independent task goes on"
        );

        fixture.bus.clear();
        let again = fixture
            .orchestrator
            .cancel_task(a.task_id(), "again", None, &cid())
            .unwrap();
        assert!(again.interrupted.is_empty());
        assert!(fixture.bus.published().is_empty());
        assert_eq!(
            fixture.finish(&execution, completed("too late")),
            None,
            "a turn that ends after the cancellation is nobody's result"
        );
    }

    #[test]
    fn an_ended_task_cannot_be_cancelled_but_its_objective_cancels_the_rest() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &[])]);
        let a = fixture.task(&objective, 0);
        let execution = fixture.start(&a, "agent-1");
        fixture.complete(&execution, "done");

        let error = fixture
            .orchestrator
            .cancel_task(a.task_id(), "no", None, &cid())
            .unwrap_err();
        assert_eq!(error.code(), "task.state_conflict");
        assert_eq!(error.category(), ErrorCategory::User);

        let cancelled = fixture
            .orchestrator
            .cancel_objective(objective.objective_id(), "stop it all", None, &cid())
            .unwrap();
        let states: Vec<_> = cancelled
            .objective
            .tasks()
            .iter()
            .map(Task::status)
            .collect();
        assert_eq!(states, [TaskState::Completed, TaskState::Cancelled]);
        assert_eq!(cancelled.objective.status(), ObjectiveStatus::Cancelled);
    }

    #[test]
    fn a_restart_crashes_the_running_attempt_once_and_requeues_the_task() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");

        let reconciled = fixture
            .orchestrator
            .reconcile_after_restart(&cid())
            .unwrap();
        let again = fixture
            .orchestrator
            .reconcile_after_restart(&cid())
            .unwrap();

        let a = fixture.task(&objective, 0);
        assert_eq!(reconciled, [a.task_id().clone()]);
        assert!(again.is_empty(), "a second run finds nothing to change");
        assert_eq!(a.status(), TaskState::Ready);
        let executions = fixture.attempts(&objective, 0);
        assert_eq!(executions.len(), 1, "no attempt is duplicated");
        assert_eq!(executions[0].execution_id(), &execution);
        assert_eq!(executions[0].outcome(), Some(AttemptOutcome::Crashed));
        assert_eq!(
            executions[0].cause().unwrap().code,
            "recovery.cortex_restart"
        );
        assert_eq!(fixture.task(&objective, 1).status(), TaskState::Ready);
    }

    #[test]
    fn a_start_that_reuses_an_execution_id_is_refused_and_changes_nothing() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &[])]);
        let other = fixture.create(vec![draft("c", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.finish(&execution, stopped());
        let before = fixture.orchestrator.list(&cid()).unwrap();
        fixture.bus.clear();

        for task in [
            fixture.task(&objective, 0),
            fixture.task(&objective, 1),
            fixture.task(&other, 0),
        ] {
            let error = fixture
                .orchestrator
                .start_attempt(task.task_id(), start(&execution, "agent-2"), &cid())
                .unwrap_err();
            assert_eq!(error.code(), "execution.duplicate_id");
        }

        assert_eq!(fixture.orchestrator.list(&cid()).unwrap(), before);
        assert!(fixture.bus.published().is_empty());
    }

    #[test]
    fn a_failed_write_changes_nothing_and_publishes_nothing() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let task = fixture.task(&objective, 0);
        fixture.bus.clear();
        fixture.repository.fail_writes(true);

        let started = fixture.orchestrator.start_attempt(
            task.task_id(),
            start(&ExecutionId::from_string("x"), "agent-1"),
            &cid(),
        );
        let created = fixture.orchestrator.create(
            ObjectiveDraft {
                project_id: ProjectId::from_string("project-1"),
                title: "Another".to_owned(),
                tasks: vec![draft("a", &[])],
                origin: None,
            },
            &ConversationId::from_string("conversation-1"),
            &cid(),
        );

        assert_eq!(started.unwrap_err().code(), "storage.write_failed");
        assert_eq!(created.unwrap_err().code(), "storage.write_failed");
        fixture.repository.fail_writes(false);
        assert_eq!(fixture.task(&objective, 0), task);
        assert_eq!(fixture.orchestrator.list(&cid()).unwrap().len(), 1);
        assert!(fixture.bus.published().is_empty());
    }

    #[test]
    fn a_failure_of_a_class_the_retry_policy_leaves_out_fails_the_task_at_once() {
        let fixture = Fixture::new();
        let mut crashes_only = draft("a", &[]);
        crashes_only.retry_policy.max_retries = 3;
        crashes_only.retry_policy.retry_on = crate::task::RetryOn {
            failed: false,
            crashed: true,
        };
        let objective = fixture.create(vec![crashes_only]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");

        let after = fixture
            .finish(&execution, failed(FailureClass::Retryable))
            .unwrap();

        let task = &after.tasks()[0];
        assert_eq!(task.status(), TaskState::Failed);
        assert_eq!(attempts(&after, 0).len(), 1);
        assert_eq!(
            fixture.bus.published().last().unwrap().payload["reason"],
            "the retry policy does not retry this class of failure"
        );
    }

    #[test]
    fn every_event_of_a_task_a_hook_created_names_the_chain_of_hooks() {
        let fixture = Fixture::new();
        let origin = crate::hook::HookOrigin::new(vec!["on-done".to_owned()]);
        let objective = fixture
            .orchestrator
            .create(
                ObjectiveDraft {
                    project_id: ProjectId::from_string("project-1"),
                    title: "From a hook".to_owned(),
                    tasks: vec![draft("a", &[])],
                    origin: Some(origin.clone()),
                },
                &ConversationId::from_string("conversation-1"),
                &cid(),
            )
            .unwrap();
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.complete(&execution, "ok");

        let events = fixture.bus.published();
        assert_eq!(
            fixture.types(),
            [
                "task.created",
                "task.ready",
                "task.started",
                "verification.started",
                "verification.finished",
                "task.completed",
                "handoff.published"
            ]
        );
        for event in &events {
            assert_eq!(
                event.payload["hook_origin"],
                origin.to_json(),
                "{}",
                event.event_type
            );
        }
        assert_eq!(fixture.task(&objective, 0).origin(), Some(&origin));
        let users = fixture.create(vec![draft("b", &[])]);
        assert_eq!(fixture.task(&users, 0).origin(), None);
        assert!(
            fixture
                .bus
                .published()
                .last()
                .unwrap()
                .payload
                .get("hook_origin")
                .is_none()
        );
    }

    #[test]
    fn a_turn_without_evidence_never_completes_the_task() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");

        let ended = fixture.finish(&execution, completed("trust me")).unwrap();

        let a = &ended.tasks()[0];
        assert_eq!(a.status(), TaskState::Blocked);
        assert_eq!(a.cause().unwrap().code, NOT_CONFIGURED);
        assert_eq!(a.result(), None, "BLOCKED has no result (I-T2)");
        assert_eq!(
            attempts(&ended, 0)[0].outcome(),
            Some(AttemptOutcome::Completed)
        );
        assert_eq!(ended.tasks()[1].status(), TaskState::Created, "b waits");
        assert_eq!(ended.status(), ObjectiveStatus::Blocked);
        assert_eq!(
            fixture.types().last().map(String::as_str),
            Some("task.blocked")
        );
    }

    #[test]
    fn a_project_without_verification_keeps_the_candidate_and_blocks_the_task() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");

        let ended = fixture
            .orchestrator
            .complete_without_verification(&execution, result("my answer"), &cid())
            .unwrap()
            .unwrap();

        let a = &ended.tasks()[0];
        assert_eq!(a.status(), TaskState::Blocked);
        let executions = attempts(&ended, 0);
        let record = executions[0].verification().unwrap();
        assert_eq!(record.status, VerificationStatus::NotConfigured);
        assert_eq!(record.candidate_result, Some(result("my answer")));
        let decided = scheduler::schedule(
            std::slice::from_ref(&ended),
            &[],
            &scheduler::ParallelLimits::tasks(2),
            Timestamp::from_unix_millis(1_000),
            |_| crate::routing::RoutingPolicy::default(),
            &cid(),
        );
        let scheduler::Decision::Wait(reason) = &decided[0].decision else {
            panic!("a BLOCKED task waits: {decided:?}");
        };
        assert_eq!(reason.code(), "waiting.blocked");
        assert!(
            reason.message().contains("approve it"),
            "{}",
            reason.message()
        );
    }

    #[test]
    fn a_failed_verification_is_retried_with_its_output_and_then_blocks_never_completing() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let first = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.verify(&first, "fixed");

        let after = fixture
            .orchestrator
            .finish_verification(&first, ended(VerificationStatus::Failed, Some(1)), &cid())
            .unwrap()
            .unwrap();

        let a = &after.tasks()[0];
        assert_eq!(
            a.status(),
            TaskState::Ready,
            "the retry policy allows one more"
        );
        assert!(a.not_before().is_some(), "after the backoff");
        let executions = attempts(&after, 0);
        let attempt = &executions[0];
        assert_eq!(attempt.outcome(), Some(AttemptOutcome::Failed));
        assert_eq!(attempt.failure_class(), Some(FailureClass::Retryable));
        let cause = attempt.cause().unwrap();
        assert_eq!(cause.code, "verification.failed");
        assert!(
            cause
                .message
                .contains("`npm test` exited with 1 (expected 0): AssertionError"),
            "the root cause names the command and the last line: {}",
            cause.message
        );
        let record = attempt.verification().unwrap();
        assert_eq!(record.status, VerificationStatus::Failed);
        assert_eq!(record.exit_code, Some(1));
        let input = after.instruction_for(a.task_id(), "").unwrap();
        assert!(
            input.contains("did not pass the project's verification"),
            "{input}"
        );

        fixture.clock.advance(120_000);
        let second = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.verify(&second, "fixed again");
        let blocked = fixture
            .orchestrator
            .finish_verification(&second, ended(VerificationStatus::Failed, Some(1)), &cid())
            .unwrap()
            .unwrap();

        let a = &blocked.tasks()[0];
        assert_eq!(
            a.status(),
            TaskState::Blocked,
            "not FAILED: a person can still decide"
        );
        assert_eq!(a.cause().unwrap().code, "verification.failed");
        assert_eq!(
            blocked.tasks()[1].status(),
            TaskState::Created,
            "no cascade"
        );
        assert_eq!(blocked.status(), ObjectiveStatus::Blocked);
        assert!(
            blocked
                .tasks()
                .iter()
                .all(|task| task.status() != TaskState::Completed)
        );
    }

    #[test]
    fn a_verification_that_cannot_run_blocks_at_once_without_a_retry() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.verify(&execution, "done");

        let ended = fixture
            .orchestrator
            .finish_verification(
                &execution,
                VerificationOutcome {
                    cause: Some(Cause::new(
                        "verification.not_run",
                        "npm was not found in PATH",
                    )),
                    ..super::tests::ended(VerificationStatus::NotRun, None)
                },
                &cid(),
            )
            .unwrap()
            .unwrap();

        let a = &ended.tasks()[0];
        assert_eq!(a.status(), TaskState::Blocked);
        assert_eq!(
            attempts(&ended, 0).len(),
            1,
            "a permanent failure is not retried"
        );
        assert_eq!(
            attempts(&ended, 0)[0].failure_class(),
            Some(FailureClass::UserActionRequired)
        );
        assert_eq!(a.cause().unwrap().message, "npm was not found in PATH");
    }

    #[test]
    fn a_timeout_is_a_transient_failure_of_its_own() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.verify(&execution, "done");

        let ended = fixture
            .orchestrator
            .finish_verification(
                &execution,
                ended(VerificationStatus::TimedOut, None),
                &cid(),
            )
            .unwrap()
            .unwrap();

        let executions = attempts(&ended, 0);
        let attempt = &executions[0];
        assert_eq!(attempt.cause().unwrap().code, "verification.timed_out");
        assert_eq!(
            attempt.verification().unwrap().status,
            VerificationStatus::TimedOut
        );
        assert_eq!(ended.tasks()[0].status(), TaskState::Ready);
    }

    #[test]
    fn cancelling_during_the_verification_ends_it_and_its_late_result_changes_nothing() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let a = fixture.task(&objective, 0);
        let execution = fixture.start(&a, "agent-1");
        fixture.verify(&execution, "done");

        let cancellation = fixture
            .orchestrator
            .cancel_task(
                a.task_id(),
                "cancelled by the user",
                Some(&person()),
                &cid(),
            )
            .unwrap();

        let task = &cancellation.objective.tasks()[0];
        assert_eq!(task.status(), TaskState::Cancelled);
        assert_eq!(
            attempts(&cancellation.objective, 0)[0]
                .verification()
                .unwrap()
                .status,
            VerificationStatus::Cancelled
        );
        assert_eq!(
            cancellation.interrupted.len(),
            1,
            "its Agent is still to release"
        );
        assert!(
            task.decisions().is_empty(),
            "it was not BLOCKED: no decision about a block"
        );
        fixture.bus.clear();
        let late = fixture
            .orchestrator
            .finish_verification(&execution, passed(), &cid())
            .unwrap();
        assert_eq!(late, None);
        assert!(fixture.bus.published().is_empty());
        assert!(
            !fixture
                .orchestrator
                .mark_verification_running(&execution, &cid())
                .unwrap(),
            "nothing may launch for an ended attempt"
        );
    }

    #[test]
    fn an_attempt_that_ends_another_way_ends_its_verification_as_it_says() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &[]), draft("c", &[])]);
        let stopped_run = fixture.start(&fixture.task(&objective, 0), "agent-1");
        let crashed_run = fixture.start(&fixture.task(&objective, 1), "agent-2");
        let restarted_run = fixture.start(&fixture.task(&objective, 2), "agent-3");
        for execution in [&stopped_run, &crashed_run, &restarted_run] {
            fixture.verify(execution, "done");
        }

        fixture.finish(&stopped_run, stopped());
        fixture.finish(
            &crashed_run,
            AttemptEnd {
                outcome: AttemptOutcome::Crashed,
                cause: Some(Cause::new("agent.crashed", "the runtime died")),
                failure_class: Some(FailureClass::Retryable),
                result: None,
            },
        );
        fixture
            .orchestrator
            .reconcile_after_restart(&cid())
            .unwrap();

        let status = |index: usize| {
            fixture.attempts(&objective, index)[0]
                .verification()
                .unwrap()
                .status
        };
        assert_eq!(status(0), VerificationStatus::Cancelled);
        assert_eq!(status(1), VerificationStatus::Aborted);
        assert_eq!(status(2), VerificationStatus::Interrupted);
        for index in 0..3 {
            let task = fixture.task(&objective, index);
            assert_eq!(
                task.status(),
                TaskState::Ready,
                "no restart or stop completes it"
            );
            assert_eq!(task.result(), None);
        }
    }

    #[test]
    fn a_person_approves_a_blocked_task_and_the_decision_is_recorded() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let a = fixture.task(&objective, 0);
        let execution = fixture.start(&a, "agent-1");
        fixture
            .orchestrator
            .complete_without_verification(&execution, result("my answer"), &cid())
            .unwrap();
        fixture.clock.set(7_000);
        fixture.bus.clear();

        let approved = fixture
            .orchestrator
            .approve_task(
                a.task_id(),
                Some(&execution),
                &person(),
                Some("checked by hand".to_owned()),
                &cid(),
            )
            .unwrap();

        let a = &approved.tasks()[0];
        assert_eq!(a.status(), TaskState::Completed);
        let result = a.result().unwrap();
        assert_eq!(result.text.as_deref(), Some("my answer"));
        assert_eq!(result.execution_id, execution);
        assert_eq!(
            result.evidence,
            Some(Evidence::HumanApproval {
                approver: person(),
                decided_at: Timestamp::from_unix_millis(7_000),
            })
        );
        let decision = &a.decisions()[0];
        assert_eq!(decision.decision, DecisionKind::Approve);
        assert_eq!(decision.blocked_cause, NOT_CONFIGURED);
        assert_eq!(decision.objective_id, *objective.objective_id());
        assert_eq!(decision.approver, person());
        assert_eq!(decision.decided_at, Timestamp::from_unix_millis(7_000));
        assert_eq!(decision.note.as_deref(), Some("checked by hand"));
        assert_eq!(
            approved.tasks()[1].status(),
            TaskState::Ready,
            "b may start now"
        );
        assert_eq!(
            fixture.types(),
            ["task.completed", "handoff.published", "task.ready"]
        );
        assert_eq!(
            fixture.bus.published()[0].payload["evidence"],
            "human_approval"
        );

        let again = fixture
            .orchestrator
            .approve_task(a.task_id(), None, &person(), None, &cid())
            .unwrap_err();
        assert_eq!(
            again.code(),
            "task.state_conflict",
            "only a BLOCKED task is approved"
        );
    }

    #[test]
    fn a_decision_names_the_attempt_it_resolved_and_a_stale_or_repeated_one_changes_nothing() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &[])]);
        let (a, b) = (fixture.task(&objective, 0), fixture.task(&objective, 1));
        let first = fixture.start(&a, "agent-1");
        fixture
            .orchestrator
            .complete_without_verification(&first, result("one"), &cid())
            .unwrap();
        let decide = |approve: bool, task: &Task, seen: Option<&ExecutionId>| {
            if approve {
                fixture
                    .orchestrator
                    .approve_task(task.task_id(), seen, &person(), None, &cid())
            } else {
                fixture
                    .orchestrator
                    .retry_task(task.task_id(), seen, &person(), None, &cid())
            }
        };

        let elsewhere = ExecutionId::from_string("elsewhere");
        let wrong = decide(true, &a, Some(&elsewhere)).unwrap_err();
        assert_eq!(wrong.code(), "task.state_conflict", "not the attempt seen");
        assert!(fixture.task(&objective, 0).decisions().is_empty());

        let retried = decide(false, &a, Some(&first)).unwrap();
        let task = &retried.tasks()[0];
        assert_eq!(task.status(), TaskState::Ready);
        assert_eq!(task.decisions()[0].decision, DecisionKind::Retry);
        assert_eq!(task.decisions()[0].execution_id.as_ref(), Some(&first));
        fixture.bus.clear();
        let repeated = decide(false, &a, Some(&first)).unwrap();
        assert_eq!(repeated.tasks()[0].decisions().len(), 1, "recorded once");
        assert_eq!(repeated.tasks()[0].status(), TaskState::Ready);
        assert!(fixture.types().is_empty(), "a repeat publishes nothing");

        let second = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture
            .orchestrator
            .complete_without_verification(&second, result("two"), &cid())
            .unwrap();
        let stale_retry = decide(false, &a, Some(&first)).unwrap();
        let task = &stale_retry.tasks()[0];
        assert_eq!(
            task.status(),
            TaskState::Blocked,
            "the new block is untouched"
        );
        assert_eq!(task.decisions().len(), 1);
        let stale_approval = decide(true, &a, Some(&first)).unwrap_err();
        assert_eq!(stale_approval.code(), "task.state_conflict");
        assert_eq!(fixture.task(&objective, 0).decisions().len(), 1);

        let approved = decide(true, &a, Some(&second)).unwrap();
        let task = &approved.tasks()[0];
        assert_eq!(task.status(), TaskState::Completed);
        assert_eq!(task.result().unwrap().text.as_deref(), Some("two"));
        assert_eq!(task.decisions()[1].decision, DecisionKind::Approve);
        assert_eq!(task.decisions()[1].execution_id.as_ref(), Some(&second));
        fixture.bus.clear();
        let repeated = decide(true, &a, Some(&second)).unwrap();
        assert_eq!(repeated.tasks()[0].decisions().len(), 2, "recorded once");
        assert!(fixture.types().is_empty(), "a repeat publishes nothing");

        let not_blocked = decide(true, &b, Some(&second)).unwrap_err();
        assert_eq!(
            not_blocked.code(),
            "task.state_conflict",
            "b was never blocked"
        );
        let unknown = fixture
            .orchestrator
            .approve_task(
                &TaskId::from_string("nowhere"),
                None,
                &person(),
                None,
                &cid(),
            )
            .unwrap_err();
        assert_eq!(unknown.code(), "task.not_found");
    }

    #[test]
    fn a_retry_a_person_asks_for_blocks_again_on_any_failure() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let a = fixture.task(&objective, 0);
        let execution = fixture.start(&a, "agent-1");
        fixture.finish(&execution, completed("unverified"));

        let retried = fixture
            .orchestrator
            .retry_task(a.task_id(), None, &person(), None, &cid())
            .unwrap();
        let task = &retried.tasks()[0];
        assert_eq!(task.status(), TaskState::Ready);
        assert_eq!(
            task.not_before(),
            None,
            "a person's retry waits for no backoff"
        );
        assert_eq!(task.cause().unwrap().code, "task.retried_by_user");
        assert_eq!(task.decisions()[0].decision, DecisionKind::Retry);

        let second = fixture.start(&fixture.task(&objective, 0), "agent-1");
        let blocked = fixture
            .finish(&second, failed(FailureClass::Fatal))
            .unwrap();

        let task = &blocked.tasks()[0];
        assert_eq!(
            task.status(),
            TaskState::Blocked,
            "not FAILED with a cascade"
        );
        assert_eq!(task.cause().unwrap().code, "runtime.turn_failed");
        assert_eq!(blocked.tasks()[1].status(), TaskState::Created);
        let refused = fixture
            .orchestrator
            .approve_task(task.task_id(), None, &person(), None, &cid())
            .unwrap_err();
        assert_eq!(
            refused.code(),
            "task.state_conflict",
            "a block a verification did not cause is not approved"
        );
    }

    #[test]
    fn cancelling_a_blocked_task_records_the_decision_and_cancels_its_dependents() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let a = fixture.task(&objective, 0);
        let execution = fixture.start(&a, "agent-1");
        fixture.finish(&execution, completed("unverified"));

        let cancellation = fixture
            .orchestrator
            .cancel_task(
                a.task_id(),
                "cancelled by the user",
                Some(&person()),
                &cid(),
            )
            .unwrap();

        let tasks = cancellation.objective.tasks();
        assert_eq!(tasks[0].status(), TaskState::Cancelled);
        assert_eq!(tasks[0].decisions()[0].decision, DecisionKind::Cancel);
        assert_eq!(tasks[0].decisions()[0].blocked_cause, NOT_CONFIGURED);
        assert_eq!(tasks[1].status(), TaskState::Cancelled);
        assert!(
            cancellation.interrupted.is_empty(),
            "a BLOCKED task runs nothing"
        );
    }

    #[test]
    fn a_verification_begins_once_and_only_on_a_running_attempt() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        assert!(
            fixture
                .orchestrator
                .begin_verification(&execution, spec(), result("one"), &cid())
                .unwrap()
        );
        assert!(
            !fixture
                .orchestrator
                .begin_verification(&execution, spec(), result("two"), &cid())
                .unwrap(),
            "a repeated turn end does not restart it"
        );
        let record = fixture.attempts(&objective, 0)[0]
            .verification()
            .unwrap()
            .clone();
        assert_eq!(record.status, VerificationStatus::Pending);
        assert_eq!(record.candidate_result, Some(result("one")));
        assert!(
            !fixture
                .orchestrator
                .begin_verification(
                    &ExecutionId::from_string("nobody"),
                    spec(),
                    result("x"),
                    &cid()
                )
                .unwrap()
        );
        let refused = fixture
            .orchestrator
            .finish_verification(
                &execution,
                ended(VerificationStatus::Cancelled, None),
                &cid(),
            )
            .unwrap_err();
        assert_eq!(
            refused.category(),
            ErrorCategory::Internal,
            "only natural ends"
        );
    }

    fn drafted_with_outputs(key: &str, depends_on: &[&str], outputs: &[&str]) -> TaskDraft {
        TaskDraft {
            outputs: outputs.iter().map(|path| (*path).to_owned()).collect(),
            ..draft(key, depends_on)
        }
    }

    fn stored(fixture: &Fixture, objective: &Objective) -> Objective {
        fixture
            .orchestrator
            .get(objective.objective_id(), &cid())
            .unwrap()
    }

    fn delivery_of(handoff: &Handoff) -> &crate::handoff::Delivery {
        match &handoff.outcome {
            HandoffOutcome::Completed(delivery) => delivery,
            other => panic!("not a success: {other:?}"),
        }
    }

    #[test]
    fn an_approved_task_hands_over_its_sealed_outputs_in_the_write_that_releases_its_dependents() {
        let sealer = Arc::new(ScriptedSealer::new().with_file("out/a.txt", 12, "abc123"));
        let fixture = Fixture::sealing(sealer.clone());
        let objective = fixture.create(vec![
            drafted_with_outputs("a", &[], &["out/a.txt", "out/gone.txt"]),
            draft("b", &["a"]),
        ]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        assert_eq!(fixture.attempts(&objective, 0)[0].handoff(), None);
        fixture.bus.clear();

        fixture.complete(&execution, "Wrote out/a.txt.\nSecond line.");

        let after = stored(&fixture, &objective);
        let handoff = after.handoff_of(&execution).expect("published");
        assert_eq!(handoff.version, HANDOFF_VERSION);
        assert_eq!(handoff.source.execution_id, execution);
        assert_eq!(handoff.source.task_id, *objective.tasks()[0].task_id());
        assert_eq!(handoff.source.objective_id, *objective.objective_id());
        assert_eq!(
            handoff.source.project_id,
            ProjectId::from_string("project-1")
        );
        assert_eq!(handoff.source.attempt_number, 1);
        let delivery = delivery_of(&handoff);
        assert_eq!(delivery.summary, "Wrote out/a.txt.");
        assert_eq!(
            delivery.result.as_deref(),
            Some("Wrote out/a.txt.\nSecond line.")
        );
        assert_eq!(
            delivery.artifacts,
            [Artifact {
                path: "out/a.txt".to_owned(),
                bytes: 12,
                sha256: "abc123".to_owned()
            }]
        );
        assert_eq!(
            delivery.refused,
            [RefusedOutput {
                path: "out/gone.txt".to_owned(),
                reason: Refusal::Missing
            }]
        );
        assert!(matches!(delivery.evidence, Evidence::Verification { .. }));
        assert_eq!(sealer.sealed(), ["out/a.txt", "out/gone.txt"]);
        // The dependent is ready in the very write that carries the handoff.
        assert_eq!(after.tasks()[1].status(), TaskState::Ready);
        let incoming = after.incoming_handoffs(after.tasks()[1].task_id());
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].title, "Task a");
        assert_eq!(incoming[0].handoff, Ok(handoff));
        let published = &fixture.bus.published();
        let event = published
            .iter()
            .find(|event| event.event_type == "handoff.published")
            .expect("announced");
        assert_eq!(event.payload["execution_id"], execution.as_str());
        assert_eq!(event.payload["artifacts"], 1);
        assert_eq!(event.payload["refused"], 1);
        let payload = event.payload.to_string();
        assert!(
            !payload.contains("out/a.txt") && !payload.contains("abc123"),
            "the event counts artifacts, it never names them: {payload}"
        );
    }

    #[test]
    fn a_task_that_declares_no_output_never_asks_the_sealer() {
        let sealer = Arc::new(ScriptedSealer::new());
        let fixture = Fixture::sealing(sealer.clone());
        let objective = fixture.create(vec![draft("a", &[])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");

        fixture.complete(&execution, "done");

        assert!(sealer.sealed().is_empty());
        let handoff = stored(&fixture, &objective).handoff_of(&execution).unwrap();
        assert!(delivery_of(&handoff).artifacts.is_empty());
    }

    #[test]
    fn a_person_s_approval_publishes_the_handoff_with_that_evidence_and_not_before() {
        let sealer = Arc::new(ScriptedSealer::new().with_file("out/a.txt", 3, "def"));
        let fixture = Fixture::sealing(sealer);
        let objective = fixture.create(vec![
            drafted_with_outputs("a", &[], &["out/a.txt"]),
            draft("b", &["a"]),
        ]);
        let a = fixture.task(&objective, 0);
        let execution = fixture.start(&a, "agent-1");
        fixture
            .orchestrator
            .complete_without_verification(&execution, result("my answer"), &cid())
            .unwrap();

        // The attempt completed but nobody approved it: nothing is handed over.
        let blocked = stored(&fixture, &objective);
        assert_eq!(blocked.tasks()[0].status(), TaskState::Blocked);
        assert_eq!(blocked.handoff_of(&execution), None);

        fixture
            .orchestrator
            .approve_task(a.task_id(), Some(&execution), &person(), None, &cid())
            .unwrap();

        let approved = stored(&fixture, &objective);
        let handoff = approved
            .handoff_of(&execution)
            .expect("published on approval");
        let delivery = delivery_of(&handoff);
        assert_eq!(delivery.artifacts.len(), 1);
        assert!(matches!(
            delivery.evidence,
            Evidence::HumanApproval { ref approver, .. } if *approver == person()
        ));
        assert_eq!(
            approved.incoming_handoffs(approved.tasks()[1].task_id())[0].handoff,
            Ok(handoff)
        );
    }

    #[test]
    fn a_failure_or_a_cancellation_hands_over_its_status_and_cause_never_a_result() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![
            drafted_with_outputs("a", &[], &["out/a.txt"]),
            draft("b", &["a"]),
            draft("c", &[]),
        ]);
        let a = fixture.start(&fixture.task(&objective, 0), "agent-1");
        let c = fixture.start(&fixture.task(&objective, 2), "agent-2");
        assert_eq!(stored(&fixture, &objective).handoff_of(&a), None, "it runs");

        fixture.finish(&a, failed(FailureClass::Fatal));
        fixture.finish(&c, stopped());

        let after = stored(&fixture, &objective);
        let failed_handoff = after.handoff_of(&a).expect("a failure is handed over too");
        assert_eq!(failed_handoff.outcome.status(), "failed");
        assert!(matches!(
            &failed_handoff.outcome,
            HandoffOutcome::Failed(why)
                if why.cause.as_ref().is_some_and(|cause| cause.code == "runtime.turn_failed")
        ));
        let cancelled_handoff = after.handoff_of(&c).expect("a cancellation too");
        assert_eq!(cancelled_handoff.outcome.status(), "cancelled");
        assert_eq!(cancelled_handoff.source.execution_id, c);
        // The dependent of the failed Task is failed, and no result reaches it.
        assert_eq!(after.tasks()[1].status(), TaskState::Failed);
        assert_eq!(
            after.incoming_handoffs(after.tasks()[1].task_id())[0].handoff,
            Err(Gap::NotCompleted)
        );
    }

    #[test]
    fn a_retry_hands_over_only_the_attempt_that_passed() {
        let sealer = Arc::new(ScriptedSealer::new().with_file("out/a.txt", 5, "second"));
        let fixture = Fixture::sealing(sealer);
        let objective = fixture.create(vec![
            drafted_with_outputs("a", &[], &["out/a.txt"]),
            draft("b", &["a"]),
        ]);
        let first = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.verify(&first, "first try");
        fixture
            .orchestrator
            .finish_verification(&first, ended(VerificationStatus::Failed, Some(1)), &cid())
            .unwrap();
        let mid = stored(&fixture, &objective);
        assert_eq!(mid.tasks()[0].status(), TaskState::Ready, "retried");
        assert_eq!(
            mid.incoming_handoffs(mid.tasks()[1].task_id())[0].handoff,
            Err(Gap::NotCompleted),
            "the failed attempt is no result"
        );
        fixture.clock.advance(120_000);
        let second = fixture.start(&fixture.task(&objective, 0), "agent-1");

        fixture.complete(&second, "second try");

        let after = stored(&fixture, &objective);
        assert_eq!(
            after.handoff_of(&first).unwrap().outcome.status(),
            "failed",
            "the obsolete attempt stays a failure"
        );
        let received = after
            .incoming_handoffs(after.tasks()[1].task_id())
            .remove(0);
        let handoff = received.handoff.expect("delivered");
        assert_eq!(handoff.source.execution_id, second);
        assert_eq!(handoff.source.attempt_number, 2);
        assert_eq!(delivery_of(&handoff).result.as_deref(), Some("second try"));
        assert_eq!(delivery_of(&handoff).artifacts[0].sha256, "second");
    }

    #[test]
    fn a_handoff_that_is_not_the_one_of_the_attempt_that_completed_the_task_is_not_delivered() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.complete(&execution, "done");
        let after = stored(&fixture, &objective);
        let b = after.tasks()[1].task_id().clone();
        assert!(after.incoming_handoffs(&b)[0].handoff.is_ok());

        let tampered = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut value = serde_json::to_value(&after).unwrap();
            edit(&mut value["executions"][0]["handoff"]);
            let objective: Objective = serde_json::from_value(value).unwrap();
            objective.incoming_handoffs(&b)[0].handoff.clone()
        };

        assert_eq!(
            tampered(&|handoff| handoff["source"]["execution_id"] = json!("exec-other")),
            Err(Gap::Mismatch),
            "another attempt"
        );
        assert_eq!(
            tampered(&|handoff| handoff["source"]["project_id"] = json!("project-2")),
            Err(Gap::Mismatch),
            "another project"
        );
        assert_eq!(
            tampered(&|handoff| handoff["source"]["objective_id"] = json!("objective-x")),
            Err(Gap::Mismatch),
            "another objective"
        );
        assert_eq!(
            tampered(&|handoff| handoff["source"]["task_id"] = json!("task-x")),
            Err(Gap::Mismatch),
            "another task"
        );
        assert_eq!(
            tampered(&|handoff| handoff["outcome"] = json!({"status": "failed", "cause": null})),
            Err(Gap::Mismatch),
            "not a success"
        );
        assert_eq!(
            tampered(&|handoff| handoff["version"] = json!(HANDOFF_VERSION + 1)),
            Err(Gap::UnknownVersion)
        );
        // A Task approved before handoffs existed has none.
        let mut legacy = serde_json::to_value(&after).unwrap();
        legacy["executions"][0]
            .as_object_mut()
            .unwrap()
            .remove("handoff");
        let legacy: Objective = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            legacy.incoming_handoffs(&b)[0].handoff,
            Err(Gap::NotPublished)
        );
    }

    #[test]
    fn an_objective_is_stored_in_the_conversation_it_was_given_in() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);

        let conversation = ConversationId::from_string("conversation-1");
        assert_eq!(objective.conversation_id(), Some(&conversation));
        assert_eq!(
            stored(&fixture, &objective).conversation_id(),
            Some(&conversation)
        );
    }

    #[test]
    fn a_fan_in_receives_one_handoff_per_declared_dependency_in_the_order_declared() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![
            draft("a", &[]),
            draft("b", &[]),
            draft("c", &["b", "a"]),
        ]);
        for index in [0, 1] {
            let execution = fixture.start(&fixture.task(&objective, index), "agent-1");
            fixture.complete(&execution, &format!("result {index}"));
        }

        let after = stored(&fixture, &objective);
        let c = after.tasks()[2].task_id().clone();
        assert_eq!(after.tasks()[2].status(), TaskState::Ready);
        let incoming = after.incoming_handoffs(&c);

        assert_eq!(
            incoming
                .iter()
                .map(|i| i.title.as_str())
                .collect::<Vec<_>>(),
            ["Task b", "Task a"]
        );
        let results: Vec<_> = incoming
            .iter()
            .map(|i| delivery_of(i.handoff.as_ref().unwrap()).summary.clone())
            .collect();
        assert_eq!(results, ["result 1", "result 0"]);
        // An Objective that is not its own gets nothing: the Task itself is unknown.
        assert!(
            after
                .incoming_handoffs(&TaskId::from_string("task-x"))
                .is_empty()
        );
    }

    #[test]
    fn an_artifact_that_changed_after_the_handoff_is_a_state_the_consumer_is_told() {
        let sealer = Arc::new(ScriptedSealer::new().with_file("out/a.txt", 5, "one"));
        let fixture = Fixture::sealing(sealer.clone());
        let objective = fixture.create(vec![
            drafted_with_outputs("a", &[], &["out/a.txt"]),
            draft("b", &["a"]),
        ]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.complete(&execution, "done");
        let after = stored(&fixture, &objective);
        let incoming = after.incoming_handoffs(after.tasks()[1].task_id());
        let handoff = incoming[0].handoff.clone().unwrap();
        let artifact = delivery_of(&handoff).artifacts[0].clone();

        sealer.set_state("out/a.txt", ArtifactState::Changed);
        let state = sealer.check(&ProjectId::from_string("project-1"), None, &artifact);
        let context = render_context(&[crate::handoff::Checked {
            incoming: incoming[0].clone(),
            artifacts: vec![state],
        }]);

        assert!(
            context
                .text
                .contains("out/a.txt: 5 bytes, sha256 one, changed since the handoff")
        );
    }

    /// A Task that runs in its own worktree (ADR 0027).
    fn isolated(key: &str, outputs: &[&str]) -> TaskDraft {
        TaskDraft {
            requirements: vec![workspace::WORKSPACE_ISOLATION.to_owned()],
            ..drafted_with_outputs(key, &[], outputs)
        }
    }

    fn worktree(name: &str) -> Workspace {
        Workspace {
            path: std::path::PathBuf::from(format!("data/worktrees/{name}")),
            branch: format!("cortex/{name}"),
            base: "base-commit".to_owned(),
        }
    }

    fn staged() -> Integrated {
        Integrated {
            commit: "c0ffee".to_owned(),
            files: 2,
        }
    }

    #[test]
    fn the_workspace_of_a_running_attempt_is_recorded_once_and_its_outputs_are_sealed_there() {
        let sealer = Arc::new(ScriptedSealer::new().with_file("out/a.txt", 5, "abc"));
        let fixture = Fixture::sealing(sealer.clone());
        let objective = fixture.create(vec![isolated("a", &["out/a.txt"]), draft("b", &["a"])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");

        for name in ["a", "other"] {
            fixture
                .orchestrator
                .record_workspace(&execution, worktree(name), &cid())
                .unwrap();
        }
        fixture.complete(&execution, "done");
        fixture
            .orchestrator
            .record_workspace(&execution, worktree("late"), &cid())
            .unwrap();

        assert_eq!(
            fixture.attempts(&objective, 0)[0].workspace(),
            Some(&worktree("a")),
            "the first record stays, and an ended attempt takes none"
        );
        assert_eq!(
            sealer.roots(),
            [Some(worktree("a").path)],
            "the outputs are sealed in the worktree, not in the project folder"
        );
        let after = stored(&fixture, &objective);
        let incoming = after.incoming_handoffs(after.tasks()[1].task_id());
        assert_eq!(
            incoming[0].workspace,
            Some(worktree("a").path),
            "the dependent is told where the artifacts wait"
        );
        let context = render_context(&[crate::handoff::Checked {
            incoming: incoming[0].clone(),
            artifacts: vec![ArtifactState::Intact],
        }]);
        assert!(
            context.text.contains("not integrated into the project yet"),
            "{}",
            context.text
        );
    }

    #[test]
    fn a_workspace_failure_blocks_the_task_for_a_person_and_spares_its_dependents() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![isolated("a", &[]), draft("b", &["a"])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");

        let after = fixture
            .finish(
                &execution,
                AttemptEnd {
                    outcome: AttemptOutcome::Failed,
                    cause: Some(Cause::new("workspace.lost", "the worktree is gone")),
                    failure_class: Some(FailureClass::Fatal),
                    result: None,
                },
            )
            .unwrap();

        let task = &after.tasks()[0];
        assert_eq!(task.status(), TaskState::Blocked);
        assert_eq!(
            task.cause().map(|cause| cause.code.as_str()),
            Some("workspace.lost")
        );
        assert_eq!(
            after.tasks()[1].status(),
            TaskState::Created,
            "a dependent waits for the person, it does not fail"
        );
    }

    #[test]
    fn only_the_attempt_that_completed_an_isolated_task_is_integrated_and_only_once() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![isolated("a", &[]), draft("plain", &[])]);
        let (task, plain_task) = (fixture.task(&objective, 0), fixture.task(&objective, 1));
        let execution = fixture.start(&task, "agent-1");
        fixture
            .orchestrator
            .record_workspace(&execution, worktree("a"), &cid())
            .unwrap();
        let integrate = |task_id: &TaskId, execution_id: &ExecutionId| {
            fixture.orchestrator.record_integration(
                task_id,
                execution_id,
                staged(),
                &person(),
                Some("looks right".to_owned()),
                &cid(),
            )
        };

        let early = integrate(task.task_id(), &execution).unwrap_err();
        assert!(early.message().contains("RUNNING"), "{}", early.message());
        fixture.complete(&execution, "done");
        let plain = fixture.start(&plain_task, "agent-2");
        fixture.complete(&plain, "done");
        let in_place = integrate(plain_task.task_id(), &plain).unwrap_err();
        assert!(
            in_place.message().contains("project folder"),
            "{}",
            in_place.message()
        );
        let other = integrate(task.task_id(), &plain).unwrap_err();
        assert!(
            other.message().contains("another attempt"),
            "{}",
            other.message()
        );

        fixture.clock.advance(500);
        let after = integrate(task.task_id(), &execution).unwrap();

        assert_eq!(
            after.task(task.task_id()).unwrap().integration(),
            Some(&Integration {
                execution_id: execution.clone(),
                commit: "c0ffee".to_owned(),
                files: 2,
                approver: person(),
                integrated_at: fixture.clock.now(),
                note: Some("looks right".to_owned()),
            })
        );
        let again = integrate(task.task_id(), &execution).unwrap_err();
        assert_eq!(again.code(), "task.state_conflict");
        assert!(
            again.message().contains("integrated already"),
            "{}",
            again.message()
        );
        let published: Vec<Event> = fixture
            .bus
            .published()
            .into_iter()
            .filter(|event| event.event_type == event_types::TASK_INTEGRATED)
            .collect();
        assert_eq!(published.len(), 1, "one event, for the one integration");
        assert_eq!(published[0].payload["commit"], "c0ffee");
        assert_eq!(published[0].payload["files"], 2);
        assert!(
            published[0].payload.get("path").is_none(),
            "no path in a fact"
        );
    }

    /// An attempt the Supervisor ended, as the Application records it.
    fn supervised(breach: Breach) -> AttemptEnd {
        AttemptEnd {
            outcome: match breach {
                Breach::Deadline => AttemptOutcome::Failed,
                Breach::HeartbeatLost => AttemptOutcome::Crashed,
            },
            cause: Some(Cause::new(breach.cause_code(), "the supervisor ended it")),
            failure_class: Some(FailureClass::Retryable),
            result: None,
        }
    }

    #[test]
    fn the_jitter_shortens_the_backoff_of_every_retry_and_the_ceiling_is_unchanged() {
        for (permille, wait) in [(0, 5_000), (500, 3_750), (1_000, 2_500)] {
            let fixture = Fixture::new();
            let fixture = Fixture {
                orchestrator: fixture
                    .orchestrator
                    .with_jitter(Arc::new(FixedJitter::new(permille))),
                ..fixture
            };
            let objective = fixture.create(vec![draft("a", &[])]);
            let first = fixture.start(&fixture.task(&objective, 0), "agent-1");

            let after = fixture
                .finish(&first, failed(FailureClass::Retryable))
                .unwrap();

            assert_eq!(
                after.tasks()[0].not_before(),
                Some(Timestamp::from_unix_millis(1_000 + wait)),
                "jitter {permille}"
            );
            let event = fixture.bus.published().into_iter().last().unwrap();
            assert_eq!(
                event.payload["not_before"],
                Timestamp::from_unix_millis(1_000 + wait).to_rfc3339(),
                "the event says when the retry is due"
            );
        }
    }

    #[test]
    fn a_supervisor_failure_retries_within_the_ceiling_as_a_new_attempt_and_then_fails() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let first = fixture.start(&fixture.task(&objective, 0), "agent-1");

        let after = fixture
            .finish(&first, supervised(Breach::Deadline))
            .unwrap();

        let task = &after.tasks()[0];
        assert_eq!(task.status(), TaskState::Ready, "the ceiling allows one");
        assert_eq!(task.cause().unwrap().code, "supervisor.deadline_exceeded");
        assert_eq!(task.not_before(), Some(Timestamp::from_unix_millis(6_000)));
        let event = fixture.bus.published().into_iter().last().unwrap();
        assert_eq!(event.event_type, "task.ready");
        assert_eq!(event.payload["cause_code"], "supervisor.deadline_exceeded");
        assert_eq!(event.payload["execution_id"], first.as_str());
        assert_eq!(event.payload["attempt_outcome"], "FAILED");

        fixture.clock.set(6_000);
        let second = fixture.start(&fixture.task(&objective, 0), "agent-1");
        let after = fixture
            .finish(&second, supervised(Breach::HeartbeatLost))
            .unwrap();

        assert_eq!(after.tasks()[0].status(), TaskState::Failed);
        assert_eq!(
            after.tasks()[0].cause().unwrap().code,
            "task.retries_exhausted"
        );
        assert_eq!(
            after.tasks()[1].status(),
            TaskState::Failed,
            "the dependent"
        );
        assert_eq!(fixture.attempts(&objective, 0).len(), 2, "never a third");
        assert_ne!(first, second, "a retry is a new Execution");
        // The observation of either attempt again, late or at once, is nothing.
        for old in [&first, &second] {
            assert!(fixture.finish(old, supervised(Breach::Deadline)).is_none());
        }
        assert_eq!(fixture.attempts(&objective, 0).len(), 2);
    }

    #[test]
    fn a_supervisor_failure_blocks_a_task_that_writes_the_project_folder_and_retries_the_others() {
        let fixture = Fixture::new();
        let mut writes = draft("writes", &[]);
        writes.paths = vec!["src".to_owned()];
        let mut worktree_writes = isolated("isolated", &[]);
        worktree_writes.paths = vec!["docs".to_owned()];
        let mut crashes = draft("crashes", &[]);
        crashes.paths = vec!["lib".to_owned()];
        let objective = fixture.create(vec![
            writes,
            worktree_writes,
            draft("reads", &[]),
            draft("after", &["writes"]),
            crashes,
        ]);

        let blocked = {
            let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
            fixture
                .finish(&execution, supervised(Breach::Deadline))
                .unwrap()
        };

        let task = &blocked.tasks()[0];
        assert_eq!(task.status(), TaskState::Blocked, "a person decides");
        assert_eq!(task.cause().unwrap().code, "supervisor.deadline_exceeded");
        assert_eq!(task.not_before(), None, "no retry is scheduled");
        assert_eq!(
            blocked.tasks()[3].status(),
            TaskState::Created,
            "the dependent waits for the person, it does not fail"
        );
        let event = fixture.bus.published().into_iter().last().unwrap();
        assert_eq!(event.event_type, "task.blocked");
        assert_eq!(
            event.payload["reason"],
            "the supervisor ended an attempt that may have changed the project folder"
        );

        for index in [1, 2] {
            let execution = fixture.start(&fixture.task(&objective, index), "agent-1");
            let after = fixture
                .finish(&execution, supervised(Breach::HeartbeatLost))
                .unwrap();
            assert_eq!(
                after.tasks()[index].status(),
                TaskState::Ready,
                "task {index} is retried: a worktree holds what it did, or it writes nothing"
            );
        }
        let execution = fixture.start(&fixture.task(&objective, 4), "agent-1");
        let after = fixture
            .finish(&execution, failed(FailureClass::Retryable))
            .unwrap();
        assert_eq!(
            after.tasks()[4].status(),
            TaskState::Ready,
            "only a cause of the supervisor blocks: any other failure is retried as before"
        );
    }

    fn assigned_to(agent: &str, mut draft: TaskDraft) -> TaskDraft {
        draft.assigned_agent_id = Some(AgentId::from_string(agent));
        draft
    }

    fn agent(id: &str) -> Option<AgentId> {
        Some(AgentId::from_string(id))
    }

    impl Fixture {
        fn pause(&self, objective: &Objective, policy: PausePolicy) -> Cancellation {
            self.orchestrator
                .pause_objective(objective.objective_id(), policy, None, &person(), &cid())
                .unwrap()
        }

        fn resume(&self, objective: &Objective) -> Objective {
            self.orchestrator
                .resume_objective(objective.objective_id(), None, &person(), &cid())
                .unwrap()
        }

        fn start_id(&self) -> ExecutionId {
            ExecutionId::generate(&self.executions)
        }
    }

    #[test]
    fn a_paused_objective_starts_nothing_and_every_task_keeps_its_own_state() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"]), draft("c", &[])]);
        let running = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.bus.clear();

        let paused = fixture
            .orchestrator
            .pause_objective(
                objective.objective_id(),
                PausePolicy::Drain,
                Some("lunch".to_owned()),
                &person(),
                &cid(),
            )
            .unwrap();

        assert!(paused.interrupted.is_empty(), "a drain interrupts nothing");
        assert_eq!(paused.objective.status(), ObjectiveStatus::Paused);
        let states: Vec<_> = paused.objective.tasks().iter().map(Task::status).collect();
        assert_eq!(
            states,
            [TaskState::Running, TaskState::Created, TaskState::Ready]
        );
        assert_eq!(fixture.types(), ["objective.paused"]);
        let event = &fixture.bus.published()[0];
        assert_eq!(
            event.payload["objective_id"],
            objective.objective_id().as_str()
        );
        assert_eq!(event.payload["generation"], 1);
        assert_eq!(event.payload["policy"], "drain");
        assert_eq!(event.payload["decided_by"]["caller"], "user");
        assert!(
            !event.payload.to_string().contains("lunch"),
            "the person's words stay in the objective, never in an event"
        );
        assert_eq!(paused.objective.flow().reason(), Some("lunch"));

        // `c` is READY and due, and nothing starts it, whoever decided to.
        let c = fixture.task(&objective, 2);
        let refused = fixture
            .orchestrator
            .start_attempt(c.task_id(), start(&fixture.start_id(), "agent-2"), &cid())
            .unwrap();
        assert_eq!(refused, None);
        assert_eq!(fixture.task(&objective, 2), c, "nothing changed");
        assert!(fixture.attempts(&objective, 2).is_empty());

        // The attempt that ran goes on to its end, and what it releases waits.
        let after = fixture.complete(&running, "done").unwrap();
        let states: Vec<_> = after.tasks().iter().map(Task::status).collect();
        assert_eq!(
            states,
            [TaskState::Completed, TaskState::Ready, TaskState::Ready]
        );
        assert_eq!(after.status(), ObjectiveStatus::Paused);
        let b = fixture.task(&objective, 1);
        let refused = fixture
            .orchestrator
            .start_attempt(b.task_id(), start(&fixture.start_id(), "agent-1"), &cid())
            .unwrap();
        assert_eq!(refused, None);

        let resumed = fixture.resume(&objective);
        assert_eq!(resumed.status(), ObjectiveStatus::Running);
        assert_eq!(resumed.flow().generation(), 2);
        assert_eq!(fixture.types().last().unwrap(), "objective.resumed");
        fixture.start(&b, "agent-1");
    }

    #[test]
    fn pausing_twice_is_one_decision_and_interrupting_tightens_a_drain_pause_once() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let a = fixture.task(&objective, 0);
        let execution = fixture.start(&a, "agent-1");

        assert!(
            fixture
                .pause(&objective, PausePolicy::Drain)
                .interrupted
                .is_empty()
        );
        fixture.bus.clear();
        assert!(
            fixture
                .pause(&objective, PausePolicy::Drain)
                .interrupted
                .is_empty()
        );
        assert!(
            fixture.bus.published().is_empty(),
            "a repeat is not a decision"
        );

        let tightened = fixture.pause(&objective, PausePolicy::Interrupt);

        assert_eq!(
            tightened.interrupted,
            [InterruptedAttempt {
                task_id: a.task_id().clone(),
                execution_id: execution.clone(),
                agent_id: AgentId::from_string("agent-1"),
            }]
        );
        let flow = tightened.objective.flow();
        assert_eq!(
            (flow.generation(), flow.policy()),
            (2, Some(PausePolicy::Interrupt))
        );
        let task = &tightened.objective.tasks()[0];
        assert_eq!(task.status(), TaskState::Ready);
        assert_eq!(task.cause().unwrap().code, PAUSED_CAUSE);
        assert_eq!(task.not_before(), None, "no backoff: it did not fail");
        assert_eq!(
            tightened.objective.failures(task.task_id()),
            0,
            "an interruption spends no retry"
        );
        assert_eq!(
            attempts(&tightened.objective, 0)[0].outcome(),
            Some(AttemptOutcome::Cancelled)
        );
        assert_eq!(fixture.types(), ["objective.paused", "task.ready"]);

        fixture.bus.clear();
        assert!(
            fixture
                .pause(&objective, PausePolicy::Interrupt)
                .interrupted
                .is_empty()
        );
        assert!(fixture.bus.published().is_empty());
        assert_eq!(
            fixture.finish(&execution, completed("late")),
            None,
            "the turn that ends after the interruption is nobody's result"
        );
    }

    #[test]
    fn an_interrupted_task_runs_again_after_the_resume_as_the_next_attempt() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let first = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.pause(&objective, PausePolicy::Interrupt);

        let refused = fixture
            .orchestrator
            .start_attempt(
                fixture.task(&objective, 0).task_id(),
                start(&fixture.start_id(), "agent-2"),
                &cid(),
            )
            .unwrap();
        assert_eq!(refused, None, "paused, it waits");

        fixture.resume(&objective);
        let second = fixture.start(&fixture.task(&objective, 0), "agent-2");

        let attempts = fixture.attempts(&objective, 0);
        assert_eq!(attempts.len(), 2);
        assert_eq!(attempts[1].execution_id(), &second);
        assert_eq!(attempts[1].attempt_number(), 2);
        assert_eq!(attempts[1].parent_execution_id(), Some(&first));
    }

    #[test]
    fn a_pause_that_interrupts_leaves_a_verification_to_end_by_itself() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &[])]);
        let turn = fixture.start(&fixture.task(&objective, 0), "agent-1");
        let verifying = fixture.start(&fixture.task(&objective, 1), "agent-2");
        fixture.verify(&verifying, "candidate");

        let paused = fixture.pause(&objective, PausePolicy::Interrupt);

        let interrupted: Vec<_> = paused.interrupted.iter().map(|a| &a.execution_id).collect();
        assert_eq!(interrupted, [&turn], "a verification is not a turn");
        assert_eq!(paused.objective.tasks()[1].status(), TaskState::Running);
        let after = fixture
            .orchestrator
            .finish_verification(&verifying, passed(), &cid())
            .unwrap()
            .unwrap();
        assert_eq!(
            after.tasks()[1].status(),
            TaskState::Completed,
            "its verdict is evidence, and nothing starts from it"
        );
    }

    #[test]
    fn nothing_left_cannot_be_paused_and_resuming_one_that_runs_is_a_repeat() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        fixture.bus.clear();
        let resumed = fixture.resume(&objective);
        assert!(resumed.flow().is_default());
        assert!(fixture.bus.published().is_empty());

        fixture
            .orchestrator
            .cancel_objective(objective.objective_id(), "stop", None, &cid())
            .unwrap();
        let error = fixture
            .orchestrator
            .pause_objective(
                objective.objective_id(),
                PausePolicy::Drain,
                None,
                &person(),
                &cid(),
            )
            .unwrap_err();
        assert_eq!(error.code(), "objective.state_conflict");
        assert_eq!(error.category(), ErrorCategory::User);
        let missing = fixture
            .orchestrator
            .pause_objective(
                &ObjectiveId::from_string("nope"),
                PausePolicy::Drain,
                None,
                &person(),
                &cid(),
            )
            .unwrap_err();
        assert_eq!(missing.code(), "objective.not_found");
    }

    #[test]
    fn what_ended_while_the_objective_was_paused_stays_ended_after_the_resume() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.pause(&objective, PausePolicy::Drain);

        let ended = fixture
            .finish(&execution, failed(FailureClass::Fatal))
            .unwrap();
        assert_eq!(
            ended.status(),
            ObjectiveStatus::Failed,
            "the end beats the pause"
        );

        let resumed = fixture.resume(&objective);
        let states: Vec<_> = resumed.tasks().iter().map(Task::status).collect();
        assert_eq!(states, [TaskState::Failed, TaskState::Failed]);
        assert_eq!(
            resumed.tasks()[1].cause().unwrap().code,
            "task.dependency_failed"
        );
        assert_eq!(resumed.status(), ObjectiveStatus::Failed);
    }

    #[test]
    fn cancelling_an_objective_is_one_more_generation_that_ends_the_pause_and_names_what_it_interrupted()
     {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &["a"])]);
        let execution = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.pause(&objective, PausePolicy::Drain);
        fixture.bus.clear();

        let cancelled = fixture
            .orchestrator
            .cancel_objective(
                objective.objective_id(),
                "stop it all",
                Some(&person()),
                &cid(),
            )
            .unwrap();

        assert_eq!(cancelled.objective.status(), ObjectiveStatus::Cancelled);
        assert!(!cancelled.objective.flow().is_paused());
        assert_eq!(cancelled.objective.flow().generation(), 2);
        assert_eq!(cancelled.interrupted.len(), 1);
        let published = fixture.bus.published();
        assert_eq!(published[0].event_type, "objective.cancelled");
        assert_eq!(published[0].payload["generation"], 2);
        assert_eq!(
            published[0].payload["interrupted"],
            json!([execution.as_str()])
        );
        assert_eq!(fixture.types()[1..], ["task.cancelled", "task.cancelled"]);

        fixture.bus.clear();
        let again = fixture
            .orchestrator
            .cancel_objective(objective.objective_id(), "again", Some(&person()), &cid())
            .unwrap();
        assert!(again.interrupted.is_empty());
        assert_eq!(
            again.objective.flow().generation(),
            2,
            "a repeat is not a decision"
        );
        assert!(fixture.bus.published().is_empty());
    }

    #[test]
    fn a_waiting_task_moves_recording_from_to_and_why_and_a_repeat_changes_nothing() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![assigned_to("agent-1", draft("a", &[]))]);
        let a = fixture.task(&objective, 0);
        fixture.bus.clear();
        let reassign = |to: Option<AgentId>, reason: Option<&str>| {
            fixture
                .orchestrator
                .reassign_task(
                    a.task_id(),
                    to,
                    None,
                    reason.map(str::to_owned),
                    &person(),
                    &cid(),
                )
                .unwrap()
        };

        let moved = reassign(agent("agent-2"), Some("agent-1 is slow"));

        let task = &moved.tasks()[0];
        assert_eq!(task.assigned_agent_id(), agent("agent-2").as_ref());
        assert_eq!(task.status(), TaskState::Ready);
        assert_eq!(
            task.updated_at(),
            a.updated_at(),
            "moving it is not making it ready: its place in the queue is the same"
        );
        let record = &task.reassignments()[0];
        assert_eq!(record.from, agent("agent-1"));
        assert_eq!(record.to, agent("agent-2"));
        assert_eq!(record.reason.as_deref(), Some("agent-1 is slow"));
        assert_eq!(record.execution_id, None);
        assert_eq!(record.decided_by, person());
        assert_eq!(fixture.types(), ["task.reassigned"]);
        let event = &fixture.bus.published()[0];
        assert_eq!(event.payload["from"], "agent-1");
        assert_eq!(event.payload["to"], "agent-2");
        assert!(event.payload["execution_id"].is_null());
        assert!(!event.payload.to_string().contains("slow"));

        fixture.bus.clear();
        let repeat = reassign(agent("agent-2"), Some("again"));
        assert_eq!(repeat.tasks()[0].reassignments().len(), 1);
        assert!(fixture.bus.published().is_empty());

        let open = reassign(None, None);
        let records = open.tasks()[0].reassignments();
        assert_eq!(open.tasks()[0].assigned_agent_id(), None);
        assert_eq!(
            (records.len(), &records[1].from, &records[1].to),
            (2, &agent("agent-2"), &None)
        );
    }

    #[test]
    fn only_a_task_that_waits_can_move_and_the_move_names_the_attempt_the_person_saw() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[])]);
        let a = fixture.task(&objective, 0);
        let first = fixture.start(&a, "agent-1");
        let reassign = |seen: Option<&ExecutionId>| {
            fixture.orchestrator.reassign_task(
                a.task_id(),
                agent("agent-2"),
                seen,
                None,
                &person(),
                &cid(),
            )
        };

        let running = reassign(None).unwrap_err();
        assert_eq!(running.code(), "task.state_conflict");
        assert!(fixture.task(&objective, 0).reassignments().is_empty());

        fixture.finish(&first, stopped());
        let second = fixture.start(&fixture.task(&objective, 0), "agent-1");
        fixture.finish(&second, stopped());

        // The person saw the first attempt; the task has moved on to the second.
        assert_eq!(
            reassign(Some(&first)).unwrap_err().code(),
            "task.state_conflict"
        );
        let moved = reassign(Some(&second)).unwrap();
        assert_eq!(
            moved.tasks()[0].reassignments()[0].execution_id.as_ref(),
            Some(&second)
        );

        // Asking again for that attempt is a repeat, even once another began.
        fixture.start(&fixture.task(&objective, 0), "agent-2");
        let repeat = reassign(Some(&second)).unwrap();
        assert_eq!(repeat.tasks()[0].reassignments().len(), 1);
    }

    #[test]
    fn a_blocked_task_moves_and_stays_blocked_and_an_ended_one_cannot_move() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &[])]);
        let attempt = fixture.start(&fixture.task(&objective, 0), "agent-1");
        // A turn that ends without evidence blocks the task (ADR 0020).
        let blocked = fixture.finish(&attempt, completed("done")).unwrap();
        assert_eq!(blocked.tasks()[0].status(), TaskState::Blocked);

        let moved = fixture
            .orchestrator
            .reassign_task(
                blocked.tasks()[0].task_id(),
                agent("agent-2"),
                Some(&attempt),
                None,
                &person(),
                &cid(),
            )
            .unwrap();
        assert_eq!(moved.tasks()[0].status(), TaskState::Blocked);
        assert_eq!(moved.tasks()[0].cause(), blocked.tasks()[0].cause());

        let b = fixture.task(&objective, 1);
        fixture
            .orchestrator
            .cancel_task(b.task_id(), "no", None, &cid())
            .unwrap();
        let error = fixture
            .orchestrator
            .reassign_task(b.task_id(), agent("agent-2"), None, None, &person(), &cid())
            .unwrap_err();
        assert_eq!(error.code(), "task.state_conflict");
    }

    #[test]
    fn a_write_that_fails_leaves_a_pause_a_resume_and_a_move_undone_and_silent() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![
            draft("a", &[]),
            assigned_to("agent-1", draft("b", &[])),
        ]);
        let (a, b) = (fixture.task(&objective, 0), fixture.task(&objective, 1));
        let execution = fixture.start(&a, "agent-1");
        let id = objective.objective_id();
        fixture.bus.clear();
        fixture.repository.fail_writes(true);

        let pause = fixture.orchestrator.pause_objective(
            id,
            PausePolicy::Interrupt,
            None,
            &person(),
            &cid(),
        );
        assert_eq!(pause.unwrap_err().code(), "storage.write_failed");
        fixture.repository.fail_writes(false);
        let stored = fixture.orchestrator.get(id, &cid()).unwrap();
        assert!(stored.flow().is_default(), "no pause, no generation");
        assert_eq!(stored.tasks()[0].status(), TaskState::Running);
        assert!(stored.running_execution(a.task_id()).is_some());
        assert!(fixture.bus.published().is_empty());

        // A pause that was written, then a resume and a move that are not.
        fixture.pause(&objective, PausePolicy::Drain);
        fixture.bus.clear();
        fixture.repository.fail_writes(true);
        let resume = fixture
            .orchestrator
            .resume_objective(id, None, &person(), &cid());
        let reassign = fixture.orchestrator.reassign_task(
            b.task_id(),
            agent("agent-2"),
            None,
            None,
            &person(),
            &cid(),
        );
        assert_eq!(resume.unwrap_err().code(), "storage.write_failed");
        assert_eq!(reassign.unwrap_err().code(), "storage.write_failed");
        fixture.repository.fail_writes(false);
        let stored = fixture.orchestrator.get(id, &cid()).unwrap();
        assert!(stored.flow().is_paused());
        assert_eq!(stored.flow().generation(), 1);
        assert_eq!(
            stored.tasks()[1].assigned_agent_id(),
            agent("agent-1").as_ref()
        );
        assert!(stored.tasks()[1].reassignments().is_empty());
        assert!(fixture.bus.published().is_empty());
        assert!(
            fixture
                .finish(&execution, completed("still running"))
                .is_some()
        );
    }

    #[test]
    fn the_status_of_an_objective_follows_its_tasks_and_its_pause_in_a_fixed_order() {
        use TaskState::{Blocked, Cancelled, Completed, Created, Failed, Ready, Running};
        // The shortest valid path from `CREATED` to each state.
        fn walk(task: &mut Task, state: TaskState) {
            let path: &[TaskState] = match state {
                Created => &[],
                Ready => &[Ready],
                Running => &[Ready, Running],
                Blocked => &[Ready, Running, Blocked],
                Completed => &[Ready, Running, Completed],
                Failed => &[Failed],
                Cancelled => &[Cancelled],
            };
            for next in path {
                task.move_to(*next, None, Timestamp::from_unix_millis(0))
                    .unwrap();
            }
        }
        let fixture = Fixture::new();
        // The three tasks under test depend on a root, so they start `CREATED`.
        let base = fixture.create(vec![
            draft("root", &[]),
            draft("a", &["root"]),
            draft("b", &["root"]),
            draft("c", &["root"]),
        ]);
        let all = [
            Created, Ready, Running, Blocked, Completed, Failed, Cancelled,
        ];
        for a in all {
            for b in all {
                for c in all {
                    for paused in [false, true] {
                        let states = [a, b, c];
                        let mut objective = base.clone();
                        let (root, tested) = objective.tasks_mut().split_at_mut(1);
                        for next in [Running, Completed] {
                            root[0]
                                .move_to(next, None, Timestamp::from_unix_millis(0))
                                .unwrap();
                        }
                        for (task, state) in tested.iter_mut().zip(states) {
                            walk(task, state);
                        }
                        if paused {
                            objective
                                .flow_mut()
                                .pause(
                                    PausePolicy::Drain,
                                    None,
                                    &person(),
                                    Timestamp::from_unix_millis(0),
                                )
                                .unwrap();
                        }
                        let status = objective.status();
                        let label = format!("{states:?} paused={paused}");
                        let open = states.iter().any(|state| !state.is_terminal());
                        assert_eq!(
                            status == ObjectiveStatus::Completed,
                            states.iter().all(|state| *state == Completed),
                            "success only when every task completed: {label}"
                        );
                        if open {
                            assert!(
                                matches!(
                                    status,
                                    ObjectiveStatus::Running
                                        | ObjectiveStatus::Paused
                                        | ObjectiveStatus::Blocked
                                ),
                                "{label}"
                            );
                            assert_eq!(status == ObjectiveStatus::Paused, paused, "{label}");
                        } else {
                            assert_eq!(
                                status == ObjectiveStatus::Failed,
                                states.contains(&Failed),
                                "{label}"
                            );
                            assert_eq!(
                                status == ObjectiveStatus::Cancelled,
                                !states.contains(&Failed) && states.contains(&Cancelled),
                                "{label}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn an_objective_completes_only_when_every_task_has_evidence_however_it_completed() {
        let fixture = Fixture::new();
        let objective = fixture.create(vec![draft("a", &[]), draft("b", &[])]);
        let a = fixture.start(&fixture.task(&objective, 0), "agent-1");
        let b = fixture.start(&fixture.task(&objective, 1), "agent-2");

        // `b`'s turn ends without evidence: the task waits for a person.
        let blocked = fixture.finish(&b, completed("b done")).unwrap();
        assert_eq!(blocked.tasks()[1].status(), TaskState::Blocked);
        // `a` passes its verification, and the objective is still not done.
        let after_a = fixture.complete(&a, "a done").unwrap();
        assert_eq!(after_a.tasks()[0].status(), TaskState::Completed);
        assert_eq!(after_a.status(), ObjectiveStatus::Blocked);

        let approved = fixture
            .orchestrator
            .approve_task(
                blocked.tasks()[1].task_id(),
                Some(&b),
                &person(),
                None,
                &cid(),
            )
            .unwrap();

        assert_eq!(approved.status(), ObjectiveStatus::Completed);
        let kinds: Vec<_> = approved
            .tasks()
            .iter()
            .map(|task| {
                task.result()
                    .and_then(|result| result.evidence.as_ref())
                    .map(Evidence::kind)
            })
            .collect();
        assert_eq!(kinds, [Some("verification"), Some("human_approval")]);
    }
}
