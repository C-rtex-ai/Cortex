//! Orchestrator: the only owner of the Task Lifecycle (Plan §5.6, §9.3,
//! §16.7; TODO 8.2, 8.5, 8.7). It decides, deterministically and without an
//! LLM, which Task becomes `READY`, what happens when an attempt ends (the
//! retry policy), how a failure or a cancellation propagates to the
//! dependents, and which `READY` Task goes to which `READY` Agent (the trivial
//! rule of V1.5, until the Router of S12). It never starts, instructs or stops
//! anything: the Application layer does that through the Agent Manager, the
//! Session registry and the runtime adapters, and reports back the facts.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};

use crate::error::{CortexError, ErrorCategory};
use crate::event::{Event, Outbox, event_types};
use crate::execution::Execution;
use crate::ids::{
    AgentId, CorrelationId, EventId, ExecutionId, ObjectiveId, ProcessId, RuntimeId, TaskId,
};
use crate::lifecycle::AgentState;
use crate::ports::{ClockPort, EventBusPort, IdPort, ObjectiveRepository};
use crate::routing::{
    self, ExclusionCode, Route, RouteChoice, RouteRequest, RoutingDecision, RoutingMode,
    RoutingPolicy,
};
use crate::task::{
    AttemptEnd, AttemptOutcome, AttemptStart, Cause, FailureClass, Objective, ObjectiveDraft,
    REQUIRED_CAPABILITY, ResultText, Task, TaskResult, TaskState,
};
use crate::time::Timestamp;
use crate::verification::{
    Approver, DecisionKind, Evidence, HumanDecision, OutputTail, SpecSnapshot, VerificationOutcome,
    VerificationRecord, VerificationStatus,
};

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

