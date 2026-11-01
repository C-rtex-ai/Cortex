//! Agent Manager: the only owner of Agent state (Plan §9, §59). Surfaces and
//! adapters ask it to create, change or transition an Agent; nobody else can
//! produce a new Agent snapshot.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};

use crate::agent::{Agent, AgentConfig, AgentDraft, AgentFailure, AgentRole, InteractionMode};
use crate::error::{CortexError, ErrorCategory};
use crate::event::{Event, Outbox, agent_state_event_type, event_types};
use crate::ids::{AgentId, CorrelationId, EventId, ExecutionId};
use crate::lifecycle::AgentState;
use crate::name::DisplayName;
use crate::ports::{AgentRepository, ClockPort, EventBusPort, IdPort};
use crate::time::Timestamp;

const SOURCE: &str = "AgentManager";

/// Parts of an Agent's definition to replace; `None` keeps the current value.
pub struct AgentDefinitionUpdate {
    pub display_name: Option<DisplayName>,
    pub config: Option<AgentConfig>,
    pub interaction: Option<InteractionMode>,
    pub role: Option<AgentRole>,
}

/// Outcome of [`AgentManager::request_start`].
#[derive(Debug, PartialEq, Eq)]
pub enum StartRequest {
    /// The Agent is now `STARTING`: the caller owns the start.
    Admitted(Agent),
    /// The Agent already was `STARTING`, `READY` or `BUSY`: nothing was done.
    /// (`PAUSED` is not this: a paused Agent is resumed, not started.)
    AlreadyActive(Agent),
}

/// Outcome of [`AgentManager::request_pause`].
#[derive(Debug, PartialEq, Eq)]
pub enum PauseRequest {
    /// The Agent is now `PAUSED`: the caller's hold on its session stands.
    Paused(Agent),
    /// The Agent already was `PAUSED`: nothing was done.
    AlreadyPaused(Agent),
}

/// Outcome of [`AgentManager::request_resume`].
#[derive(Debug, PartialEq, Eq)]
pub enum ResumeRequest {
    /// The Agent is `READY` again and its session is released.
    Resumed(Agent),
    /// The Agent was not `PAUSED` but `READY`: nothing was done.
    NotPaused(Agent),
}

/// Outcome of [`AgentManager::request_stop`].
#[derive(Debug, PartialEq, Eq)]
pub enum StopRequest {
    /// The Agent is now `STOPPING`: the caller owns the stop and decides how
    /// it ends (`STOPPED`, or `CRASHED` if the process could not be ended).
    Stopping(Agent),
    /// Another stop already owns it; this one decides nothing.
    AlreadyStopping(Agent),
    /// Nothing to stop: it has no live session.
    Inactive(Agent),
}

/// Mutations read, check and write under `mutation`, so concurrent changes of
/// the same Agent are applied one after the other. Once the write succeeded,
/// the events of the mutation are queued in the [`Outbox`] under that same
/// lock and delivered after it is released, in commit order (Plan §18.5). A
/// subscriber may therefore call back into the manager. Lock order:
/// `mutation`, then the outbox.
///
/// Three kinds of transition exist: a command (`request_start`,
/// `request_stop` and the Orchestrator's `request_busy`, idempotent where
/// Plan §7.3 says so and otherwise refused with the user's
/// `agent.state_conflict`), a runtime fact (`transition_from` and
/// `release_execution`, which lose to a concurrent command instead of
/// failing) and, for tests only, the unconditional `transition`. Only
/// `request_busy` enters `BUSY`, so an Agent is `BUSY` exactly while it has a
/// `current_execution_id` (I-A6); every transition out of `BUSY` clears it.
pub struct AgentManager {
    agents: Arc<dyn AgentRepository>,
    events: Arc<dyn EventBusPort>,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdPort>,
    mutation: Mutex<()>,
    outbox: Outbox,
}

impl AgentManager {
    pub fn new(
        agents: Arc<dyn AgentRepository>,
        events: Arc<dyn EventBusPort>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdPort>,
    ) -> Self {
        Self {
            agents,
            events,
            clock,
            ids,
            mutation: Mutex::new(()),
            outbox: Outbox::default(),
        }
    }

    /// Creates the Agent in `CREATED`: nothing is started.
    pub fn create(
        &self,
        draft: AgentDraft,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        let now = self.clock.now();
        let agent = Agent::create(AgentId::generate(self.ids.as_ref()), draft, now);
        {
            let _guard = lock(&self.mutation);
            self.agents.insert(&agent, correlation_id)?;
            self.enqueue(
                event_types::AGENT_CREATED,
                now,
                correlation_id,
                json!({
                    "agent_id": agent.agent_id().as_str(),
                    "project_id": agent.project_id().as_str(),
                    "runtime_id": agent.runtime_id().as_str(),
                    "display_name": agent.display_name().as_str(),
                }),
            );
        }
        self.flush();
        Ok(agent)
    }

    pub fn get(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        self.agents
            .get(agent_id, correlation_id)?
            .ok_or_else(|| Agent::not_found_error(agent_id, correlation_id))
    }

    pub fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Agent>, CortexError> {
        self.agents.list(correlation_id)
    }

    /// Refused with `agent.state_conflict` while the Agent has a live session.
    /// Publishes no event.
    pub fn update_definition(
        &self,
        agent_id: &AgentId,
        update: AgentDefinitionUpdate,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        let _guard = lock(&self.mutation);
        let current = self.get(agent_id, correlation_id)?;
        refuse_while_live(&current, "modified", correlation_id)?;
        let updated = current.with_definition(
            update.display_name,
            update.config,
            update.interaction,
            update.role,
            self.clock.now(),
        );
        self.agents.update(&updated, correlation_id)?;
        Ok(updated)
    }

