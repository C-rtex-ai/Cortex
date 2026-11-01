use serde::{Deserialize, Serialize};

use crate::error::InvalidStateTransition;

/// Phase of the Cortex Core lifecycle (Plan §6.6, §7.2):
/// `STARTING → READY → DRAINING → STOPPED`. `DRAINING` is the shutdown phase in
/// which no new work is accepted before resources are released.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorePhase {
    Starting,
    Ready,
    Draining,
    Stopped,
}

impl CorePhase {
    pub const MACHINE: &'static str = "core_lifecycle";

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "STARTING",
            Self::Ready => "READY",
            Self::Draining => "DRAINING",
            Self::Stopped => "STOPPED",
        }
    }

    /// Validates `self → next`; only the forward steps of the cycle are valid.
    pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition> {
        match (self, next) {
            (Self::Starting, Self::Ready)
            | (Self::Ready, Self::Draining)
            | (Self::Draining, Self::Stopped) => Ok(next),
            _ => Err(InvalidStateTransition {
                machine: Self::MACHINE,
                from: self.as_str(),
                to: next.as_str(),
            }),
        }
    }
}

/// Lifecycle of an Agent (Plan §9.2). `BLOCKED` does not exist yet. `BUSY`
/// means the Agent hosts the attempt of a Task (TODO 8.4): it is never the
/// progress of that Task, which is the Task's own state. `PAUSED` is a hold
/// (ADR 0035): an idle `READY` Agent whose process and session stay alive but
/// which Cortex hands nothing (no Task, no input, no idle release) until it is
/// resumed. Only an idle Agent is paused, so no turn or attempt is ever
/// suspended midway.
///
/// ```text
/// CREATED → STARTING → READY → STOPPING → STOPPED
///           STARTING → FAILED | CRASHED | STOPPING
///           READY → BUSY | PAUSED | FAILED | CRASHED
///           BUSY → READY | STOPPING | FAILED | CRASHED
///           PAUSED → READY | STOPPING | FAILED | CRASHED
///           STOPPING → CRASHED
///           STOPPED | FAILED | CRASHED → STARTING
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentState {
    Created,
    Starting,
    Ready,
    Busy,
    Paused,
    Stopping,
    Stopped,
    Failed,
    Crashed,
}

