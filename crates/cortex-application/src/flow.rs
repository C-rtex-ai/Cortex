//! The flow control of an Objective (S15, ADR 0033): pause, resume and
//! reassign. The Orchestrator decides and writes; this layer resolves the
//! caller, checks the permission and does what the Orchestrator cannot know:
//! it ends the turns of the attempts a pause interrupted, checks that the
//! Agent of a Task's last attempt let go of it before the Task moves, and
//! logs the decision. No Core lock is held while a runtime is called.

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::flow::{PausePolicy, SHUTDOWN_GRACE_SECS};
use cortex_domain::ids::{AgentId, CorrelationId, ExecutionId, ObjectiveId, TaskId};
use cortex_domain::permission::Action;
use cortex_domain::ports::{LogLevel, LogRecord};
use cortex_domain::task::Objective;
use cortex_domain::verification::Approver;

use crate::orchestration::{ObjectiveView, TaskView, approver_of, task_view, valid_note};
use crate::{CallContext, CortexApi};

const MODULE: &str = "application.flow";

impl CortexApi {
    /// A person pauses an Objective (S15, ADR 0033): none of its Tasks starts
    /// until it is resumed, and each keeps its own state. `policy` says what
    /// becomes of the attempts that run: they end by themselves (`Drain`), or
    /// their turns are interrupted (`Interrupt`), their Agents released when
    /// the turn ends, or stopped by the Supervisor if it does not end within
    /// the shutdown grace. Idempotent; `Interrupt` over a `Drain` pause
    /// interrupts what still runs.
    pub fn pause_objective(
        &self,
        objective_id: &ObjectiveId,
        policy: PausePolicy,
        reason: Option<&str>,
    ) -> Result<ObjectiveView, CortexError> {
        self.pause_objective_as(&CallContext::DESKTOP, objective_id, policy, reason)
    }

    /// `pause_objective` for `context`, a control action: only a person takes
    /// it.
    pub fn pause_objective_as(
        &self,
        context: &CallContext,
        objective_id: &ObjectiveId,
        policy: PausePolicy,
        reason: Option<&str>,
    ) -> Result<ObjectiveView, CortexError> {
        self.run_use_case_as(context, Action::PauseObjective, |correlation_id| {
            let reason = valid_note(reason, correlation_id)?;
            let approver = approver_of(context);
            let paused = self.orchestrator.pause_objective(
                objective_id,
                policy,
                reason,
                &approver,
                correlation_id,
            )?;
            for attempt in &paused.interrupted {
                self.end_cancelled_attempt(
                    &attempt.agent_id,
                    &attempt.execution_id,
                    "objective paused",
                    correlation_id,
                );
            }
            self.log_flow("pause", &paused.objective, &approver, correlation_id);
            self.view(paused.objective, correlation_id)
        })
    }

    /// A person resumes a paused Objective (S15, ADR 0033). The graph is read
    /// afresh and the dispatcher decides the next round from the state of the
    /// Agents and runtimes of that moment, so the view shows, for every Task,
    /// whether it is eligible now or why it waits. Idempotent.
    pub fn resume_objective(
        &self,
        objective_id: &ObjectiveId,
        reason: Option<&str>,
    ) -> Result<ObjectiveView, CortexError> {
        self.resume_objective_as(&CallContext::DESKTOP, objective_id, reason)
    }

    /// `resume_objective` for `context`, a control action.
    pub fn resume_objective_as(
        &self,
        context: &CallContext,
        objective_id: &ObjectiveId,
        reason: Option<&str>,
    ) -> Result<ObjectiveView, CortexError> {
        self.run_use_case_as(context, Action::ResumeObjective, |correlation_id| {
            let reason = valid_note(reason, correlation_id)?;
            let approver = approver_of(context);
            let resumed = self.orchestrator.resume_objective(
                objective_id,
                reason,
                &approver,
                correlation_id,
            )?;
            self.log_flow("resume", &resumed, &approver, correlation_id);
            self.view(resumed, correlation_id)
        })
    }

