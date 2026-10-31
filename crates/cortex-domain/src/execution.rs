//! Execution: one attempt of a Task (Plan §15.2, I1, I4; sprint S06). It has
//! an identity and a lifecycle of its own and lives beside the Tasks of its
//! Objective (`objectives.json` schema 3): a Task neither holds its
//! Executions nor copies their state. Only the
//! [`crate::orchestrator::Orchestrator`] starts and ends one, through the
//! transitions below. A terminal Execution never changes again, except that a
//! completed one takes its handoff once; a retry is a new Execution, with its
//! own id, that names the one it follows.
//!
//! ```text
//! RUNNING → COMPLETED | FAILED | CRASHED | CANCELLED
//! ```
//!
//! The verification of its turn (ADR 0020) happens while it is `RUNNING`:
//! that phase is the status of its verification record, not a state here.

use serde::{Deserialize, Serialize};

use crate::error::{CortexError, ErrorCategory, InvalidStateTransition};
use crate::handoff::Handoff;
use crate::ids::{
    AgentId, CorrelationId, ExecutionId, ObjectiveId, ProcessId, RuntimeId, SessionId, TaskId,
};
use crate::model_routing::ModelDecision;
use crate::routing::RoutingDecision;
use crate::task::{AttemptEnd, AttemptOutcome, AttemptStart, Cause, FailureClass, ResultText};
use crate::time::Timestamp;
use crate::verification::{VerificationRecord, VerificationStatus};
use crate::workspace::Workspace;

/// Execution Lifecycle (Plan §9.4), owned by the Orchestrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExecutionState {
    Running,
    Completed,
    Failed,
    Crashed,
    Cancelled,
}

impl ExecutionState {
    pub const MACHINE: &'static str = "execution_lifecycle";

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "RUNNING",
            Self::Completed => "COMPLETED",
            Self::Failed => "FAILED",
            Self::Crashed => "CRASHED",
            Self::Cancelled => "CANCELLED",
        }
    }

    /// Only `RUNNING` moves, and only to an end.
    pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition> {
        match (self, next) {
            (Self::Running, Self::Completed | Self::Failed | Self::Crashed | Self::Cancelled) => {
                Ok(next)
            }
            _ => Err(InvalidStateTransition {
                machine: Self::MACHINE,
                from: self.as_str(),
                to: next.as_str(),
            }),
        }
    }

    pub fn is_terminal(self) -> bool {
        self != Self::Running
    }

    /// How it ended; `None` while it runs.
    pub fn outcome(self) -> Option<AttemptOutcome> {
        match self {
            Self::Running => None,
            Self::Completed => Some(AttemptOutcome::Completed),
            Self::Failed => Some(AttemptOutcome::Failed),
            Self::Crashed => Some(AttemptOutcome::Crashed),
            Self::Cancelled => Some(AttemptOutcome::Cancelled),
        }
    }
}

impl From<AttemptOutcome> for ExecutionState {
    fn from(outcome: AttemptOutcome) -> Self {
        match outcome {
            AttemptOutcome::Completed => Self::Completed,
            AttemptOutcome::Failed => Self::Failed,
            AttemptOutcome::Crashed => Self::Crashed,
            AttemptOutcome::Cancelled => Self::Cancelled,
        }
    }
}

