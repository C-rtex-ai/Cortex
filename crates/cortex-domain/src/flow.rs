//! Flow control of an Objective (S15, ADR 0033): whether its Tasks may start.
//!
//! A pause is a decision of a person about the whole Objective, so it lives
//! beside its Tasks, not in them: each Task keeps the state of its own
//! lifecycle (a `READY` Task of a paused Objective is still `READY`, and the
//! scheduler says it waits for the resume), nothing new starts, and no Task
//! ends. It is neither a cancellation nor a Task state. The
//! [`crate::orchestrator::Orchestrator`] applies it, in the same write as the
//! Tasks it moves.
//!
//! `generation` counts the control decisions of the Objective (pause, resume,
//! cancel). It only grows, and every event of a decision carries it, so a
//! consumer holding a snapshot discards any event with a smaller number:
//! reconnecting never duplicates nor regresses what it shows.

use serde::{Deserialize, Serialize};

use crate::error::InvalidStateTransition;
use crate::ids::{AgentId, ExecutionId};
use crate::time::Timestamp;
use crate::verification::Approver;

/// How long the Agent of an attempt a control decision ended may keep running
/// it before the Supervisor stops the Agent (sprint invariant 8): cancelling
/// and interrupting are cooperative, and this is the end of their patience.
pub const SHUTDOWN_GRACE_SECS: u64 = 30;

/// The cause of an attempt a pause that interrupts ended.
pub const PAUSED_CAUSE: &str = "objective.paused";
/// The cause of a Task, and of its attempt, that a person cancelled.
pub const CANCELLED_CAUSE: &str = "task.cancelled";

/// Whether `code` is the cause of an attempt a person's control decision
/// ended: its Agent is expected to stop within [`SHUTDOWN_GRACE_SECS`].
pub fn ended_by_control(code: &str) -> bool {
    code == PAUSED_CAUSE || code == CANCELLED_CAUSE
}

/// What a pause does to the attempts that run when it is decided.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PausePolicy {
    /// They end by themselves; nothing new starts.
    #[default]
    Drain,
    /// Their turns are interrupted: the attempts end `CANCELLED` and their
    /// Tasks wait again without spending a retry. A verification that already
    /// runs is not a turn and ends by itself.
    Interrupt,
}

impl PausePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Drain => "drain",
            Self::Interrupt => "interrupt",
        }
    }
}

/// The flow of an Objective: `RUNNING ⇄ PAUSED`. A cancellation does not
/// appear here: it ends the Tasks, and the Objective's status says so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FlowState {
    #[default]
    Running,
    Paused,
}

impl FlowState {
    pub const MACHINE: &'static str = "objective_flow";

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "RUNNING",
            Self::Paused => "PAUSED",
        }
    }

    /// Validates `self → next`; staying is not a transition.
    pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition> {
        match (self, next) {
            (Self::Running, Self::Paused) | (Self::Paused, Self::Running) => Ok(next),
            _ => Err(InvalidStateTransition {
                machine: Self::MACHINE,
                from: self.as_str(),
                to: next.as_str(),
            }),
        }
    }
}

/// The flow of one Objective and the last decision about it. The default is
/// what an Objective never controlled has, and is not written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Flow {
    generation: u64,
    state: FlowState,
    /// While `PAUSED`: what was decided for the attempts that ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    policy: Option<PausePolicy>,
    /// What the person said about the last decision.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    decided_by: Option<Approver>,
    #[serde(skip_serializing_if = "Option::is_none")]
    changed_at: Option<Timestamp>,
}