    /// A person moves a Task that waits to another Agent of its project, or
    /// to none (`to` is `None`: any eligible Agent may run it), recording
    /// from whom to whom and why (S15, ADR 0033). Only when its last attempt
    /// ended and its Agent let go of it, and nothing of its verification still
    /// runs. `seen` is the attempt the person looked at (see
    /// `Orchestrator::reassign_task`). Idempotent.
    pub fn reassign_task(
        &self,
        task_id: &TaskId,
        to: Option<&AgentId>,
        seen: Option<&ExecutionId>,
        reason: Option<&str>,
    ) -> Result<TaskView, CortexError> {
        self.reassign_task_as(&CallContext::DESKTOP, task_id, to, seen, reason)
    }

    /// `reassign_task` for `context`, a control action.
    pub fn reassign_task_as(
        &self,
        context: &CallContext,
        task_id: &TaskId,
        to: Option<&AgentId>,
        seen: Option<&ExecutionId>,
        reason: Option<&str>,
    ) -> Result<TaskView, CortexError> {
        self.run_use_case_as(context, Action::ReassignTask, |correlation_id| {
            let reason = valid_note(reason, correlation_id)?;
            let objective = self.orchestrator.objective_of(task_id, correlation_id)?;
            self.ensure_released(&objective, task_id, correlation_id)?;
            if let Some(to) = to {
                self.ensure_can_run_tasks(to, objective.project_id(), correlation_id)?;
            }
            let approver = approver_of(context);
            let moved = self.orchestrator.reassign_task(
                task_id,
                to.cloned(),
                seen,
                reason,
                &approver,
                correlation_id,
            )?;
            self.log_decision("reassign", task_id, &approver, correlation_id);
            task_view(self.view(moved, correlation_id)?, task_id, correlation_id)
        })
    }

    /// The last attempt of `task_id` ended, but its Agent still hosts it (a
    /// cancelled turn that has not stopped) or its verification still runs:
    /// what it holds is not free, and another Agent would start in the same
    /// folder. An attempt that still runs is the Orchestrator's to refuse (or
    /// to see as a repeat).
    fn ensure_released(
        &self,
        objective: &Objective,
        task_id: &TaskId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let Some(last) = objective.last_execution(task_id) else {
            return Ok(());
        };
        if last.is_running() {
            return Ok(());
        }
        let hosted = self
            .agents
            .get(last.agent_id(), correlation_id)
            .is_ok_and(|agent| agent.current_execution_id() == Some(last.execution_id()));
        if !hosted && !self.verifications.runs_for(task_id) {
            return Ok(());
        }
        let title = objective.task(task_id).map_or("", |task| task.title());
        Err(CortexError::new(
            "task.state_conflict",
            ErrorCategory::User,
            format!(
                "Task \"{title}\" ({task_id}) cannot move yet: its last attempt {} is still ending on agent {}",
                last.execution_id(),
                last.agent_id()
            ),
            correlation_id,
        )
        .with_remediation(format!(
            "Wait for the agent to let go of it (at most {SHUTDOWN_GRACE_SECS} s after a cancellation), then reassign the task."
        )))
    }

    /// The audit record of a person's decision about a whole Objective
    /// (I21): who, what, and the generation it made.
    fn log_flow(
        &self,
        decision: &str,
        objective: &Objective,
        approver: &Approver,
        correlation_id: &CorrelationId,
    ) {
        self.log.log(
            LogRecord::new(
                LogLevel::Info,
                MODULE,
                "objective.flow_decision",
                correlation_id,
            )
            .field("decision", decision)
            .field("objective_id", objective.objective_id().as_str())
            .field(
                "generation",
                u32::try_from(objective.flow().generation()).unwrap_or(u32::MAX),
            )
            .field("origin", approver.origin.as_str())
            .field("caller", approver.caller.as_str()),
        );
    }
}

#[cfg(test)]
mod tests;