impl AgentState {
    pub const MACHINE: &'static str = "agent_lifecycle";

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "CREATED",
            Self::Starting => "STARTING",
            Self::Ready => "READY",
            Self::Busy => "BUSY",
            Self::Paused => "PAUSED",
            Self::Stopping => "STOPPING",
            Self::Stopped => "STOPPED",
            Self::Failed => "FAILED",
            Self::Crashed => "CRASHED",
        }
    }

    /// Validates `self → next`; anything not drawn in the diagram above,
    /// including staying in the same state, is invalid.
    pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition> {
        match (self, next) {
            (Self::Created, Self::Starting)
            | (Self::Starting, Self::Ready | Self::Failed | Self::Crashed | Self::Stopping)
            | (
                Self::Ready,
                Self::Busy | Self::Paused | Self::Stopping | Self::Failed | Self::Crashed,
            )
            | (Self::Busy, Self::Ready | Self::Stopping | Self::Failed | Self::Crashed)
            | (Self::Paused, Self::Ready | Self::Stopping | Self::Failed | Self::Crashed)
            | (Self::Stopping, Self::Stopped | Self::Crashed)
            | (Self::Stopped | Self::Failed | Self::Crashed, Self::Starting) => Ok(next),
            _ => Err(InvalidStateTransition {
                machine: Self::MACHINE,
                from: self.as_str(),
                to: next.as_str(),
            }),
        }
    }

    /// Whether a Session/Process may exist or be on its way out (Plan invariants
    /// I-A4, I-A5). While true, the Agent's definition cannot change and it
    /// cannot be removed.
    pub fn has_live_session(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Ready | Self::Busy | Self::Paused | Self::Stopping
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [CorePhase; 4] = [
        CorePhase::Starting,
        CorePhase::Ready,
        CorePhase::Draining,
        CorePhase::Stopped,
    ];

    const VALID: [(CorePhase, CorePhase); 3] = [
        (CorePhase::Starting, CorePhase::Ready),
        (CorePhase::Ready, CorePhase::Draining),
        (CorePhase::Draining, CorePhase::Stopped),
    ];

    #[test]
    fn accepts_exactly_the_forward_steps_of_the_cycle() {
        for from in ALL {
            for to in ALL {
                let result = from.transition_to(to);
                if VALID.contains(&(from, to)) {
                    assert_eq!(result, Ok(to), "{from:?} -> {to:?} must be valid");
                } else {
                    assert_eq!(
                        result,
                        Err(InvalidStateTransition {
                            machine: CorePhase::MACHINE,
                            from: from.as_str(),
                            to: to.as_str(),
                        }),
                        "{from:?} -> {to:?} must be rejected"
                    );
                }
            }
        }
    }

    const ALL_AGENT_STATES: [AgentState; 9] = [
        AgentState::Created,
        AgentState::Starting,
        AgentState::Ready,
        AgentState::Busy,
        AgentState::Paused,
        AgentState::Stopping,
        AgentState::Stopped,
        AgentState::Failed,
        AgentState::Crashed,
    ];

    const VALID_AGENT_TRANSITIONS: [(AgentState, AgentState); 23] = [
        (AgentState::Created, AgentState::Starting),
        (AgentState::Starting, AgentState::Ready),
        (AgentState::Starting, AgentState::Failed),
        (AgentState::Starting, AgentState::Crashed),
        (AgentState::Starting, AgentState::Stopping),
        (AgentState::Ready, AgentState::Busy),
        (AgentState::Ready, AgentState::Paused),
        (AgentState::Ready, AgentState::Stopping),
        (AgentState::Ready, AgentState::Failed),
        (AgentState::Ready, AgentState::Crashed),
        (AgentState::Busy, AgentState::Ready),
        (AgentState::Busy, AgentState::Stopping),
        (AgentState::Busy, AgentState::Failed),
        (AgentState::Busy, AgentState::Crashed),
        (AgentState::Paused, AgentState::Ready),
        (AgentState::Paused, AgentState::Stopping),
        (AgentState::Paused, AgentState::Failed),
        (AgentState::Paused, AgentState::Crashed),
        (AgentState::Stopping, AgentState::Stopped),
        (AgentState::Stopping, AgentState::Crashed),
        (AgentState::Stopped, AgentState::Starting),
        (AgentState::Failed, AgentState::Starting),
        (AgentState::Crashed, AgentState::Starting),
    ];

    #[test]
    fn agent_state_accepts_exactly_the_documented_transitions() {
        for from in ALL_AGENT_STATES {
            for to in ALL_AGENT_STATES {
                let result = from.transition_to(to);
                if VALID_AGENT_TRANSITIONS.contains(&(from, to)) {
                    assert_eq!(result, Ok(to), "{from:?} -> {to:?} must be valid");
                } else {
                    assert_eq!(
                        result,
                        Err(InvalidStateTransition {
                            machine: AgentState::MACHINE,
                            from: from.as_str(),
                            to: to.as_str(),
                        }),
                        "{from:?} -> {to:?} must be rejected"
                    );
                }
            }
        }
    }

    #[test]
    fn only_starting_ready_busy_paused_and_stopping_have_a_live_session() {
        for state in ALL_AGENT_STATES {
            let live = matches!(
                state,
                AgentState::Starting
                    | AgentState::Ready
                    | AgentState::Busy
                    | AgentState::Paused
                    | AgentState::Stopping
            );
            assert_eq!(state.has_live_session(), live, "{state:?}");
        }
    }

    #[test]
    fn agent_state_is_persisted_as_its_screaming_name_and_rejects_unknown_ones() {
        for state in ALL_AGENT_STATES {
            let json = serde_json::to_string(&state).unwrap();
            assert_eq!(json, format!("\"{}\"", state.as_str()));
            assert_eq!(serde_json::from_str::<AgentState>(&json).unwrap(), state);
        }
        assert!(serde_json::from_str::<AgentState>(r#""IDLE""#).is_err());
    }
}