    /// Refused with `agent.state_conflict` while the Agent has a live session.
    pub fn remove(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            refuse_while_live(&current, "removed", correlation_id)?;
            self.agents.remove(agent_id, correlation_id)?;
            self.enqueue(
                event_types::AGENT_REMOVED,
                self.clock.now(),
                correlation_id,
                json!({ "agent_id": agent_id.as_str() }),
            );
        }
        self.flush();
        Ok(())
    }

    /// The user's start. Under the mutation lock: `STARTING`, `READY` or
    /// `BUSY` is `AlreadyActive` (idempotent, `admit` is not called); `PAUSED`
    /// and `STOPPING` are `agent.state_conflict`; from `CREATED`, `STOPPED`, `FAILED` or `CRASHED`
    /// it calls `admit` and only then applies `STARTING`, so a refused
    /// admission leaves the Agent as it was. The application passes a closure
    /// that opens the Session, which reserves the process slot (Plan §46.2.5).
    /// `admit` runs under the lock: it must not block nor call back into the
    /// manager. Lock order: `mutation`, then `SessionRegistry.state`, then
    /// `ProcessSlots`. If storing `STARTING` fails after `admit` succeeded, the
    /// caller must undo what `admit` did.
    pub fn request_start(
        &self,
        agent_id: &AgentId,
        reason: &str,
        correlation_id: &CorrelationId,
        admit: impl FnOnce() -> Result<(), CortexError>,
    ) -> Result<StartRequest, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            match current.state() {
                AgentState::Starting | AgentState::Ready | AgentState::Busy => {
                    return Ok(StartRequest::AlreadyActive(current));
                }
                AgentState::Paused | AgentState::Stopping => {
                    return Err(state_conflict(&current, correlation_id));
                }
                AgentState::Created
                | AgentState::Stopped
                | AgentState::Failed
                | AgentState::Crashed => {}
            }
            admit()?;
            self.apply(
                current,
                AgentState::Starting,
                reason,
                None,
                None,
                correlation_id,
            )?
        };
        self.flush();
        Ok(StartRequest::Admitted(updated))
    }

    /// The user's stop. Under the mutation lock: `STARTING`, `READY`, `PAUSED` or
    /// `BUSY` moves to `STOPPING` (`Stopping`: this caller owns the stop; from `BUSY`
    /// the event names the execution the stop interrupts); `STOPPING` is
    /// `AlreadyStopping`; any other state is `Inactive`. Neither of the last
    /// two changes anything.
    pub fn request_stop(
        &self,
        agent_id: &AgentId,
        reason: &str,
        correlation_id: &CorrelationId,
    ) -> Result<StopRequest, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            match current.state() {
                AgentState::Starting
                | AgentState::Ready
                | AgentState::Busy
                | AgentState::Paused => self.apply(
                    current,
                    AgentState::Stopping,
                    reason,
                    None,
                    None,
                    correlation_id,
                )?,
                AgentState::Stopping => return Ok(StopRequest::AlreadyStopping(current)),
                AgentState::Created
                | AgentState::Stopped
                | AgentState::Failed
                | AgentState::Crashed => return Ok(StopRequest::Inactive(current)),
            }
        };
        self.flush();
        Ok(StopRequest::Stopping(updated))
    }

    /// Like [`Self::request_stop`], only if `applies` holds for the stored
    /// Agent (checked under the mutation lock); otherwise it is `Inactive`
    /// and nothing changes. The cancellation of a Task stops only the Agent
    /// still hosting its attempt.
    pub fn request_stop_if(
        &self,
        agent_id: &AgentId,
        applies: impl FnOnce(&Agent) -> bool,
        reason: &str,
        correlation_id: &CorrelationId,
    ) -> Result<StopRequest, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            if !applies(&current) {
                return Ok(StopRequest::Inactive(current));
            }
            match current.state() {
                AgentState::Starting
                | AgentState::Ready
                | AgentState::Busy
                | AgentState::Paused => self.apply(
                    current,
                    AgentState::Stopping,
                    reason,
                    None,
                    None,
                    correlation_id,
                )?,
                AgentState::Stopping => return Ok(StopRequest::AlreadyStopping(current)),
                AgentState::Created
                | AgentState::Stopped
                | AgentState::Failed
                | AgentState::Crashed => return Ok(StopRequest::Inactive(current)),
            }
        };
        self.flush();
        Ok(StopRequest::Stopping(updated))
    }

    /// The user's hold (ADR 0035). Under the mutation lock: `PAUSED` is
    /// `AlreadyPaused` (idempotent, `hold` is not called); any state but
    /// `READY` is `agent.state_conflict`; from `READY`, `hold` claims the
    /// Agent's session and says whether it was idle (no turn, no attempt), and
    /// only then is `PAUSED` stored, so a turn that started a moment earlier
    /// keeps the Agent `READY` and the request is refused. `hold` runs under
    /// the lock: it must not block nor call back into the manager. If storing
    /// `PAUSED` fails after `hold` succeeded, `unhold` gives the hold back
    /// before the error is returned, so a failed pause leaves the Agent
    /// `READY` and its session usable.
    pub fn request_pause(
        &self,
        agent_id: &AgentId,
        reason: &str,
        correlation_id: &CorrelationId,
        hold: impl FnOnce() -> bool,
        unhold: impl FnOnce(),
    ) -> Result<PauseRequest, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            match current.state() {
                AgentState::Paused => return Ok(PauseRequest::AlreadyPaused(current)),
                AgentState::Ready => {}
                _ => return Err(cannot_pause(&current, correlation_id)),
            }
            if !hold() {
                return Err(replying(&current, correlation_id));
            }
            match self.apply(
                current,
                AgentState::Paused,
                reason,
                None,
                None,
                correlation_id,
            ) {
                Ok(paused) => paused,
                Err(error) => {
                    unhold();
                    return Err(error);
                }
            }
        };
        self.flush();
        Ok(PauseRequest::Paused(updated))
    }

    /// The user's resume. Under the mutation lock: `PAUSED → READY`, and only
    /// once `READY` is stored does `release` give the session back, so a
    /// failed write leaves the Agent `PAUSED` and still held. `READY` is
    /// `NotPaused` (idempotent); any other state is `agent.state_conflict`.
    /// `release` runs under the lock with the rules of `hold`.
    pub fn request_resume(
        &self,
        agent_id: &AgentId,
        reason: &str,
        correlation_id: &CorrelationId,
        release: impl FnOnce(),
    ) -> Result<ResumeRequest, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            match current.state() {
                AgentState::Paused => {}
                AgentState::Ready => return Ok(ResumeRequest::NotPaused(current)),
                _ => return Err(cannot_resume(&current, correlation_id)),
            }
            let ready = self.apply(
                current,
                AgentState::Ready,
                reason,
                None,
                None,
                correlation_id,
            )?;
            release();
            ready
        };
        self.flush();
        Ok(ResumeRequest::Resumed(updated))
    }

    /// The Orchestrator gives the Agent the attempt `execution_id` (TODO 8.4).
    /// Under the mutation lock: only a `READY` Agent is taken, anything else
    /// is `agent.state_conflict`; `bind` then ties the attempt to the Agent's
    /// Session (and may refuse, e.g. while a turn runs), and only then
    /// `READY → BUSY` is stored with the execution. Same rules as `admit` of
    /// [`Self::request_start`] for what `bind` may do. If storing `BUSY` fails
    /// after `bind` succeeded, the caller must undo the binding.
    pub fn request_busy(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        reason: &str,
        correlation_id: &CorrelationId,
        bind: impl FnOnce(&Agent) -> Result<(), CortexError>,
    ) -> Result<Agent, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            if current.state() != AgentState::Ready {
                return Err(not_available(&current, correlation_id));
            }
            bind(&current)?;
            self.apply(
                current,
                AgentState::Busy,
                reason,
                None,
                Some(execution_id.clone()),
                correlation_id,
            )?
        };
        self.flush();
        Ok(updated)
    }

    /// `BUSY → READY` once the attempt `execution_id` no longer needs the
    /// Agent, applied only if the Agent is still `BUSY` with that attempt and
    /// `idle` agrees (its Session has no turn of the attempt running). Only
    /// once `READY` is stored does `detach` drop the Session's binding, so a
    /// failed write leaves the Agent `BUSY` and still bound, and a later
    /// release can succeed. Both run under the mutation lock with the rules
    /// of `admit`. `Ok(None)` means nothing changed: the Agent left `BUSY`
    /// another way, hosts another attempt, or a turn still runs.
    pub fn release_execution(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        reason: &str,
        correlation_id: &CorrelationId,
        idle: impl FnOnce() -> bool,
        detach: impl FnOnce(),
    ) -> Result<Option<Agent>, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            if current.state() != AgentState::Busy
                || current.current_execution_id() != Some(execution_id)
                || !idle()
            {
                return Ok(None);
            }
            let ready = self.apply(
                current,
                AgentState::Ready,
                reason,
                None,
                None,
                correlation_id,
            )?;
            detach();
            ready
        };
        self.flush();
        Ok(Some(updated))
    }

    /// A transition caused by a runtime fact (Plan §9.1.4), applied only if
    /// the Agent is still in `from`. `Ok(None)` means a concurrent command
    /// already moved it and the fact lost the race: nothing changes. `failure`
    /// is the cause of entering `FAILED`/`CRASHED` and must be given exactly
    /// then.
    pub fn transition_from(
        &self,
        agent_id: &AgentId,
        from: AgentState,
        to: AgentState,
        reason: &str,
        failure: Option<AgentFailure>,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Agent>, CortexError> {
        self.transition_if(
            agent_id,
            |current| current.state() == from,
            to,
            reason,
            failure,
            correlation_id,
        )
    }

    /// Like [`Self::transition_from`], applied only if `applies` holds for the
    /// stored Agent. `applies` runs under the mutation lock, so a fact of one
    /// Session can be fenced by it (the session still being the Agent's
    /// current one): Sessions only open under this lock (`request_start`), so
    /// no newer one appears between the check and the write. Same rules as
    /// `admit` for what `applies` may do.
    pub fn transition_if(
        &self,
        agent_id: &AgentId,
        applies: impl FnOnce(&Agent) -> bool,
        to: AgentState,
        reason: &str,
        failure: Option<AgentFailure>,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Agent>, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            if !applies(&current) {
                return Ok(None);
            }
            self.apply(current, to, reason, failure, None, correlation_id)?
        };
        self.flush();
        Ok(Some(updated))
    }

    /// Moves the Agent to `to` unconditionally, with a test failure cause for
    /// `FAILED`/`CRASHED` and the execution `test-execution` for `BUSY`, so a
    /// test can drive it into any state. An invalid request is an internal
    /// error: the state is untouched, nothing is stored and no event is
    /// published.
    #[cfg(any(test, feature = "testing"))]
    pub fn transition(
        &self,
        agent_id: &AgentId,
        to: AgentState,
        reason: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        let updated = {
            let _guard = lock(&self.mutation);
            let current = self.get(agent_id, correlation_id)?;
            let failure = matches!(to, AgentState::Failed | AgentState::Crashed)
                .then(|| AgentFailure::from_error(&test_failure(correlation_id)));
            let execution =
                (to == AgentState::Busy).then(|| ExecutionId::from_string("test-execution"));
            self.apply(current, to, reason, failure, execution, correlation_id)?
        };
        self.flush();
        Ok(updated)
    }

    /// Validates and stores `current → to` and queues its events. The caller
    /// holds `mutation` and flushes the outbox after releasing it. `execution`
    /// is given exactly when entering `BUSY`; the events of a transition into
    /// or out of `BUSY` name the execution.
    fn apply(
        &self,
        current: Agent,
        to: AgentState,
        reason: &str,
        failure: Option<AgentFailure>,
        execution: Option<ExecutionId>,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        let from = current.state();
        let next = from
            .transition_to(to)
            .map_err(|invalid| invalid.into_internal_error(correlation_id))?;
        let needs_failure = matches!(next, AgentState::Failed | AgentState::Crashed);
        if needs_failure != failure.is_some() {
            return Err(CortexError::new(
                "agent.invalid_failure_cause",
                ErrorCategory::Internal,
                format!(
                    "Entering {} requires a failure cause exactly for FAILED and CRASHED",
                    next.as_str()
                ),
                correlation_id,
            ));
        }
        if (next == AgentState::Busy) != execution.is_some() {
            return Err(CortexError::new(
                "agent.invalid_execution",
                ErrorCategory::Internal,
                format!(
                    "Entering {} requires an execution exactly for BUSY",
                    next.as_str()
                ),
                correlation_id,
            ));
        }
        let hosted = execution
            .as_ref()
            .or(current.current_execution_id())
            .map(|execution_id| execution_id.as_str().to_owned());
        let updated = current.with_state(next, failure, execution, self.clock.now());
        self.agents.update(&updated, correlation_id)?;
        let now = updated.updated_at();
        let mut payload = json!({
            "agent_id": updated.agent_id().as_str(),
            "from": from.as_str(),
            "to": to.as_str(),
            "reason": reason,
        });
        if let Some(failure) = updated.last_failure() {
            payload["failure_code"] = json!(failure.code());
        }
        if let Some(execution_id) = hosted {
            payload["execution_id"] = json!(execution_id);
        }
        self.enqueue(
            event_types::AGENT_STATE_CHANGED,
            now,
            correlation_id,
            payload.clone(),
        );
        self.enqueue(agent_state_event_type(to), now, correlation_id, payload);
        Ok(updated)
    }

    fn flush(&self) {
        self.outbox.flush(self.events.as_ref());
    }

    /// Queues an event of the mutation in progress: the caller holds `mutation`
    /// and the write has succeeded.
    fn enqueue(
        &self,
        event_type: &'static str,
        timestamp: Timestamp,
        correlation_id: &CorrelationId,
        payload: Value,
    ) {
        self.outbox.push(Event {
            event_id: EventId::generate(self.ids.as_ref()),
            event_type,
            timestamp,
            source: SOURCE,
            correlation_id: correlation_id.clone(),
            payload,
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(any(test, feature = "testing"))]
fn test_failure(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "test.failure",
        ErrorCategory::Internal,
        "Failure injected by a test",
        correlation_id,
    )
}

fn state_conflict(agent: &Agent, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!(
            "Agent \"{}\" ({}) is {} and cannot be started",
            agent.display_name(),
            agent.agent_id(),
            agent.state().as_str(),
        ),
        correlation_id,
    )
    .with_remediation(if agent.state() == AgentState::Paused {
        "Resume the agent, or stop it and start it again."
    } else {
        "Wait until the agent stops, then start it again."
    })
}