impl Flow {
    /// For `skip_serializing_if`: an Objective nobody controlled keeps its
    /// record as it was.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn state(&self) -> FlowState {
        self.state
    }

    pub fn is_paused(&self) -> bool {
        self.state == FlowState::Paused
    }

    pub fn policy(&self) -> Option<PausePolicy> {
        self.policy
    }

    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    pub fn decided_by(&self) -> Option<&Approver> {
        self.decided_by.as_ref()
    }

    pub fn changed_at(&self) -> Option<Timestamp> {
        self.changed_at
    }

    /// The flow as every surface shows it (S16, ADR 0034): the same fields
    /// whatever the state, absent values `null`, so the window and the MCP
    /// tools cannot tell it differently.
    pub fn shown(&self) -> serde_json::Value {
        serde_json::json!({
            "state": self.state.as_str(),
            "generation": self.generation,
            "policy": self.policy.map(PausePolicy::as_str),
            "reason": self.reason,
            "decided_by": self.decided_by,
            "changed_at": self.changed_at.map(|at| at.to_rfc3339()),
        })
    }

    /// Pauses with `policy`. Whether anything changed: pausing a paused flow
    /// is a repeat, except `Interrupt` over a `Drain` pause, which tightens it
    /// (the person then wants the attempts that still run to stop).
    pub(crate) fn pause(
        &mut self,
        policy: PausePolicy,
        reason: Option<String>,
        by: &Approver,
        now: Timestamp,
    ) -> Result<bool, InvalidStateTransition> {
        if self.is_paused() {
            if !(self.policy == Some(PausePolicy::Drain) && policy == PausePolicy::Interrupt) {
                return Ok(false);
            }
        } else {
            self.state = self.state.transition_to(FlowState::Paused)?;
        }
        self.policy = Some(policy);
        self.stamp(reason, Some(by), now);
        Ok(true)
    }

    /// Resumes. Whether anything changed: resuming a flow that runs is a
    /// repeat.
    pub(crate) fn resume(
        &mut self,
        reason: Option<String>,
        by: &Approver,
        now: Timestamp,
    ) -> Result<bool, InvalidStateTransition> {
        if !self.is_paused() {
            return Ok(false);
        }
        self.release()?;
        self.stamp(reason, Some(by), now);
        Ok(true)
    }

    /// A cancellation of the Objective: a pause does not outlive it.
    pub(crate) fn cancel(
        &mut self,
        reason: Option<String>,
        by: Option<&Approver>,
        now: Timestamp,
    ) -> Result<(), InvalidStateTransition> {
        if self.is_paused() {
            self.release()?;
        }
        self.stamp(reason, by, now);
        Ok(())
    }

    fn release(&mut self) -> Result<(), InvalidStateTransition> {
        self.state = self.state.transition_to(FlowState::Running)?;
        self.policy = None;
        Ok(())
    }

    fn stamp(&mut self, reason: Option<String>, by: Option<&Approver>, now: Timestamp) {
        self.generation = self.generation.saturating_add(1);
        self.reason = reason;
        self.decided_by = by.cloned();
        self.changed_at = Some(now);
    }
}