/// One attempt of a Task (Plan §15.2): who ran it, where, how it ended and
/// what it proved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Execution {
    execution_id: ExecutionId,
    task_id: TaskId,
    objective_id: ObjectiveId,
    attempt_number: u32,
    /// The attempt of the same Task this one follows (I4); `None` for the
    /// first.
    parent_execution_id: Option<ExecutionId>,
    agent_id: AgentId,
    runtime_id: RuntimeId,
    session_id: SessionId,
    /// The processes it ran in: the Session's one for a persistent runtime,
    /// the turn's for a per-turn one.
    process_refs: Vec<ProcessId>,
    state: ExecutionState,
    started_at: Timestamp,
    finished_at: Option<Timestamp>,
    /// Why it ended, when it did not complete.
    cause: Option<Cause>,
    failure_class: Option<FailureClass>,
    /// The final text of its turn, for a `COMPLETED` one. Absent for those
    /// recorded before schema 3 unless their Task's result names them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<ResultText>,
    /// The Router's decision that started it (TODO 12.5); its `decision_id`
    /// is the `routing_decision_ref`. Absent before the Router existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    routing: Option<RoutingDecision>,
    /// The verification of its turn's result (ADR 0020). Absent for an
    /// Execution whose turn did not end well, and for those recorded before
    /// schema 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    verification: Option<VerificationRecord>,
    /// What it handed over to the Tasks that depend on its Task (S10, ADR
    /// 0026), published once, in the write that approves the Task. Absent for
    /// an Execution that did not complete, for one whose Task is still
    /// `BLOCKED`, and for those recorded before S10 (an optional field: the
    /// schema of `objectives.json` stays 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handoff: Option<Handoff>,
    /// The worktree its turn ran in, for a Task that requires isolation (S11,
    /// ADR 0027): recorded once, while it runs, before its turn is sent.
    /// Absent for an Execution that ran in the project folder (optional: the
    /// schema stays 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<Workspace>,
    /// The model its turn ran on and who chose it (S13.1, ADR 0030): recorded
    /// once, while it runs, before its turn is sent. Absent for a runtime
    /// that does not switch models, and for those recorded before S13.1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<ModelDecision>,
}

impl Execution {
    /// A start that reuses an id: every attempt has its own.
    pub fn duplicate_id_error(
        execution_id: &ExecutionId,
        correlation_id: &CorrelationId,
    ) -> CortexError {
        CortexError::new(
            "execution.duplicate_id",
            ErrorCategory::Internal,
            format!("Execution {execution_id} already exists"),
            correlation_id,
        )
    }

    pub fn execution_id(&self) -> &ExecutionId {
        &self.execution_id
    }

    pub fn task_id(&self) -> &TaskId {
        &self.task_id
    }

    pub fn objective_id(&self) -> &ObjectiveId {
        &self.objective_id
    }

    pub fn attempt_number(&self) -> u32 {
        self.attempt_number
    }

    pub fn parent_execution_id(&self) -> Option<&ExecutionId> {
        self.parent_execution_id.as_ref()
    }

    pub fn agent_id(&self) -> &AgentId {
        &self.agent_id
    }