/// The outcome of a cancellation.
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
            mutation: Mutex::new(()),
            outbox: Outbox::default(),
        }
    }

    /// Validates and stores the Objective, then moves every Task without
    /// dependencies to `READY`. Publishes `task.created` for each Task, then
    /// `task.ready`.
    pub fn create(
        &self,
        draft: ObjectiveDraft,
        correlation_id: &CorrelationId,
    ) -> Result<Objective, CortexError> {
        let now = self.clock.now();
        let mut objective = Objective::plan(draft, self.ids.as_ref(), now, correlation_id)?;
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

    /// `READY → RUNNING` with a new Execution, if the Task is still `READY`
    /// and past its backoff. `Ok(None)` means it no longer is (cancelled, or
    /// another dispatch took it): nothing changed. An `execution_id` already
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
            let mut objective = objectives
                .into_iter()
                .find(|objective| objective.task(task_id).is_some())
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            let task = objective
                .task_mut(task_id)
                .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
            if !task.is_due(now) {
                return Ok(None);
            }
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
                now,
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
                now,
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
                now,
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
                execution_id,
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
                Cause::new("task.cancelled", reason),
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
    /// [`Self::cancel_task`]. Idempotent: an Objective with nothing left to
    /// cancel is returned as it is.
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
                    Cause::new("task.cancelled", reason),
                    approver,
                    now,
                    &mut changes,
                    &mut interrupted,
                    correlation_id,
                )?;
            }
            if !changes.is_empty() {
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
/// `FAILED` blocks the Task instead when a verification caused it or a
/// person asked for the attempt: a person can still decide.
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
    let (next, cause, reason) = retry_decision(task, failures, end);
    if next != TaskState::Failed {
        return (next, cause, reason);
    }
    let by_verification = end
        .cause
        .as_ref()
        .is_some_and(|cause| cause.code.starts_with(VERIFICATION_CAUSE_PREFIX));
    if by_verification {
        (
            TaskState::Blocked,
            end.cause.clone().or(cause),
            "the verification did not pass and is not retried",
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
            if retryable && !task.retry_policy().retry_on.covers(end.outcome) {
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
    now: Timestamp,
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
    if next == TaskState::Ready && end.outcome != AttemptOutcome::Cancelled {
        let delay = task.retry_policy().delay_after(failures);
        task.set_not_before(Some(Timestamp::from_unix_millis(
            now.as_unix_millis()
                .saturating_add(i64::try_from(delay).unwrap_or(i64::MAX)),
        )));
    }
    let mut change = Change::moved(task, from, reason);
    change.payload["execution_id"] = json!(execution_id.as_str());
    change.payload["attempt_number"] = json!(attempt_number);
    change.payload["attempt_outcome"] = json!(end.outcome.as_str());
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

/// What the dispatch rule knows about an Agent. The Application layer reads it
/// from the Agent Manager, the Session registry and the runtime registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub agent_id: AgentId,
    pub project_id: crate::ids::ProjectId,
    pub runtime_id: RuntimeId,
    pub state: AgentState,
    /// The Agent runs in structured mode: a terminal Agent takes no input
    /// from Cortex and reports no turn.
    pub structured: bool,
    /// What its runtime declares.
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
    /// Whether the Agent could ever run `task`: same project, structured, and
    /// a runtime that reports the end of a turn and declares every
    /// requirement of the Task.
    pub fn eligible_for(&self, task: &Task) -> bool {
        self.project_id == *task.project_id()
            && self.structured
            && self.missing_capabilities(task).is_empty()
    }

    /// What `task` needs that its runtime does not declare: `turn_completion`
    /// and the Task's requirements.
    pub fn missing_capabilities(&self, task: &Task) -> Vec<String> {
        std::iter::once(REQUIRED_CAPABILITY)
            .chain(task.requirements().iter().map(String::as_str))
            .filter(|required| !self.capabilities.contains(required))
            .map(str::to_owned)
            .collect()
    }

    /// Whether it can take an attempt now.
    pub fn available(&self) -> bool {
        self.state == AgentState::Ready && self.idle
    }
}

/// One decision of the dispatch rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    pub task_id: TaskId,
    pub agent_id: AgentId,
    /// The Router's decision that chose `agent_id`.
    pub route: Route,
}

/// The dispatch rule of V1.5 (TODO 8.5): the `READY` Tasks past their
/// backoff, highest priority first, then oldest, then by id; the Router
/// (TODO S12) chooses the Agent of each, one Task per Agent, while fewer
/// than `max_parallel` Tasks run. FIFO within a priority; no spawn: a Task
/// the Router finds no Agent for waits.
///
/// `policy` is the routing policy of a Task, resolved from the behaviors of
/// its project (mode, rules, fallbacks and the preferred runtime of TODO
/// 11.3, which never excludes anyone).
pub fn plan_dispatch(
    objectives: &[Objective],
    candidates: &[Candidate],
    max_parallel: usize,
    now: Timestamp,
    policy: impl Fn(&Task) -> RoutingPolicy,
) -> Vec<Assignment> {
    let mut running = running_tasks(objectives);
    let mut due: Vec<(&Objective, &Task)> = objectives
        .iter()
        .flat_map(|objective| objective.tasks().iter().map(move |task| (objective, task)))
        .filter(|(_, task)| task.is_due(now))
        .collect();
    due.sort_by(|(_, a), (_, b)| {
        b.priority()
            .rank()
            .cmp(&a.priority().rank())
            .then(a.created_at().cmp(&b.created_at()))
            .then(a.task_id().as_str().cmp(b.task_id().as_str()))
    });
    let mut taken: HashSet<AgentId> = HashSet::new();
    let mut assignments = Vec::new();
    for (objective, task) in due {
        if running >= max_parallel {
            break;
        }
        let policy = policy(task);
        let route = routing::decide(&RouteRequest {
            task,
            executions: &objective.executions_of(task.task_id()),
            candidates,
            policy: &policy,
            taken: &taken,
        });
        if let Some(selected) = &route.selected {
            taken.insert(selected.agent_id.clone());
            running += 1;
            assignments.push(Assignment {
                task_id: task.task_id().clone(),
                agent_id: selected.agent_id.clone(),
                route,
            });
        }
    }
    assignments
}

/// The Tasks `RUNNING` now, in every Objective.
pub fn running_tasks(objectives: &[Objective]) -> usize {
    objectives
        .iter()
        .flat_map(|objective| objective.tasks())
        .filter(|task| task.status() == TaskState::Running)
        .count()
}

/// Why a `CREATED` or `READY` Task does not run (TODO 8.5: the reason is
/// visible). Computed when read, from the same facts as the dispatch rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitReason {
    /// Some dependency is not `COMPLETED` yet.
    Dependencies { pending: usize },
    /// A failed attempt is followed by a pause.
    Backoff { until: Timestamp },
    /// `max_parallel_tasks` Tasks run already.
    ParallelLimit { limit: usize },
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
            Self::Dependencies { .. } => "waiting.dependencies",
            Self::Backoff { .. } => "waiting.retry_backoff",
            Self::ParallelLimit { .. } => "waiting.parallel_limit",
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
            Self::Dependencies { pending } => {
                format!("Waiting for {pending} task(s) it depends on to complete")
            }
            Self::Backoff { until } => {
                format!("Waiting to retry after a failure, until {}", until.to_rfc3339())
            }
            Self::ParallelLimit { limit } => {
                format!("{limit} task(s) already run, the most at once (orchestrator.max_parallel_tasks)")
            }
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
            Self::NoEligibleAgent => "No agent of the project can run it: create a structured agent whose runtime reports the end of a turn".to_owned(),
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

/// Why `task` (of `objective`) waits; `None` when it is not waiting
/// (running, ended, or about to be dispatched). A `BLOCKED` Task waits for a
/// person. The Agent part is the
/// Router's own decision for it, so the reason always agrees with the
/// dispatch.
pub fn wait_reason(
    objective: &Objective,
    task: &Task,
    candidates: &[Candidate],
    policy: &RoutingPolicy,
    running: usize,
    max_parallel: usize,
    now: Timestamp,
) -> Option<WaitReason> {
    match task.status() {
        TaskState::Created => {
            let pending = task
                .dependencies()
                .iter()
                .filter(|dependency| {
                    objective
                        .task(dependency)
                        .is_none_or(|d| d.status() != TaskState::Completed)
                })
                .count();
            return Some(WaitReason::Dependencies { pending });
        }
        TaskState::Ready => {}
        TaskState::Blocked => {
            return Some(WaitReason::Blocked {
                cause: task
                    .cause()
                    .cloned()
                    .unwrap_or_else(|| Cause::new("task.blocked", "The task is blocked")),
            });
        }
        _ => return None,
    }
    if let Some(until) = task.not_before().filter(|until| *until > now) {
        return Some(WaitReason::Backoff { until });
    }
    let route = routing::decide(&RouteRequest {
        task,
        executions: &objective.executions_of(task.task_id()),
        candidates,
        policy,
        taken: &HashSet::new(),
    });
    if route.selected.is_none() {
        return Some(not_routed(task, candidates, &route));
    }
    (running >= max_parallel).then_some(WaitReason::ParallelLimit {
        limit: max_parallel,
    })
}

/// The wait reason of a Task the Router found no Agent for.
fn not_routed(task: &Task, candidates: &[Candidate], route: &Route) -> WaitReason {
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{ProjectId, RuntimeId, SessionId};
    use crate::task::{ObjectiveStatus, RetryPolicy, TaskDraft, TaskPriority, TaskType};
    use crate::testing::{
        FakeClock, InMemoryObjectiveRepository, RecordingEventBus, SequentialIds,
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
            let repository = Arc::new(InMemoryObjectiveRepository::new());
            let bus = Arc::new(RecordingEventBus::new());
            let clock = Arc::new(FakeClock::new(1_000));
            Self {
                orchestrator: Orchestrator::new(
                    repository.clone(),
                    bus.clone(),
                    clock.clone(),
                    Arc::new(SequentialIds::new("id")),
                ),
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
            &cid(),
        );

        assert_eq!(started.unwrap_err().code(), "storage.write_failed");
        assert_eq!(created.unwrap_err().code(), "storage.write_failed");
        fixture.repository.fail_writes(false);
        assert_eq!(fixture.task(&objective, 0), task);
        assert_eq!(fixture.orchestrator.list(&cid()).unwrap().len(), 1);
        assert!(fixture.bus.published().is_empty());
    }

    fn candidate(agent: &str, state: AgentState, idle: bool) -> Candidate {
        Candidate {
            agent_id: AgentId::from_string(agent),
            project_id: ProjectId::from_string("project-1"),
            runtime_id: RuntimeId::try_from("claude-code".to_owned()).unwrap(),
            state,
            structured: true,
            capabilities: vec!["interrupt", "turn_completion"],
            idle,
            runtime_registered: true,
            runtime_unavailable: None,
        }
    }

    #[test]
    fn the_dispatch_rule_orders_by_priority_then_age_and_respects_the_parallel_limit() {
        let fixture = Fixture::new();
        let mut low = draft("low", &[]);
        low.priority = TaskPriority::Low;
        let mut high = draft("high", &[]);
        high.priority = TaskPriority::High;
        let first = fixture.create(vec![low, draft("normal", &[])]);
        fixture.clock.advance(10);
        let second = fixture.create(vec![high]);
        let objectives = fixture.orchestrator.list(&cid()).unwrap();
        let agents = [
            candidate("a1", AgentState::Ready, true),
            candidate("a2", AgentState::Ready, true),
            candidate("a3", AgentState::Ready, true),
        ];

        let plan = plan_dispatch(&objectives, &agents, 2, fixture.clock.now(), |_| {
            RoutingPolicy::default()
        });

        let planned: Vec<(TaskId, AgentId)> = plan
            .iter()
            .map(|assignment| (assignment.task_id.clone(), assignment.agent_id.clone()))
            .collect();
        assert_eq!(
            planned,
            [
                (
                    second.tasks()[0].task_id().clone(),
                    AgentId::from_string("a1")
                ),
                (
                    first.tasks()[1].task_id().clone(),
                    AgentId::from_string("a2")
                ),
            ]
        );
        assert_eq!(
            plan[0]
                .route
                .selected
                .as_ref()
                .map(|choice| choice.agent_id.as_str()),
            Some("a1"),
            "the assignment carries the Router's decision"
        );
        let low = &first.tasks()[0];
        assert_eq!(
            wait_reason(
                &first,
                low,
                &agents,
                &RoutingPolicy::default(),
                2,
                2,
                fixture.clock.now()
            ),
            Some(WaitReason::ParallelLimit { limit: 2 })
        );
    }

    #[test]
    fn an_assigned_task_waits_for_its_agent_and_the_reason_says_why() {
        let fixture = Fixture::new();
        let mut assigned = draft("a", &[]);
        assigned.assigned_agent_id = Some(AgentId::from_string("a2"));
        let objective = fixture.create(vec![assigned, draft("b", &["a"])]);
        let objectives = fixture.orchestrator.list(&cid()).unwrap();
        let task = &objective.tasks()[0];
        let now = fixture.clock.now();

        let busy = [
            candidate("a1", AgentState::Ready, true),
            candidate("a2", AgentState::Busy, false),
        ];
        assert!(plan_dispatch(&objectives, &busy, 4, now, |_| RoutingPolicy::default()).is_empty());
        assert_eq!(
            wait_reason(
                &objective,
                task,
                &busy,
                &RoutingPolicy::default(),
                1,
                4,
                now
            ),
            Some(WaitReason::AgentUnavailable {
                agent_id: AgentId::from_string("a2"),
                state: AgentState::Busy,
            })
        );
        assert_eq!(
            wait_reason(
                &objective,
                &objective.tasks()[1],
                &busy,
                &RoutingPolicy::default(),
                1,
                4,
                now
            ),
            Some(WaitReason::Dependencies { pending: 1 })
        );
        assert_eq!(
            wait_reason(
                &objective,
                task,
                &busy[..1],
                &RoutingPolicy::default(),
                0,
                4,
                now
            ),
            Some(WaitReason::AssignedAgentMissing {
                agent_id: AgentId::from_string("a2"),
            })
        );

        let free = [candidate("a2", AgentState::Ready, true)];
        assert_eq!(
            plan_dispatch(&objectives, &free, 4, now, |_| RoutingPolicy::default()).len(),
            1
        );
        assert_eq!(
            wait_reason(
                &objective,
                task,
                &free,
                &RoutingPolicy::default(),
                0,
                4,
                now
            ),
            None
        );
    }

    #[test]
    fn only_structured_agents_of_the_project_with_turn_completion_and_the_requirements_are_eligible()
     {
        let fixture = Fixture::new();
        let mut needs_streaming = draft("a", &[]);
        needs_streaming.requirements = vec!["streaming".to_owned()];
        let objective = fixture.create(vec![needs_streaming]);
        let task = &objective.tasks()[0];
        let now = fixture.clock.now();
        let mut terminal = candidate("terminal", AgentState::Ready, true);
        terminal.structured = false;
        let mut elsewhere = candidate("elsewhere", AgentState::Ready, true);
        elsewhere.project_id = ProjectId::from_string("project-2");
        let mut no_turns = candidate("no-turns", AgentState::Ready, true);
        no_turns.capabilities = vec!["streaming"];
        let without_streaming = candidate("plain", AgentState::Ready, true);
        let ineligible = [terminal, elsewhere, no_turns, without_streaming];

        assert!(
            plan_dispatch(
                std::slice::from_ref(&objective),
                &ineligible,
                4,
                now,
                |_| RoutingPolicy::default()
            )
            .is_empty()
        );
        assert_eq!(
            wait_reason(
                &objective,
                task,
                &ineligible,
                &RoutingPolicy::default(),
                0,
                4,
                now
            ),
            Some(WaitReason::NoEligibleAgent)
        );

        let mut able = candidate("able", AgentState::Stopped, false);
        able.capabilities = vec!["streaming", "turn_completion"];
        assert_eq!(
            wait_reason(
                &objective,
                task,
                &[able.clone()],
                &RoutingPolicy::default(),
                0,
                4,
                now
            ),
            Some(WaitReason::NoAvailableAgent)
        );
        able.state = AgentState::Ready;
        able.idle = true;
        assert_eq!(
            plan_dispatch(&[objective], &[able], 4, now, |_| RoutingPolicy::default()).len(),
            1
        );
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
                "task.completed"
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
    fn the_preferred_runtime_goes_first_and_never_excludes_another_candidate() {
        let fixture = Fixture::new();
        let mut test = draft("test", &[]);
        test.task_type = TaskType::Test;
        fixture.create(vec![test]);
        let objectives = fixture.orchestrator.list(&cid()).unwrap();
        let mut on_codex = candidate("a2", AgentState::Ready, true);
        on_codex.runtime_id = RuntimeId::try_from("codex".to_owned()).unwrap();
        let agents = [candidate("a1", AgentState::Ready, true), on_codex];
        let now = fixture.clock.now();
        let codex = RuntimeId::try_from("codex".to_owned()).unwrap();
        let opencode = RuntimeId::try_from("opencode".to_owned()).unwrap();

        let preferring = |runtime: Option<RuntimeId>| RoutingPolicy {
            preferred_runtime: runtime,
            ..RoutingPolicy::default()
        };
        let preferred = plan_dispatch(&objectives, &agents, 4, now, |task| {
            preferring((task.task_type() == TaskType::Test).then(|| codex.clone()))
        });
        let unavailable = plan_dispatch(&objectives, &agents, 4, now, |_| {
            preferring(Some(opencode.clone()))
        });
        let none = plan_dispatch(&objectives, &agents, 4, now, |_| RoutingPolicy::default());

        assert_eq!(preferred[0].agent_id.as_str(), "a2");
        assert_eq!(
            unavailable[0].agent_id.as_str(),
            "a1",
            "a preference never excludes"
        );
        assert_eq!(none[0].agent_id.as_str(), "a1");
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
        let reason = wait_reason(
            &ended,
            a,
            &[],
            &RoutingPolicy::default(),
            0,
            2,
            Timestamp::from_unix_millis(1_000),
        )
        .unwrap();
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
        let input = after.instruction_for(a.task_id()).unwrap();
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
        assert_eq!(fixture.types(), ["task.completed", "task.ready"]);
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
}