/// A pause of an Agent that is not `READY`.
fn cannot_pause(agent: &Agent, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!(
            "Agent \"{}\" ({}) is {} and cannot be paused",
            agent.display_name(),
            agent.agent_id(),
            agent.state().as_str(),
        ),
        correlation_id,
    )
    .with_remediation(if agent.state() == AgentState::Busy {
        "The agent is working on a task: pause it once the task ends, or cancel the task."
    } else {
        "Only a READY agent can be paused."
    })
}

/// A pause of a `READY` Agent whose session is not idle.
fn replying(agent: &Agent, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!(
            "Agent \"{}\" ({}) is replying and cannot be paused",
            agent.display_name(),
            agent.agent_id(),
        ),
        correlation_id,
    )
    .with_remediation("Pause it once the reply ends, or interrupt the reply first.")
}

/// A resume of an Agent that is neither `PAUSED` nor `READY`.
fn cannot_resume(agent: &Agent, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!(
            "Agent \"{}\" ({}) is {} and cannot be resumed",
            agent.display_name(),
            agent.agent_id(),
            agent.state().as_str(),
        ),
        correlation_id,
    )
    .with_remediation("Only a PAUSED agent can be resumed.")
}

/// The Orchestrator asked for an Agent that is not `READY`.
fn not_available(agent: &Agent, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!(
            "Agent \"{}\" ({}) is {} and cannot take a task",
            agent.display_name(),
            agent.agent_id(),
            agent.state().as_str(),
        ),
        correlation_id,
    )
    .with_remediation("Start the agent and wait until it is READY.")
}