    pub fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }

    pub fn process_refs(&self) -> &[ProcessId] {
        &self.process_refs
    }

    pub fn state(&self) -> ExecutionState {
        self.state
    }

    pub fn started_at(&self) -> Timestamp {
        self.started_at
    }

    pub fn finished_at(&self) -> Option<Timestamp> {
        self.finished_at
    }

    pub fn outcome(&self) -> Option<AttemptOutcome> {
        self.state.outcome()
    }

    pub fn cause(&self) -> Option<&Cause> {
        self.cause.as_ref()
    }

    pub fn failure_class(&self) -> Option<FailureClass> {
        self.failure_class
    }

    pub fn result(&self) -> Option<&ResultText> {
        self.result.as_ref()
    }

    pub fn routing(&self) -> Option<&RoutingDecision> {
        self.routing.as_ref()
    }

    pub fn handoff(&self) -> Option<&Handoff> {
        self.handoff.as_ref()
    }

    pub fn verification(&self) -> Option<&VerificationRecord> {
        self.verification.as_ref()
    }

    pub fn workspace(&self) -> Option<&Workspace> {
        self.workspace.as_ref()
    }

    pub fn model(&self) -> Option<&ModelDecision> {
        self.model.as_ref()
    }

    pub fn is_running(&self) -> bool {
        !self.state.is_terminal()
    }

    /// Failed and crashed Executions spend the retry budget; a cancelled one
    /// (the Agent was stopped) is a decision, not a failure.
    pub fn is_failure(&self) -> bool {
        matches!(self.state, ExecutionState::Failed | ExecutionState::Crashed)
    }

    /// A `RUNNING` Execution of `task_id`, its `attempt_number`th, after
    /// `parent`.
    pub(crate) fn start(
        task_id: TaskId,
        objective_id: ObjectiveId,
        attempt_number: u32,
        parent: Option<ExecutionId>,
        start: AttemptStart,
        now: Timestamp,
    ) -> Self {
        Self {
            execution_id: start.execution_id,
            task_id,
            objective_id,
            attempt_number,
            parent_execution_id: parent,
            agent_id: start.agent_id,
            runtime_id: start.runtime_id,
            session_id: start.session_id,
            process_refs: start.process_refs,
            state: ExecutionState::Running,
            started_at: now,
            finished_at: None,
            cause: None,
            failure_class: None,
            result: None,
            routing: start.routing,
            verification: None,
            handoff: None,
            workspace: None,
            model: None,
        }
    }

    /// Publishes the handoff of a `COMPLETED` Execution: the one write a
    /// terminal Execution still takes, once. `false` when it is not
    /// completed or has one.
    pub(crate) fn publish_handoff(&mut self, handoff: Handoff) -> bool {
        if self.state != ExecutionState::Completed || self.handoff.is_some() {
            return false;
        }
        self.handoff = Some(handoff);
        true
    }

    /// `false` when the process is already recorded or the Execution ended.
    pub(crate) fn add_process(&mut self, process_id: ProcessId) -> bool {
        if !self.is_running() || self.process_refs.contains(&process_id) {
            return false;
        }
        self.process_refs.push(process_id);
        true
    }

    /// Records the worktree of the running Execution; `false` when it has one
    /// already or ended.
    pub(crate) fn set_workspace(&mut self, workspace: Workspace) -> bool {
        if !self.is_running() || self.workspace.is_some() {
            return false;
        }
        self.workspace = Some(workspace);
        true
    }

    /// Records the model of the running Execution; `false` when it has one
    /// already or ended.
    pub(crate) fn set_model(&mut self, decision: ModelDecision) -> bool {
        if !self.is_running() || self.model.is_some() {
            return false;
        }
        self.model = Some(decision);
        true
    }

    /// Gives the running Execution its verification; `false` when it has one
    /// already or ended.
    pub(crate) fn set_verification(&mut self, record: VerificationRecord) -> bool {
        if !self.is_running() || self.verification.is_some() {
            return false;
        }
        self.verification = Some(record);
        true
    }

    /// Its verification, while it may still change: the Execution runs.
    pub(crate) fn open_verification_mut(&mut self) -> Option<&mut VerificationRecord> {
        if !self.is_running() {
            return None;
        }
        self.verification.as_mut()
    }

    /// `RUNNING → end.outcome`, with the cause, the class and, when it
    /// completed, the result. A verification still open ends with it, as what
    /// ended the Execution says (ADR 0020 §6): cancelled, interrupted by a
    /// restart, or aborted with its Agent. Refused once it ended.
    pub(crate) fn finish(
        &mut self,
        end: &AttemptEnd,
        now: Timestamp,
    ) -> Result<(), InvalidStateTransition> {
        self.state = self.state.transition_to(end.outcome.into())?;
        self.cause.clone_from(&end.cause);
        self.failure_class = end.failure_class;
        if end.outcome == AttemptOutcome::Completed {
            self.result.clone_from(&end.result);
        }
        self.finished_at = Some(now);
        if let Some(record) = self.verification.as_mut()
            && record.status.is_open()
        {
            record.status = if end.outcome == AttemptOutcome::Cancelled {
                VerificationStatus::Cancelled
            } else if end
                .cause
                .as_ref()
                .is_some_and(|cause| cause.code == "recovery.cortex_restart")
            {
                VerificationStatus::Interrupted
            } else {
                VerificationStatus::Aborted
            };
            record.finished_at = Some(now);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::SequentialIds;
    use crate::verification::SpecSnapshot;

    const ALL: [ExecutionState; 5] = [
        ExecutionState::Running,
        ExecutionState::Completed,
        ExecutionState::Failed,
        ExecutionState::Crashed,
        ExecutionState::Cancelled,
    ];

    fn running() -> Execution {
        let correlation_id = CorrelationId::generate(&SequentialIds::new("corr"));
        Execution::start(
            TaskId::from_string("task-1"),
            ObjectiveId::from_string("objective-1"),
            2,
            Some(ExecutionId::from_string("exec-1")),
            AttemptStart {
                execution_id: ExecutionId::from_string("exec-2"),
                agent_id: AgentId::from_string("agent-1"),
                runtime_id: RuntimeId::parse("claude-code", &correlation_id).unwrap(),
                session_id: SessionId::from_string("session-1"),
                process_refs: vec![ProcessId::from_string("process-1")],
                routing: None,
            },
            Timestamp::from_unix_millis(1_000),
        )
    }

    fn end(outcome: AttemptOutcome, code: &str) -> AttemptEnd {
        AttemptEnd {
            outcome,
            cause: Some(Cause::new(code, "why")),
            failure_class: matches!(outcome, AttemptOutcome::Failed | AttemptOutcome::Crashed)
                .then_some(FailureClass::Retryable),
            result: Some(ResultText {
                text: Some("the turn's answer".to_owned()),
                truncated: false,
            }),
        }
    }

    fn pending() -> VerificationRecord {
        VerificationRecord::pending(
            SpecSnapshot {
                command: vec!["npm".to_owned(), "test".to_owned()],
                expected_exit_code: 0,
                timeout_secs: 600,
                env_allow: Vec::new(),
                fingerprint: "sha256:spec".to_owned(),
            },
            ResultText {
                text: Some("candidate".to_owned()),
                truncated: false,
            },
        )
    }

    #[test]
    fn only_running_moves_and_only_to_an_end() {
        for from in ALL {
            for to in ALL {
                let accepted = from == ExecutionState::Running && to != ExecutionState::Running;
                assert_eq!(
                    from.transition_to(to).is_ok(),
                    accepted,
                    "{} -> {}",
                    from.as_str(),
                    to.as_str()
                );
            }
            assert_eq!(from.is_terminal(), from != ExecutionState::Running);
            assert_eq!(
                from.outcome().map(ExecutionState::from),
                from.is_terminal().then_some(from)
            );
        }
        let refused = ExecutionState::Completed
            .transition_to(ExecutionState::Running)
            .unwrap_err();
        assert_eq!(refused.machine, "execution_lifecycle");
    }

    #[test]
    fn a_started_execution_runs_and_names_its_task_objective_and_parent() {
        let execution = running();

        assert!(execution.is_running());
        assert_eq!(execution.state(), ExecutionState::Running);
        assert_eq!(execution.outcome(), None);
        assert_eq!(execution.task_id().as_str(), "task-1");
        assert_eq!(execution.objective_id().as_str(), "objective-1");
        assert_eq!(execution.attempt_number(), 2);
        assert_eq!(
            execution.parent_execution_id().map(ExecutionId::as_str),
            Some("exec-1")
        );
        assert_eq!(execution.finished_at(), None);
    }

    #[test]
    fn a_terminal_execution_never_changes_again() {
        for outcome in [
            AttemptOutcome::Completed,
            AttemptOutcome::Failed,
            AttemptOutcome::Crashed,
            AttemptOutcome::Cancelled,
        ] {
            let mut execution = running();
            execution
                .finish(
                    &end(outcome, "first.end"),
                    Timestamp::from_unix_millis(2_000),
                )
                .unwrap();
            let ended = execution.clone();

            let again = execution.finish(
                &end(AttemptOutcome::Completed, "second.end"),
                Timestamp::from_unix_millis(3_000),
            );
            assert_eq!(
                again.unwrap_err().from,
                ExecutionState::from(outcome).as_str()
            );
            assert!(!execution.add_process(ProcessId::from_string("late")));
            assert!(!execution.set_verification(pending()));
            assert!(execution.open_verification_mut().is_none());
            assert_eq!(execution, ended, "{outcome:?}: nothing changed");
            assert_eq!(execution.state(), ExecutionState::from(outcome));
            assert_eq!(
                execution.finished_at(),
                Some(Timestamp::from_unix_millis(2_000))
            );
        }
    }

    #[test]
    fn the_end_records_the_result_only_of_a_completed_execution() {
        let mut completed = running();
        completed
            .finish(
                &end(AttemptOutcome::Completed, "x"),
                Timestamp::from_unix_millis(2_000),
            )
            .unwrap();
        let mut failed = running();
        failed
            .finish(
                &end(AttemptOutcome::Failed, "runtime.turn_failed"),
                Timestamp::from_unix_millis(2_000),
            )
            .unwrap();

        assert_eq!(
            completed.result().and_then(|r| r.text.as_deref()),
            Some("the turn's answer")
        );
        assert!(failed.result().is_none());
        assert!(failed.is_failure());
        assert_eq!(failed.failure_class(), Some(FailureClass::Retryable));
        assert_eq!(failed.cause().unwrap().code, "runtime.turn_failed");
        assert!(!completed.is_failure());
    }

    #[test]
    fn a_process_and_a_verification_are_recorded_once_while_it_runs() {
        let mut execution = running();

        assert!(execution.add_process(ProcessId::from_string("process-2")));
        assert!(!execution.add_process(ProcessId::from_string("process-2")));
        assert_eq!(execution.process_refs().len(), 2);
        assert!(execution.set_verification(pending()));
        assert!(!execution.set_verification(pending()), "only one");
        execution.open_verification_mut().unwrap().status = VerificationStatus::Running;
        assert_eq!(
            execution.verification().unwrap().status,
            VerificationStatus::Running
        );
    }

    #[test]
    fn its_workspace_is_recorded_once_while_it_runs_and_survives_json() {
        let workspace = |base: &str| Workspace {
            path: std::path::PathBuf::from("data/worktrees/task-1"),
            branch: "cortex/task-1".to_owned(),
            base: base.to_owned(),
        };
        let mut execution = running();

        assert!(execution.set_workspace(workspace("abc")));
        assert!(!execution.set_workspace(workspace("def")), "only one");
        let json = serde_json::to_string(&execution).unwrap();
        let read: Execution = serde_json::from_str(&json).unwrap();
        assert_eq!(read.workspace(), Some(&workspace("abc")));

        let mut ended = running();
        ended
            .finish(
                &end(AttemptOutcome::Failed, "x"),
                Timestamp::from_unix_millis(2_000),
            )
            .unwrap();
        assert!(
            !ended.set_workspace(workspace("abc")),
            "an ended one is immutable"
        );
        assert_eq!(ended.workspace(), None);
    }

    #[test]
    fn an_open_verification_ends_as_what_ended_the_execution_says() {
        for (outcome, code, expected) in [
            (
                AttemptOutcome::Cancelled,
                "task.cancelled",
                VerificationStatus::Cancelled,
            ),
            (
                AttemptOutcome::Crashed,
                "recovery.cortex_restart",
                VerificationStatus::Interrupted,
            ),
            (
                AttemptOutcome::Crashed,
                "agent.crashed",
                VerificationStatus::Aborted,
            ),
        ] {
            let mut execution = running();
            execution.set_verification(pending());
            execution
                .finish(&end(outcome, code), Timestamp::from_unix_millis(2_000))
                .unwrap();
            let record = execution.verification().unwrap();
            assert_eq!(record.status, expected, "{code}");
            assert_eq!(record.finished_at, Some(Timestamp::from_unix_millis(2_000)));
        }
    }

    #[test]
    fn an_execution_round_trips_through_json_with_its_state_as_text() {
        let mut execution = running();
        execution.set_verification(pending());
        execution
            .finish(
                &end(AttemptOutcome::Crashed, "agent.crashed"),
                Timestamp::from_unix_millis(2_000),
            )
            .unwrap();

        let json = serde_json::to_value(&execution).unwrap();

        assert_eq!(json["state"], "CRASHED");
        assert_eq!(json["parent_execution_id"], "exec-1");
        assert_eq!(json["task_id"], "task-1");
        assert!(json.get("outcome").is_none(), "the state is the only truth");
        assert!(json.get("result").is_none(), "no result is not written");
        assert_eq!(
            serde_json::from_value::<Execution>(json).unwrap(),
            execution
        );
    }
}