/// A person's move of a Task to another Agent, kept on the Task (oldest
/// first): from whom to whom, why, who decided, and the attempt that came
/// before. The attempt had ended and its Agent had let go of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reassignment {
    /// `None`: any eligible Agent could run the Task.
    pub from: Option<AgentId>,
    /// `None`: from now on, any eligible Agent may.
    pub to: Option<AgentId>,
    /// The last attempt of the Task when it was moved; `None` if it never ran.
    #[serde(default)]
    pub execution_id: Option<ExecutionId>,
    #[serde(default)]
    pub reason: Option<String>,
    pub decided_by: Approver,
    pub decided_at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person() -> Approver {
        Approver {
            origin: "desktop".to_owned(),
            caller: "user".to_owned(),
        }
    }

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    #[test]
    fn a_flow_is_shown_with_the_same_fields_whatever_its_state() {
        let mut flow = Flow::default();
        let fields = |shown: &serde_json::Value| -> Vec<String> {
            shown.as_object().unwrap().keys().cloned().collect()
        };
        let quiet = flow.shown();
        assert_eq!(
            quiet,
            serde_json::json!({
                "state": "RUNNING", "generation": 0, "policy": null,
                "reason": null, "decided_by": null, "changed_at": null,
            })
        );

        flow.pause(
            PausePolicy::Interrupt,
            Some("lunch".to_owned()),
            &person(),
            at(1_700_000_000_000),
        )
        .unwrap();
        let paused = flow.shown();
        assert_eq!(fields(&paused), fields(&quiet));
        assert_eq!(paused["state"], "PAUSED");
        assert_eq!(paused["generation"], 1);
        assert_eq!(paused["policy"], "interrupt");
        assert_eq!(paused["reason"], "lunch");
        assert_eq!(
            paused["decided_by"],
            serde_json::json!({"origin": "desktop", "caller": "user"})
        );
        assert_eq!(paused["changed_at"], at(1_700_000_000_000).to_rfc3339());

        flow.resume(None, &person(), at(1_700_000_001_000)).unwrap();
        let resumed = flow.shown();
        assert_eq!(fields(&resumed), fields(&quiet));
        assert_eq!(resumed["state"], "RUNNING");
        assert_eq!(resumed["generation"], 2);
        assert_eq!(resumed["policy"], serde_json::Value::Null);
    }

    #[test]
    fn the_flow_accepts_exactly_running_to_paused_and_back() {
        use FlowState::{Paused, Running};
        assert_eq!(Running.transition_to(Paused), Ok(Paused));
        assert_eq!(Paused.transition_to(Running), Ok(Running));
        for same in [Running, Paused] {
            let invalid = same.transition_to(same).unwrap_err();
            assert_eq!(invalid.machine, FlowState::MACHINE);
            assert_eq!((invalid.from, invalid.to), (same.as_str(), same.as_str()));
        }
    }

    #[test]
    fn pausing_and_resuming_are_idempotent_and_count_each_real_decision() {
        let mut flow = Flow::default();
        assert!(flow.is_default());
        assert!(!flow.is_paused());
        assert!(
            !flow.resume(None, &person(), at(1)).unwrap(),
            "nothing to resume"
        );
        assert!(flow.is_default(), "a repeat writes nothing");

        let note = Some("lunch".to_owned());
        assert!(
            flow.pause(PausePolicy::Drain, note.clone(), &person(), at(2))
                .unwrap()
        );
        assert_eq!(
            (
                flow.generation(),
                flow.state(),
                flow.policy(),
                flow.reason()
            ),
            (
                1,
                FlowState::Paused,
                Some(PausePolicy::Drain),
                Some("lunch")
            )
        );
        assert_eq!(flow.changed_at(), Some(at(2)));
        assert_eq!(flow.decided_by(), Some(&person()));

        assert!(
            !flow
                .pause(PausePolicy::Drain, None, &person(), at(3))
                .unwrap()
        );
        assert_eq!(flow.generation(), 1, "a repeat is not a decision");
        assert_eq!(flow.reason(), Some("lunch"), "and keeps what was said");

        assert!(flow.resume(None, &person(), at(4)).unwrap());
        assert_eq!(
            (
                flow.generation(),
                flow.state(),
                flow.policy(),
                flow.reason()
            ),
            (2, FlowState::Running, None, None)
        );
        assert!(!flow.resume(None, &person(), at(5)).unwrap());
        assert_eq!(flow.generation(), 2);
    }

    #[test]
    fn interrupting_tightens_a_drain_pause_once_and_a_drain_never_loosens_it() {
        let mut flow = Flow::default();
        assert!(
            flow.pause(PausePolicy::Drain, None, &person(), at(1))
                .unwrap()
        );
        assert!(
            flow.pause(PausePolicy::Interrupt, None, &person(), at(2))
                .unwrap()
        );
        assert_eq!(
            (flow.generation(), flow.policy()),
            (2, Some(PausePolicy::Interrupt))
        );
        assert!(
            !flow
                .pause(PausePolicy::Interrupt, None, &person(), at(3))
                .unwrap()
        );
        assert!(
            !flow
                .pause(PausePolicy::Drain, None, &person(), at(4))
                .unwrap()
        );
        assert_eq!(
            (flow.generation(), flow.policy()),
            (2, Some(PausePolicy::Interrupt))
        );
    }

    #[test]
    fn a_cancellation_ends_a_pause_and_still_counts_as_a_decision() {
        let mut flow = Flow::default();
        flow.cancel(Some("stop".to_owned()), Some(&person()), at(1))
            .unwrap();
        assert_eq!((flow.generation(), flow.state()), (1, FlowState::Running));

        flow.pause(PausePolicy::Interrupt, None, &person(), at(2))
            .unwrap();
        flow.cancel(None, None, at(3)).unwrap();
        assert_eq!(
            (
                flow.generation(),
                flow.state(),
                flow.policy(),
                flow.decided_by()
            ),
            (3, FlowState::Running, None, None)
        );
    }

    #[test]
    fn the_default_flow_is_not_written_and_a_record_without_one_reads_as_running() {
        assert_eq!(
            serde_json::to_value(Flow::default()).unwrap(),
            serde_json::json!({
                "generation": 0, "state": "RUNNING"
            })
        );
        let read: Flow = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(read.is_default());

        let mut flow = Flow::default();
        flow.pause(
            PausePolicy::Interrupt,
            Some("x".to_owned()),
            &person(),
            at(7),
        )
        .unwrap();
        let json = serde_json::to_value(&flow).unwrap();
        assert_eq!(json["state"], "PAUSED");
        assert_eq!(json["policy"], "interrupt");
        assert_eq!(serde_json::from_value::<Flow>(json).unwrap(), flow);
    }

    #[test]
    fn only_the_causes_of_a_control_decision_are_expected_to_stop_within_the_grace() {
        assert!(ended_by_control(PAUSED_CAUSE));
        assert!(ended_by_control(CANCELLED_CAUSE));
        for other in [
            "agent.stopped",
            "supervisor.deadline",
            "task.dependency_cancelled",
        ] {
            assert!(!ended_by_control(other), "{other}");
        }
    }
}