fn refuse_while_live(
    agent: &Agent,
    action: &str,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    if !agent.state().has_live_session() {
        return Ok(());
    }
    Err(CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!(
            "Agent \"{}\" ({}) is {} and cannot be {action}",
            agent.display_name(),
            agent.agent_id(),
            agent.state().as_str(),
        ),
        correlation_id,
    )
    .with_remediation("Stop the agent first."))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::sync::{OnceLock, Weak};
    use std::thread;
    use std::time::Duration;

    use super::*;
    use crate::event::EventSubscriber;
    use crate::event::Subscription;
    use crate::ids::{ProjectId, RuntimeId};
    use crate::testing::{FakeClock, InMemoryAgentRepository, RecordingEventBus, SequentialIds};

    const ALL_STATES: [AgentState; 9] = [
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

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn failure(code: &'static str) -> AgentFailure {
        AgentFailure::from_error(&CortexError::new(
            code,
            ErrorCategory::Integration,
            "it broke",
            &cid(),
        ))
    }

    /// The cause an Agent seeded in `state` carries.
    fn failure_for(state: AgentState) -> Option<AgentFailure> {
        matches!(state, AgentState::Failed | AgentState::Crashed).then(|| failure("seed.failure"))
    }

    fn execution_for(state: AgentState) -> Option<ExecutionId> {
        (state == AgentState::Busy).then(|| ExecutionId::from_string("seed-execution"))
    }

    fn draft(name: &str) -> AgentDraft {
        AgentDraft {
            display_name: DisplayName::try_from(name.to_owned()).unwrap(),
            project_id: ProjectId::from_string("project-1"),
            runtime_id: RuntimeId::parse("test-runtime", &cid()).unwrap(),
            config: AgentConfig::parse(BTreeMap::new(), &cid()).unwrap(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        }
    }

    struct Fixture {
        manager: AgentManager,
        repository: Arc<InMemoryAgentRepository>,
        bus: Arc<RecordingEventBus>,
        clock: Arc<FakeClock>,
    }

    impl Fixture {
        fn new() -> Self {
            let repository = Arc::new(InMemoryAgentRepository::new());
            let bus = Arc::new(RecordingEventBus::new());
            let clock = Arc::new(FakeClock::new(1_000));
            let manager = AgentManager::new(
                repository.clone(),
                bus.clone(),
                clock.clone(),
                Arc::new(SequentialIds::new("id")),
            );
            Self {
                manager,
                repository,
                bus,
                clock,
            }
        }

        /// Stores an Agent that is already in `state`, without publishing.
        fn seed(&self, state: AgentState) -> Agent {
            let agent = Agent::create(
                AgentId::from_string("seeded"),
                draft("Seeded"),
                self.clock.now(),
            )
            .with_state(
                state,
                failure_for(state),
                execution_for(state),
                self.clock.now(),
            );
            self.repository.insert(&agent, &cid()).unwrap();
            agent
        }

        fn stored(&self, agent_id: &AgentId) -> Option<Agent> {
            self.repository.get(agent_id, &cid()).unwrap()
        }

        fn event_types(&self) -> Vec<&'static str> {
            self.bus.published().iter().map(|e| e.event_type).collect()
        }
    }

    #[test]
    fn create_stores_a_created_agent_and_publishes_only_agent_created() {
        let fixture = Fixture::new();
        let correlation_id = cid();

        let agent = fixture
            .manager
            .create(draft("Reviewer"), &correlation_id)
            .unwrap();

        assert_eq!(agent.state(), AgentState::Created);
        assert_eq!(agent.created_at(), Timestamp::from_unix_millis(1_000));
        assert_eq!(fixture.stored(agent.agent_id()), Some(agent.clone()));
        let events = fixture.bus.published();
        assert_eq!(events.len(), 1, "creating an agent must not start it");
        let event = &events[0];
        assert_eq!(event.event_type, "agent.created");
        assert_eq!(event.source, "AgentManager");
        assert_eq!(event.correlation_id, correlation_id);
        assert_eq!(event.timestamp, Timestamp::from_unix_millis(1_000));
        assert_ne!(event.event_id.as_str(), agent.agent_id().as_str());
        assert_eq!(
            event.payload,
            json!({
                "agent_id": agent.agent_id().as_str(),
                "project_id": "project-1",
                "runtime_id": "test-runtime",
                "display_name": "Reviewer",
            })
        );
    }

    #[test]
    fn list_returns_agents_in_creation_order() {
        let fixture = Fixture::new();
        let first = fixture.manager.create(draft("First"), &cid()).unwrap();
        let second = fixture.manager.create(draft("Second"), &cid()).unwrap();

        let listed = fixture.manager.list(&cid()).unwrap();

        assert_eq!(listed, [first, second]);
    }

    #[test]
    fn every_valid_transition_publishes_state_changed_then_the_specific_event() {
        for from in ALL_STATES {
            for to in ALL_STATES
                .into_iter()
                .filter(|to| from.transition_to(*to).is_ok())
            {
                let fixture = Fixture::new();
                let seeded = fixture.seed(from);
                fixture.clock.set(2_000);
                let correlation_id = cid();

                let updated = fixture
                    .manager
                    .transition(seeded.agent_id(), to, "because", &correlation_id)
                    .unwrap();

                assert_eq!(updated.state(), to, "{from:?} -> {to:?}");
                assert_eq!(updated.updated_at(), Timestamp::from_unix_millis(2_000));
                assert_eq!(fixture.stored(seeded.agent_id()), Some(updated.clone()));
                let events = fixture.bus.published();
                let types: Vec<_> = events.iter().map(|e| e.event_type).collect();
                assert_eq!(
                    types,
                    ["agent.state_changed", agent_state_event_type(to)],
                    "{from:?} -> {to:?}"
                );
                let mut payload = json!({
                    "agent_id": "seeded",
                    "from": from.as_str(),
                    "to": to.as_str(),
                    "reason": "because",
                });
                if matches!(to, AgentState::Failed | AgentState::Crashed) {
                    payload["failure_code"] = json!("test.failure");
                }
                if from == AgentState::Busy {
                    payload["execution_id"] = json!("seed-execution");
                    assert_eq!(
                        updated.current_execution_id(),
                        None,
                        "leaving BUSY clears it"
                    );
                } else if to == AgentState::Busy {
                    payload["execution_id"] = json!("test-execution");
                }
                for event in &events {
                    assert_eq!(event.source, "AgentManager");
                    assert_eq!(event.correlation_id, correlation_id);
                    assert_eq!(event.timestamp, Timestamp::from_unix_millis(2_000));
                    assert_eq!(event.payload, payload);
                }
                assert_ne!(events[0].event_id, events[1].event_id);
            }
        }
    }

    #[test]
    fn invalid_transitions_change_nothing_and_publish_nothing() {
        for from in ALL_STATES {
            for to in ALL_STATES
                .into_iter()
                .filter(|to| from.transition_to(*to).is_err())
            {
                let fixture = Fixture::new();
                let seeded = fixture.seed(from);
                fixture.clock.set(2_000);

                let error = fixture
                    .manager
                    .transition(seeded.agent_id(), to, "because", &cid())
                    .expect_err("transition must be refused");

                assert_eq!(
                    error.code(),
                    "state.invalid_transition",
                    "{from:?} -> {to:?}"
                );
                assert_eq!(error.category(), ErrorCategory::Internal);
                assert_eq!(
                    fixture.stored(seeded.agent_id()),
                    Some(seeded),
                    "{from:?} -> {to:?} must leave the stored agent, including updated_at, untouched"
                );
                assert!(fixture.bus.published().is_empty());
            }
        }
    }

    #[test]
    fn renaming_keeps_the_id_and_the_previous_snapshot_is_unchanged() {
        let fixture = Fixture::new();
        let created = fixture.manager.create(draft("Old name"), &cid()).unwrap();
        let before = created.clone();
        fixture.clock.set(5_000);

        let renamed = fixture
            .manager
            .update_definition(
                created.agent_id(),
                AgentDefinitionUpdate {
                    display_name: Some(DisplayName::try_from("New name".to_owned()).unwrap()),
                    config: None,
                    interaction: None,
                    role: None,
                },
                &cid(),
            )
            .unwrap();

        assert_eq!(renamed.agent_id(), before.agent_id());
        assert_eq!(renamed.display_name().as_str(), "New name");
        assert_eq!(renamed.updated_at(), Timestamp::from_unix_millis(5_000));
        assert_eq!(created, before, "a snapshot held by a caller never changes");
        assert_eq!(fixture.stored(before.agent_id()), Some(renamed));
        assert_eq!(fixture.event_types(), ["agent.created"]);
    }

    #[test]
    fn update_definition_is_allowed_only_without_a_live_session() {
        for state in ALL_STATES {
            let fixture = Fixture::new();
            let seeded = fixture.seed(state);
            let config = AgentConfig::parse(
                BTreeMap::from([("model".to_owned(), "x".to_owned())]),
                &cid(),
            )
            .unwrap();

            let result = fixture.manager.update_definition(
                seeded.agent_id(),
                AgentDefinitionUpdate {
                    display_name: None,
                    config: Some(config.clone()),
                    interaction: Some(InteractionMode::Terminal),
                    role: None,
                },
                &cid(),
            );

            if state.has_live_session() {
                let error = result.expect_err("must be refused while a session may be live");
                assert_eq!(error.code(), "agent.state_conflict", "{state:?}");
                assert_eq!(error.category(), ErrorCategory::User);
                assert!(error.message().contains("Seeded"), "{}", error.message());
                assert!(
                    error.message().contains(state.as_str()),
                    "{}",
                    error.message()
                );
                assert_eq!(error.remediation(), Some("Stop the agent first."));
                assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
            } else {
                let updated = result.unwrap();
                assert_eq!(updated.config(), &config, "{state:?}");
                assert_eq!(updated.interaction(), InteractionMode::Terminal);
            }
        }
    }

    #[test]
    fn remove_is_allowed_only_without_a_live_session_and_publishes_agent_removed() {
        for state in ALL_STATES {
            let fixture = Fixture::new();
            let seeded = fixture.seed(state);
            let correlation_id = cid();

            let result = fixture.manager.remove(seeded.agent_id(), &correlation_id);

            if state.has_live_session() {
                let error = result.expect_err("must be refused while a session may be live");
                assert_eq!(error.code(), "agent.state_conflict", "{state:?}");
                assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
                assert!(fixture.bus.published().is_empty());
            } else {
                result.unwrap();
                assert_eq!(fixture.stored(seeded.agent_id()), None, "{state:?}");
                let events = fixture.bus.published();
                assert_eq!(events.len(), 1);
                assert_eq!(events[0].event_type, "agent.removed");
                assert_eq!(events[0].correlation_id, correlation_id);
                assert_eq!(events[0].payload, json!({ "agent_id": "seeded" }));
            }
        }
    }

    #[test]
    fn after_removal_every_operation_reports_agent_not_found() {
        let fixture = Fixture::new();
        let agent = fixture.manager.create(draft("Gone"), &cid()).unwrap();
        fixture.manager.remove(agent.agent_id(), &cid()).unwrap();
        let id = agent.agent_id();

        let errors = [
            fixture.manager.get(id, &cid()).unwrap_err(),
            fixture
                .manager
                .update_definition(
                    id,
                    AgentDefinitionUpdate {
                        display_name: None,
                        config: None,
                        interaction: None,
                        role: None,
                    },
                    &cid(),
                )
                .unwrap_err(),
            fixture
                .manager
                .transition(id, AgentState::Starting, "start", &cid())
                .unwrap_err(),
            fixture.manager.remove(id, &cid()).unwrap_err(),
        ];

        for error in errors {
            assert_eq!(error.code(), "agent.not_found");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.remediation().is_some());
        }
        assert!(fixture.manager.list(&cid()).unwrap().is_empty());
        assert_eq!(fixture.event_types(), ["agent.created", "agent.removed"]);
    }

    #[test]
    fn a_failing_repository_returns_the_error_and_publishes_nothing() {
        let fixture = Fixture::new();
        fixture.repository.fail_writes(true);

        let error = fixture.manager.create(draft("Never"), &cid()).unwrap_err();
        assert_eq!(error.category(), ErrorCategory::Integration);
        assert!(fixture.manager.list(&cid()).unwrap().is_empty());
        assert!(fixture.bus.published().is_empty());

        fixture.repository.fail_writes(false);
        let seeded = fixture.seed(AgentState::Stopped);
        fixture.repository.fail_writes(true);
        let id = seeded.agent_id();

        let errors = [
            fixture
                .manager
                .transition(id, AgentState::Starting, "start", &cid())
                .unwrap_err(),
            fixture
                .manager
                .update_definition(
                    id,
                    AgentDefinitionUpdate {
                        display_name: Some(DisplayName::try_from("Other".to_owned()).unwrap()),
                        config: None,
                        interaction: None,
                        role: None,
                    },
                    &cid(),
                )
                .unwrap_err(),
            fixture.manager.remove(id, &cid()).unwrap_err(),
        ];

        for error in errors {
            assert_eq!(error.category(), ErrorCategory::Integration);
        }
        assert_eq!(fixture.stored(id), Some(seeded));
        assert!(fixture.bus.published().is_empty());
    }

    /// Repository whose reads are slow, so that read-check-write sequences that
    /// are not serialised by the manager overlap and are caught.
    struct SlowReads(InMemoryAgentRepository);

    impl AgentRepository for SlowReads {
        fn insert(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError> {
            self.0.insert(agent, correlation_id)
        }

        fn update(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError> {
            self.0.update(agent, correlation_id)
        }

        fn remove(
            &self,
            agent_id: &AgentId,
            correlation_id: &CorrelationId,
        ) -> Result<(), CortexError> {
            self.0.remove(agent_id, correlation_id)
        }

        fn get(
            &self,
            agent_id: &AgentId,
            correlation_id: &CorrelationId,
        ) -> Result<Option<Agent>, CortexError> {
            let agent = self.0.get(agent_id, correlation_id);
            thread::sleep(Duration::from_millis(20));
            agent
        }

        fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Agent>, CortexError> {
            self.0.list(correlation_id)
        }
    }

    #[test]
    fn concurrent_transitions_from_the_same_state_let_exactly_one_win() {
        let repository = Arc::new(SlowReads(InMemoryAgentRepository::new()));
        let bus = Arc::new(RecordingEventBus::new());
        let manager = AgentManager::new(
            repository.clone(),
            bus.clone(),
            Arc::new(FakeClock::new(1_000)),
            Arc::new(SequentialIds::new("id")),
        );
        let agent_id = AgentId::from_string("seeded");
        let seeded = Agent::create(
            agent_id.clone(),
            draft("Seeded"),
            Timestamp::from_unix_millis(1_000),
        );
        repository.insert(&seeded, &cid()).unwrap();

        let results: Vec<_> = thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        manager.transition(&agent_id, AgentState::Starting, "race", &cid())
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        for error in results.iter().filter_map(|r| r.as_ref().err()) {
            assert_eq!(error.code(), "state.invalid_transition");
        }
        let stored = repository.get(&agent_id, &cid()).unwrap().unwrap();
        assert_eq!(stored.state(), AgentState::Starting);
        let types: Vec<_> = bus.published().iter().map(|e| e.event_type).collect();
        assert_eq!(types, ["agent.state_changed", "agent.starting"]);
    }

    /// Bus that, on the first event of type `trigger`, calls back into the
    /// manager the way a subscriber would: with a mutation, which needs the
    /// manager's lock.
    struct ReentrantBus {
        trigger: &'static str,
        fired: AtomicBool,
        manager: OnceLock<Weak<AgentManager>>,
        events: RecordingEventBus,
    }

    impl ReentrantBus {
        fn new(trigger: &'static str) -> Self {
            Self {
                trigger,
                fired: AtomicBool::new(false),
                manager: OnceLock::new(),
                events: RecordingEventBus::new(),
            }
        }
    }

    impl EventBusPort for ReentrantBus {
        fn publish(&self, event: Event) {
            let reenter =
                event.event_type == self.trigger && !self.fired.swap(true, Ordering::SeqCst);
            let agent_id = AgentId::from_string(event.payload["agent_id"].as_str().unwrap());
            let correlation_id = event.correlation_id.clone();
            self.events.publish(event);
            if reenter {
                let manager = self.manager.get().unwrap().upgrade().unwrap();
                manager
                    .transition(&agent_id, AgentState::Ready, "reentrant", &correlation_id)
                    .unwrap();
            }
        }

        fn subscribe(&self, _subscriber: Arc<dyn EventSubscriber>) -> Subscription {
            unimplemented!("not needed by this test")
        }
    }

    /// Starts the Agent while a subscriber of the first event of type `trigger`
    /// moves it to `READY` from inside the delivery, and checks that nothing
    /// deadlocks and that the events still arrive in commit order.
    fn assert_reentrant_changes_are_delivered_in_commit_order(trigger: &'static str) {
        let bus = Arc::new(ReentrantBus::new(trigger));
        let manager = Arc::new(AgentManager::new(
            Arc::new(InMemoryAgentRepository::new()),
            bus.clone(),
            Arc::new(FakeClock::new(1_000)),
            Arc::new(SequentialIds::new("id")),
        ));
        bus.manager.set(Arc::downgrade(&manager)).unwrap();
        let agent = manager.create(draft("Reentrant"), &cid()).unwrap();
        let (done, finished) = mpsc::channel();
        let worker = Arc::clone(&manager);
        let agent_id = agent.agent_id().clone();
        thread::spawn(move || {
            let result = worker.transition(&agent_id, AgentState::Starting, "start", &cid());
            done.send(result).unwrap();
        });

        finished
            .recv_timeout(Duration::from_secs(10))
            .expect("transition deadlocked while a subscriber re-entered the manager")
            .unwrap();

        let stored = manager.get(agent.agent_id(), &cid()).unwrap();
        assert_eq!(stored.state(), AgentState::Ready);
        let types: Vec<_> = bus
            .events
            .published()
            .iter()
            .map(|e| e.event_type)
            .collect();
        assert_eq!(
            types,
            [
                "agent.created",
                "agent.state_changed",
                "agent.starting",
                "agent.state_changed",
                "agent.ready"
            ],
            "re-entering on {trigger}"
        );
    }

    #[test]
    fn a_subscriber_can_call_back_into_the_manager_without_deadlocking() {
        assert_reentrant_changes_are_delivered_in_commit_order(event_types::AGENT_STARTING);
    }

    #[test]
    fn a_subscriber_calling_back_during_the_first_event_of_a_change_keeps_commit_order() {
        assert_reentrant_changes_are_delivered_in_commit_order(event_types::AGENT_STATE_CHANGED);
    }

    const GATE_TIMEOUT: Duration = Duration::from_secs(10);

    /// Meeting point that holds the first caller of `pass` until the test,
    /// told that it arrived, calls `open`. Later callers go straight through.
    struct Gate {
        link: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    }

    struct GateControl {
        reached: mpsc::Receiver<()>,
        open: mpsc::Sender<()>,
    }

    impl Gate {
        fn new() -> (Self, GateControl) {
            let (reached_tx, reached) = mpsc::channel();
            let (open, open_rx) = mpsc::channel();
            let gate = Self {
                link: Mutex::new(Some((reached_tx, open_rx))),
            };
            (gate, GateControl { reached, open })
        }

        fn pass(&self) {
            let link = lock(&self.link).take();
            if let Some((reached, open)) = link {
                let _ = reached.send(());
                let _ = open.recv_timeout(GATE_TIMEOUT);
            }
        }
    }

    impl GateControl {
        fn wait_until_reached(&self) {
            self.reached
                .recv_timeout(GATE_TIMEOUT)
                .expect("the code under test never reached the gate");
        }

        fn open(&self) {
            let _ = self.open.send(());
        }
    }

    /// Bus that holds the first `agent.state_changed` back before recording
    /// it, like a slow subscriber: that delivery is in flight at the gate.
    struct GateBus {
        events: RecordingEventBus,
        gate: Gate,
    }

    impl EventBusPort for GateBus {
        fn publish(&self, event: Event) {
            if event.event_type == event_types::AGENT_STATE_CHANGED {
                self.gate.pass();
            }
            self.events.publish(event);
        }

        fn subscribe(&self, _subscriber: Arc<dyn EventSubscriber>) -> Subscription {
            unimplemented!("not needed by this test")
        }
    }

    /// Repository that stops right after storing the first Agent: the window
    /// between a commit and the queuing of its events.
    struct GatedInsert {
        stored: InMemoryAgentRepository,
        gate: Gate,
    }

    impl AgentRepository for GatedInsert {
        fn insert(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError> {
            self.stored.insert(agent, correlation_id)?;
            self.gate.pass();
            Ok(())
        }

        fn update(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError> {
            self.stored.update(agent, correlation_id)
        }

        fn remove(
            &self,
            agent_id: &AgentId,
            correlation_id: &CorrelationId,
        ) -> Result<(), CortexError> {
            self.stored.remove(agent_id, correlation_id)
        }

        fn get(
            &self,
            agent_id: &AgentId,
            correlation_id: &CorrelationId,
        ) -> Result<Option<Agent>, CortexError> {
            self.stored.get(agent_id, correlation_id)
        }

        fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Agent>, CortexError> {
            self.stored.list(correlation_id)
        }
    }

    fn shared_manager(
        agents: Arc<dyn AgentRepository>,
        events: Arc<dyn EventBusPort>,
    ) -> Arc<AgentManager> {
        Arc::new(AgentManager::new(
            agents,
            events,
            Arc::new(FakeClock::new(1_000)),
            Arc::new(SequentialIds::new("id")),
        ))
    }

    #[test]
    fn events_arrive_in_commit_order_when_a_later_change_commits_during_a_delivery() {
        let (gate, control) = Gate::new();
        let bus = Arc::new(GateBus {
            events: RecordingEventBus::new(),
            gate,
        });
        let manager = shared_manager(Arc::new(InMemoryAgentRepository::new()), bus.clone());
        let agent_id = manager
            .create(draft("Ordered"), &cid())
            .unwrap()
            .agent_id()
            .clone();
        let starting = thread::spawn({
            let (manager, agent_id) = (Arc::clone(&manager), agent_id.clone());
            move || manager.transition(&agent_id, AgentState::Starting, "start", &cid())
        });
        control.wait_until_reached();

        manager
            .transition(&agent_id, AgentState::Ready, "ready", &cid())
            .unwrap();
        control.open();
        starting.join().unwrap().unwrap();

        assert_eq!(
            manager.get(&agent_id, &cid()).unwrap().state(),
            AgentState::Ready
        );
        let types: Vec<_> = bus
            .events
            .published()
            .iter()
            .map(|e| e.event_type)
            .collect();
        assert_eq!(
            types,
            [
                "agent.created",
                "agent.state_changed",
                "agent.starting",
                "agent.state_changed",
                "agent.ready"
            ]
        );
    }

    #[test]
    fn a_removal_cannot_overtake_the_creation_of_the_same_agent() {
        let (gate, control) = Gate::new();
        let repository = Arc::new(GatedInsert {
            stored: InMemoryAgentRepository::new(),
            gate,
        });
        let bus = Arc::new(RecordingEventBus::new());
        let manager = shared_manager(repository.clone(), bus.clone());
        let creating = thread::spawn({
            let manager = Arc::clone(&manager);
            move || manager.create(draft("Short-lived"), &cid())
        });
        control.wait_until_reached();
        let agent_id = repository.list(&cid()).unwrap()[0].agent_id().clone();
        let (removed, removal_finished) = mpsc::channel();
        let removing = thread::spawn({
            let manager = Arc::clone(&manager);
            move || {
                let result = manager.remove(&agent_id, &cid());
                let _ = removed.send(());
                result
            }
        });

        // A removal that finishes while the creation is still between its
        // write and its events has overtaken it.
        let _ = removal_finished.recv_timeout(Duration::from_millis(200));
        control.open();
        creating.join().unwrap().unwrap();
        removing.join().unwrap().unwrap();

        let types: Vec<_> = bus.published().iter().map(|e| e.event_type).collect();
        assert_eq!(types, ["agent.created", "agent.removed"]);
    }

    /// Bus whose first delivery panics, which `publish` must not do.
    struct PanicsOnFirstEvent {
        armed: AtomicBool,
        events: RecordingEventBus,
    }

    impl EventBusPort for PanicsOnFirstEvent {
        fn publish(&self, event: Event) {
            assert!(!self.armed.swap(false, Ordering::SeqCst), "bus exploded");
            self.events.publish(event);
        }

        fn subscribe(&self, _subscriber: Arc<dyn EventSubscriber>) -> Subscription {
            unimplemented!("not needed by this test")
        }
    }

    #[test]
    fn a_panic_during_delivery_does_not_stop_later_events_from_being_delivered() {
        let bus = Arc::new(PanicsOnFirstEvent {
            armed: AtomicBool::new(true),
            events: RecordingEventBus::new(),
        });
        let manager = shared_manager(Arc::new(InMemoryAgentRepository::new()), bus.clone());

        let first = catch_unwind(AssertUnwindSafe(|| {
            let _ = manager.create(draft("First"), &cid());
        }));
        let second = manager.create(draft("Second"), &cid()).unwrap();

        assert!(first.is_err(), "the panic of the bus reaches the caller");
        let delivered = bus.events.published();
        assert_eq!(delivered.len(), 1);
        assert_eq!(
            delivered[0].payload["agent_id"],
            json!(second.agent_id().as_str())
        );
    }

    const STARTABLE: [AgentState; 4] = [
        AgentState::Created,
        AgentState::Stopped,
        AgentState::Failed,
        AgentState::Crashed,
    ];

    /// Start is idempotent on an active Agent (`admit` is not even asked) and a
    /// conflict only while it stops; otherwise it admits, then moves to
    /// `STARTING`.
    #[test]
    fn a_start_admits_from_a_resting_state_is_idempotent_when_active_and_conflicts_when_stopping() {
        for from in ALL_STATES {
            let fixture = Fixture::new();
            let seeded = fixture.seed(from);
            let mut admitted = 0;

            let result = fixture
                .manager
                .request_start(seeded.agent_id(), "user", &cid(), || {
                    admitted += 1;
                    Ok(())
                });

            if STARTABLE.contains(&from) {
                let StartRequest::Admitted(updated) = result.unwrap() else {
                    panic!("{from:?} is startable");
                };
                assert_eq!(updated.state(), AgentState::Starting, "{from:?}");
                assert_eq!(
                    updated.last_failure(),
                    None,
                    "a new cycle forgets the cause"
                );
                assert_eq!(admitted, 1);
                assert_eq!(fixture.stored(seeded.agent_id()), Some(updated));
                assert_eq!(
                    fixture.event_types(),
                    ["agent.state_changed", "agent.starting"]
                );
            } else if matches!(
                from,
                AgentState::Starting | AgentState::Ready | AgentState::Busy
            ) {
                assert_eq!(result.unwrap(), StartRequest::AlreadyActive(seeded.clone()));
                assert_eq!(admitted, 0, "an active agent admits nothing");
                assert!(fixture.bus.published().is_empty());
            } else {
                // STOPPING, or PAUSED, which is resumed rather than started.
                let error = result.expect_err("the agent is stopping or paused");
                assert_eq!(error.code(), "agent.state_conflict");
                assert_eq!(error.category(), ErrorCategory::User);
                assert!(error.message().contains(from.as_str()));
                let remediation = error.remediation().expect("a way out");
                assert_eq!(
                    remediation.contains("Resume"),
                    from == AgentState::Paused,
                    "{from:?}: {remediation}"
                );
                assert_eq!(admitted, 0);
                assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
                assert!(fixture.bus.published().is_empty());
            }
        }
    }

    #[test]
    fn a_refused_admission_leaves_the_agent_untouched_and_a_failed_store_after_it_is_reported() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Crashed);

        let refused = fixture
            .manager
            .request_start(seeded.agent_id(), "user", &cid(), || {
                Err(CortexError::new(
                    "resource.limit_reached",
                    ErrorCategory::User,
                    "full",
                    &cid(),
                ))
            })
            .unwrap_err();

        assert_eq!(refused.code(), "resource.limit_reached");
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded.clone()));
        assert!(fixture.bus.published().is_empty());

        fixture.repository.fail_writes(true);
        let mut admitted = false;
        let unstored = fixture
            .manager
            .request_start(seeded.agent_id(), "user", &cid(), || {
                admitted = true;
                Ok(())
            })
            .unwrap_err();
        assert_eq!(unstored.code(), "storage.write_failed");
        assert!(admitted, "the caller must undo what admit did");
        fixture.repository.fail_writes(false);
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
    }

    #[test]
    fn concurrent_starts_of_one_agent_admit_exactly_one() {
        const THREADS: usize = 8;
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Stopped);
        let barrier = std::sync::Barrier::new(THREADS);
        let admitted = std::sync::atomic::AtomicUsize::new(0);

        let results: Vec<_> = thread::scope(|scope| {
            let starts: Vec<_> = (0..THREADS)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        fixture
                            .manager
                            .request_start(seeded.agent_id(), "user", &cid(), || {
                                admitted.fetch_add(1, Ordering::SeqCst);
                                Ok(())
                            })
                            .unwrap()
                    })
                })
                .collect();
            starts
                .into_iter()
                .map(|start| start.join().unwrap())
                .collect()
        });

        assert_eq!(admitted.load(Ordering::SeqCst), 1);
        assert_eq!(
            results
                .iter()
                .filter(|result| matches!(result, StartRequest::Admitted(_)))
                .count(),
            1
        );
        assert_eq!(
            fixture.event_types(),
            ["agent.state_changed", "agent.starting"]
        );
    }

    /// Stop moves an active Agent, leaves one that is already stopping to its
    /// owner and is harmless on a resting one.
    #[test]
    fn a_stop_moves_an_active_agent_and_changes_nothing_otherwise() {
        for from in ALL_STATES {
            let fixture = Fixture::new();
            let seeded = fixture.seed(from);

            let result = fixture
                .manager
                .request_stop(seeded.agent_id(), "user", &cid())
                .unwrap();

            match from {
                AgentState::Starting
                | AgentState::Ready
                | AgentState::Busy
                | AgentState::Paused => {
                    let StopRequest::Stopping(updated) = result else {
                        panic!("{from:?} is stopped by this call");
                    };
                    assert_eq!(updated.state(), AgentState::Stopping);
                    assert_eq!(updated.current_execution_id(), None);
                    assert_eq!(fixture.stored(seeded.agent_id()), Some(updated));
                    assert_eq!(
                        fixture.event_types(),
                        ["agent.state_changed", "agent.stopping"]
                    );
                }
                AgentState::Stopping => {
                    assert_eq!(result, StopRequest::AlreadyStopping(seeded.clone()));
                    assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
                    assert!(fixture.bus.published().is_empty());
                }
                _ => {
                    assert_eq!(result, StopRequest::Inactive(seeded.clone()), "{from:?}");
                    assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
                    assert!(fixture.bus.published().is_empty());
                }
            }
        }
    }

    /// ADR 0035: only a `READY` Agent is held; `PAUSED` is idempotent; every
    /// other state is refused, and nothing is claimed, stored or published
    /// unless the pause happens.
    #[test]
    fn a_pause_holds_a_ready_agent_is_idempotent_when_paused_and_refused_in_every_other_state() {
        for from in ALL_STATES {
            let fixture = Fixture::new();
            let seeded = fixture.seed(from);
            let mut holds = 0;
            let mut unholds = 0;

            let result = fixture.manager.request_pause(
                seeded.agent_id(),
                "user",
                &cid(),
                || {
                    holds += 1;
                    true
                },
                || unholds += 1,
            );

            match from {
                AgentState::Ready => {
                    let PauseRequest::Paused(updated) = result.unwrap() else {
                        panic!("READY is paused by this call");
                    };
                    assert_eq!(updated.state(), AgentState::Paused);
                    assert_eq!(updated.current_execution_id(), None);
                    assert_eq!((holds, unholds), (1, 0));
                    assert_eq!(fixture.stored(seeded.agent_id()), Some(updated));
                    assert_eq!(
                        fixture.event_types(),
                        ["agent.state_changed", "agent.paused"]
                    );
                }
                AgentState::Paused => {
                    assert_eq!(result.unwrap(), PauseRequest::AlreadyPaused(seeded.clone()));
                    assert_eq!((holds, unholds), (0, 0), "a paused agent claims nothing");
                    assert!(fixture.bus.published().is_empty());
                }
                _ => {
                    let error = result.expect_err("only READY is paused");
                    assert_eq!(error.code(), "agent.state_conflict", "{from:?}");
                    assert_eq!(error.category(), ErrorCategory::User);
                    assert!(error.message().contains(from.as_str()));
                    assert!(error.remediation().is_some());
                    assert_eq!((holds, unholds), (0, 0), "{from:?}");
                    assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
                    assert!(fixture.bus.published().is_empty());
                }
            }
        }
    }

    #[test]
    fn a_pause_is_refused_while_the_session_is_not_idle_and_changes_nothing() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Ready);
        let mut unholds = 0;

        let error = fixture
            .manager
            .request_pause(seeded.agent_id(), "user", &cid(), || false, || unholds += 1)
            .expect_err("a reply is running");

        assert_eq!(error.code(), "agent.state_conflict");
        assert!(error.message().contains("replying"), "{}", error.message());
        assert_eq!(unholds, 0, "nothing was claimed, so nothing is given back");
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
        assert!(fixture.bus.published().is_empty());
    }

    #[test]
    fn a_pause_that_cannot_be_stored_gives_the_hold_back_and_leaves_the_agent_ready() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Ready);
        fixture.repository.fail_writes(true);
        let mut unholds = 0;

        let error = fixture
            .manager
            .request_pause(seeded.agent_id(), "user", &cid(), || true, || unholds += 1)
            .unwrap_err();

        assert_eq!(error.code(), "storage.write_failed");
        assert_eq!(unholds, 1, "the session is usable again");
        fixture.repository.fail_writes(false);
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
        assert!(fixture.bus.published().is_empty());
    }

    #[test]
    fn a_resume_returns_a_paused_agent_to_ready_and_releases_its_session_after_the_write() {
        for from in ALL_STATES {
            let fixture = Fixture::new();
            let seeded = fixture.seed(from);
            let mut released = 0;

            let result = fixture
                .manager
                .request_resume(seeded.agent_id(), "user", &cid(), || released += 1);

            match from {
                AgentState::Paused => {
                    let ResumeRequest::Resumed(updated) = result.unwrap() else {
                        panic!("PAUSED is resumed by this call");
                    };
                    assert_eq!(updated.state(), AgentState::Ready);
                    assert_eq!(released, 1);
                    assert_eq!(fixture.stored(seeded.agent_id()), Some(updated));
                    assert_eq!(
                        fixture.event_types(),
                        ["agent.state_changed", "agent.ready"]
                    );
                }
                AgentState::Ready => {
                    assert_eq!(result.unwrap(), ResumeRequest::NotPaused(seeded.clone()));
                    assert_eq!(released, 0);
                    assert!(fixture.bus.published().is_empty());
                }
                _ => {
                    let error = result.expect_err("only PAUSED is resumed");
                    assert_eq!(error.code(), "agent.state_conflict", "{from:?}");
                    assert_eq!(released, 0);
                    assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
                    assert!(fixture.bus.published().is_empty());
                }
            }
        }
    }

    #[test]
    fn a_resume_that_cannot_be_stored_keeps_the_agent_paused_and_held() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Paused);
        fixture.repository.fail_writes(true);
        let mut released = 0;

        let error = fixture
            .manager
            .request_resume(seeded.agent_id(), "user", &cid(), || released += 1)
            .unwrap_err();

        assert_eq!(error.code(), "storage.write_failed");
        assert_eq!(released, 0, "the session stays held while PAUSED stands");
        fixture.repository.fail_writes(false);
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
    }

    /// A paused Agent keeps its process and session: it is stopped (or
    /// restarted) like a live one, and nothing that needs it free binds to it.
    #[test]
    fn a_paused_agent_takes_no_task_and_cannot_be_started_edited_or_removed() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Paused);
        let id = &seeded.agent_id().clone();

        let busy = fixture
            .manager
            .request_busy(
                id,
                &ExecutionId::from_string("exec-1"),
                "task",
                &cid(),
                |_| Ok(()),
            )
            .expect_err("a paused agent takes no task");
        assert_eq!(busy.code(), "agent.state_conflict");

        let started = fixture
            .manager
            .request_start(id, "user", &cid(), || Ok(()))
            .expect_err("a paused agent is resumed, not started");
        assert_eq!(started.code(), "agent.state_conflict");

        for refused in [
            fixture
                .manager
                .update_definition(
                    id,
                    AgentDefinitionUpdate {
                        display_name: None,
                        config: None,
                        interaction: None,
                        role: Some(AgentRole::Orchestrator),
                    },
                    &cid(),
                )
                .map(|_| ()),
            fixture.manager.remove(id, &cid()),
        ] {
            let error = refused.expect_err("a live session blocks it");
            assert_eq!(error.code(), "agent.state_conflict");
        }
        assert_eq!(fixture.stored(id), Some(seeded));

        let StopRequest::Stopping(stopping) =
            fixture.manager.request_stop(id, "user", &cid()).unwrap()
        else {
            panic!("a paused agent is stopped");
        };
        assert_eq!(stopping.state(), AgentState::Stopping);
    }

    #[test]
    fn a_runtime_fact_can_crash_a_paused_agent() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Paused);

        let crashed = fixture
            .manager
            .transition_from(
                seeded.agent_id(),
                AgentState::Paused,
                AgentState::Crashed,
                "runtime process ended",
                Some(failure("runtime.exited_unexpectedly")),
                &cid(),
            )
            .unwrap()
            .expect("the agent was still paused");

        assert_eq!(crashed.state(), AgentState::Crashed);
        assert_eq!(
            crashed.last_failure().map(AgentFailure::code),
            Some("runtime.exited_unexpectedly")
        );
    }

    #[test]
    fn a_runtime_fact_applies_only_while_the_agent_is_still_where_it_expects() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Stopping);

        let lost = fixture
            .manager
            .transition_from(
                seeded.agent_id(),
                AgentState::Starting,
                AgentState::Ready,
                "runtime ready",
                None,
                &cid(),
            )
            .unwrap();

        assert_eq!(lost, None, "a concurrent stop won");
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded.clone()));
        assert!(fixture.bus.published().is_empty());

        let stopped = fixture
            .manager
            .transition_from(
                seeded.agent_id(),
                AgentState::Stopping,
                AgentState::Stopped,
                "stopped",
                None,
                &cid(),
            )
            .unwrap()
            .unwrap();
        assert_eq!(stopped.state(), AgentState::Stopped);
        assert_eq!(
            fixture.event_types(),
            ["agent.state_changed", "agent.stopped"]
        );
    }

    #[test]
    fn entering_failed_or_crashed_persists_the_cause_until_the_next_start() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Ready);
        let cause = failure("runtime.exited_unexpectedly");

        let crashed = fixture
            .manager
            .transition_from(
                seeded.agent_id(),
                AgentState::Ready,
                AgentState::Crashed,
                "process exited",
                Some(cause.clone()),
                &cid(),
            )
            .unwrap()
            .unwrap();

        assert_eq!(crashed.last_failure(), Some(&cause));
        assert_eq!(fixture.stored(seeded.agent_id()), Some(crashed));
        let events = fixture.bus.published();
        assert_eq!(
            events[1].payload["failure_code"],
            json!("runtime.exited_unexpectedly")
        );

        let StartRequest::Admitted(restarted) = fixture
            .manager
            .request_start(seeded.agent_id(), "start", &cid(), || Ok(()))
            .unwrap()
        else {
            panic!("a crashed agent can start");
        };
        assert_eq!(restarted.last_failure(), None);
    }

    #[test]
    fn a_failure_cause_is_required_exactly_for_failed_and_crashed() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Starting);

        let without_cause = fixture
            .manager
            .transition_from(
                seeded.agent_id(),
                AgentState::Starting,
                AgentState::Failed,
                "?",
                None,
                &cid(),
            )
            .unwrap_err();
        let cause_on_ready = fixture
            .manager
            .transition_from(
                seeded.agent_id(),
                AgentState::Starting,
                AgentState::Ready,
                "?",
                Some(failure("x")),
                &cid(),
            )
            .unwrap_err();

        for error in [without_cause, cause_on_ready] {
            assert_eq!(error.code(), "agent.invalid_failure_cause");
            assert_eq!(error.category(), ErrorCategory::Internal);
        }
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
        assert!(fixture.bus.published().is_empty());
    }

    #[test]
    fn only_a_ready_agent_becomes_busy_and_only_after_its_session_agrees() {
        for from in ALL_STATES {
            let fixture = Fixture::new();
            let seeded = fixture.seed(from);
            let execution = ExecutionId::from_string("exec-1");
            let mut bound = 0;

            let result =
                fixture
                    .manager
                    .request_busy(seeded.agent_id(), &execution, "task", &cid(), |_| {
                        bound += 1;
                        Ok(())
                    });

            if from == AgentState::Ready {
                let busy = result.unwrap();
                assert_eq!(busy.state(), AgentState::Busy);
                assert_eq!(busy.current_execution_id(), Some(&execution));
                assert_eq!(bound, 1);
                assert_eq!(fixture.stored(seeded.agent_id()), Some(busy));
                let events = fixture.bus.published();
                assert_eq!(
                    events.iter().map(|e| e.event_type).collect::<Vec<_>>(),
                    ["agent.state_changed", "agent.busy"]
                );
                assert_eq!(events[0].payload["execution_id"], "exec-1");
            } else {
                let error = result.expect_err("only READY takes a task");
                assert_eq!(error.code(), "agent.state_conflict", "{from:?}");
                assert_eq!(bound, 0);
                assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
                assert!(fixture.bus.published().is_empty());
            }
        }
    }

    #[test]
    fn a_refused_binding_leaves_the_agent_ready() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Ready);

        let error = fixture
            .manager
            .request_busy(
                seeded.agent_id(),
                &ExecutionId::from_string("exec-1"),
                "task",
                &cid(),
                |_| Err(failure_error("runtime.turn_in_progress")),
            )
            .unwrap_err();

        assert_eq!(error.code(), "runtime.turn_in_progress");
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
        assert!(fixture.bus.published().is_empty());
    }

    #[test]
    fn busy_cannot_be_entered_without_an_execution() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Ready);

        let error = fixture
            .manager
            .transition_from(
                seeded.agent_id(),
                AgentState::Ready,
                AgentState::Busy,
                "?",
                None,
                &cid(),
            )
            .unwrap_err();

        assert_eq!(error.code(), "agent.invalid_execution");
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
    }

    #[test]
    fn a_release_applies_only_to_the_hosted_execution_once_the_session_agrees() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Busy);
        let other = ExecutionId::from_string("other");
        let hosted = ExecutionId::from_string("seed-execution");

        let wrong = fixture
            .manager
            .release_execution(seeded.agent_id(), &other, "done", &cid(), || true, || {})
            .unwrap();
        let refused = fixture
            .manager
            .release_execution(seeded.agent_id(), &hosted, "done", &cid(), || false, || {})
            .unwrap();
        assert_eq!((wrong, refused), (None, None));
        assert!(fixture.bus.published().is_empty());

        let ready = fixture
            .manager
            .release_execution(seeded.agent_id(), &hosted, "done", &cid(), || true, || {})
            .unwrap()
            .unwrap();
        assert_eq!(ready.state(), AgentState::Ready);
        assert_eq!(ready.current_execution_id(), None);
        assert_eq!(
            fixture.bus.published()[0].payload["execution_id"],
            "seed-execution"
        );

        let again = fixture
            .manager
            .release_execution(seeded.agent_id(), &hosted, "done", &cid(), || true, || {})
            .unwrap();
        assert_eq!(again, None, "a second release changes nothing");
    }

    fn failure_error(code: &'static str) -> CortexError {
        CortexError::new(code, ErrorCategory::User, "refused", &cid())
    }

    #[test]
    fn a_release_whose_write_fails_keeps_the_agent_busy_and_its_session_bound() {
        let fixture = Fixture::new();
        let seeded = fixture.seed(AgentState::Busy);
        let hosted = ExecutionId::from_string("seed-execution");
        fixture.repository.fail_writes(true);
        let mut detached = false;

        let error = fixture
            .manager
            .release_execution(
                seeded.agent_id(),
                &hosted,
                "done",
                &cid(),
                || true,
                || detached = true,
            )
            .unwrap_err();

        assert_eq!(error.code(), "storage.write_failed");
        assert!(!detached, "the binding stays until READY is stored");
        fixture.repository.fail_writes(false);
        assert_eq!(fixture.stored(seeded.agent_id()), Some(seeded));
    }
}
