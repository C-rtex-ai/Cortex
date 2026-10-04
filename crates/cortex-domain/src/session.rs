//! Runtime Sessions (Plan §4.1, §9.6): the live link between an Agent and a
//! runtime, and the registry that owns their state. Sessions are volatile in
//! V1.0: nothing here is persisted.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use crate::error::{CortexError, ErrorCategory, InvalidStateTransition};
use crate::event::{Event, Outbox, event_types};
use crate::ids::{AgentId, CorrelationId, EventId, RuntimeId, SessionId};
use crate::output::{OutputBuffer, OutputSlice};
use crate::ports::{ClockPort, EventBusPort, IdPort};
use crate::process::OutputStream;
use crate::runtime::RuntimeSession;

const SOURCE: &str = "SessionRegistry";

/// State of a Runtime Session (Plan §9.6).
///
/// ```text
/// OPENING → ACTIVE → CLOSING → CLOSED
/// OPENING → CLOSING | CLOSED       ACTIVE → LOST
/// ```
///
/// `LOST`: the main process ended without being asked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Opening,
    Active,
    Closing,
    Closed,
    Lost,
}

impl SessionState {
    pub const MACHINE: &'static str = "session_lifecycle";

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Opening => "OPENING",
            Self::Active => "ACTIVE",
            Self::Closing => "CLOSING",
            Self::Closed => "CLOSED",
            Self::Lost => "LOST",
        }
    }

    pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition> {
        match (self, next) {
            (Self::Opening, Self::Active | Self::Closing | Self::Closed)
            | (Self::Active, Self::Closing | Self::Lost)
            | (Self::Closing, Self::Closed) => Ok(next),
            _ => Err(InvalidStateTransition {
                machine: Self::MACHINE,
                from: self.as_str(),
                to: next.as_str(),
            }),
        }
    }
}

/// What a stop has to do with an Agent's session; see
/// [`SessionRegistry::begin_close`].
pub enum CloseTicket {
    /// Nothing to stop: the Agent has no session, or its process already
    /// ended and the exit handling finishes the session (`LOST`).
    NoSession,
    /// The caller now owns the closing: stop `runtime`, then `finish`.
    Owned {
        session_id: SessionId,
        runtime: Arc<dyn RuntimeSession>,
    },
    /// Another owner finishes the session (the start still opening it, or
    /// another stop). Stop `runtime` when given, to cut the start short, then
    /// `wait_until_finished`.
    Await {
        session_id: SessionId,
        runtime: Option<Arc<dyn RuntimeSession>>,
    },
}

/// The live Runtime Sessions, at most one per Agent (I-A1, I-A3), and each
/// Agent's output. The only owner of Session state: the Agent Manager of Plan
/// §59 is split so that `AgentManager` keeps only Agent state (ADR 0002 §7).
///
/// A session's entry has one owner at a time, who ends it with `finish`: the
/// start that opened it until it is `ACTIVE`, then the stop that moves it to
/// `CLOSING` or the exit handling that moves it to `LOST`. Others wait for
/// that with `wait_until_finished`. Events are queued under the registry lock
/// and delivered after it is released, in commit order. Never call a
/// `RuntimeSession` while holding the lock: its operations block.
pub struct SessionRegistry {
    state: Mutex<Registry>,
    /// Notified whenever an entry is removed.
    removed: Condvar,
    events: Arc<dyn EventBusPort>,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdPort>,
    outbox: Outbox,
}

struct Registry {
    /// Cleared by the shutdown: no session opens afterwards.
    accepting: bool,
    sessions: HashMap<AgentId, Entry>,
    outputs: HashMap<AgentId, OutputBuffer>,
}

struct Entry {
    session_id: SessionId,
    runtime_id: RuntimeId,
    state: SessionState,
    runtime: Option<Arc<dyn RuntimeSession>>,
    /// Whether `session.opened` was published, so `session.closed` is too.
    opened: bool,
}

impl Entry {
    /// Every caller checked the current state first, so a refusal is a defect.
    fn move_to(&mut self, next: SessionState) {
        self.state = self
            .state
            .transition_to(next)
            .expect("the registry only makes valid session transitions");
    }
}

impl SessionRegistry {
    pub fn new(
        events: Arc<dyn EventBusPort>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdPort>,
    ) -> Self {
        Self {
            state: Mutex::new(Registry {
                accepting: true,
                sessions: HashMap::new(),
                outputs: HashMap::new(),
            }),
            removed: Condvar::new(),
            events,
            clock,
            ids,
            outbox: Outbox::default(),
        }
    }

    /// Opens a session in `OPENING`, owned by the caller. Refused with
    /// `agent.state_conflict` while the Agent still has one (live or being
    /// finished) and with `core.not_ready` once the shutdown began.
    pub fn open(
        &self,
        agent_id: &AgentId,
        runtime_id: &RuntimeId,
        correlation_id: &CorrelationId,
    ) -> Result<SessionId, CortexError> {
        let mut registry = self.lock();
        if !registry.accepting {
            return Err(CortexError::new(
                "core.not_ready",
                ErrorCategory::User,
                "The Core is shutting down and opens no new session",
                correlation_id,
            )
            .with_remediation("Start the agent again after Cortex restarts."));
        }
        if let Some(entry) = registry.sessions.get(agent_id) {
            return Err(CortexError::new(
                "agent.state_conflict",
                ErrorCategory::User,
                format!(
                    "Agent {agent_id} still has a session in {}",
                    entry.state.as_str()
                ),
                correlation_id,
            )
            .with_remediation("Wait until the agent stops, then retry."));
        }
        let session_id = SessionId::generate(self.ids.as_ref());
        registry.sessions.insert(
            agent_id.clone(),
            Entry {
                session_id: session_id.clone(),
                runtime_id: runtime_id.clone(),
                state: SessionState::Opening,
                runtime: None,
                opened: false,
            },
        );
        registry.outputs.entry(agent_id.clone()).or_default();
        Ok(session_id)
    }

    /// Forgets a session that never launched anything, because the Agent
    /// refused to start.
    pub fn discard(&self, agent_id: &AgentId, session_id: &SessionId) {
        let mut registry = self.lock();
        if current(&registry, agent_id, session_id).is_some() {
            registry.sessions.remove(agent_id);
            self.removed.notify_all();
        }
    }

    /// Gives the opening session its runtime, so that a stop can reach it.
    /// Refused with `agent.state_conflict` when a stop already asked to close
    /// the session: the caller then stops the runtime itself.
    pub fn attach(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        runtime: Arc<dyn RuntimeSession>,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let mut registry = self.lock();
        let entry = opening(&mut registry, agent_id, session_id, correlation_id)?;
        entry.runtime = Some(runtime);
        Ok(())
    }

    /// `OPENING → ACTIVE` once the runtime is ready; from then on a stop or
    /// the exit handling owns the session. Refused with `agent.state_conflict`
    /// when a stop asked to close it, and as a defect without a runtime: a
    /// session never becomes `ACTIVE` without its process.
    pub fn activate(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        {
            let mut registry = self.lock();
            let entry = opening(&mut registry, agent_id, session_id, correlation_id)?;
            let Some(runtime) = &entry.runtime else {
                return Err(CortexError::new(
                    "session.no_process",
                    ErrorCategory::Internal,
                    format!("Session {session_id} has no process and cannot become ACTIVE"),
                    correlation_id,
                ));
            };
            let payload = session_payload(agent_id, entry, runtime.as_ref(), None);
            entry.move_to(SessionState::Active);
            entry.opened = true;
            self.enqueue(event_types::SESSION_OPENED, correlation_id, payload);
        }
        self.flush();
        Ok(())
    }

    /// What a stop of the Agent must do with its session. An `OPENING` or
    /// `ACTIVE` session moves to `CLOSING`. A `LOST` one is not waited for:
    /// its exit handling may be the very thread that is calling.
    pub fn begin_close(&self, agent_id: &AgentId) -> CloseTicket {
        let mut registry = self.lock();
        let Some(entry) = registry.sessions.get_mut(agent_id) else {
            return CloseTicket::NoSession;
        };
        let session_id = entry.session_id.clone();
        match entry.state {
            SessionState::Opening => {
                entry.move_to(SessionState::Closing);
                CloseTicket::Await {
                    session_id,
                    runtime: entry.runtime.clone(),
                }
            }
            SessionState::Active => {
                entry.move_to(SessionState::Closing);
                let runtime = entry
                    .runtime
                    .clone()
                    .expect("an ACTIVE session always has its runtime");
                CloseTicket::Owned {
                    session_id,
                    runtime,
                }
            }
            SessionState::Closing | SessionState::Closed => CloseTicket::Await {
                session_id,
                runtime: None,
            },
            SessionState::Lost => CloseTicket::NoSession,
        }
    }

    /// `ACTIVE → LOST`: the main process ended without being asked to. Returns
    /// whether the caller now owns the session; an exit during the opening or
    /// the closing belongs to their owner, and a stale one is ignored.
    pub fn mark_lost(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        reason: &str,
        correlation_id: &CorrelationId,
    ) -> bool {
        {
            let mut registry = self.lock();
            let Some(entry) = current_mut(&mut registry, agent_id, session_id) else {
                return false;
            };
            if entry.state != SessionState::Active {
                return false;
            }
            let runtime = entry
                .runtime
                .clone()
                .expect("an ACTIVE session always has its runtime");
            let payload = session_payload(agent_id, entry, runtime.as_ref(), Some(reason));
            entry.move_to(SessionState::Lost);
            self.enqueue(event_types::SESSION_LOST, correlation_id, payload);
        }
        self.flush();
        true
    }

    /// Ends the caller's session: `CLOSED` unless it was `LOST`, then removed.
    /// Its process must already be gone.
    pub fn finish(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        correlation_id: &CorrelationId,
    ) {
        {
            let mut registry = self.lock();
            let Some(entry) = current_mut(&mut registry, agent_id, session_id) else {
                return;
            };
            if entry.state != SessionState::Lost {
                entry.move_to(SessionState::Closed);
                if entry.opened {
                    let runtime = entry
                        .runtime
                        .as_ref()
                        .expect("an opened session always has its runtime");
                    let payload = session_payload(agent_id, entry, runtime.as_ref(), None);
                    self.enqueue(event_types::SESSION_CLOSED, correlation_id, payload);
                }
            }
            registry.sessions.remove(agent_id);
            self.removed.notify_all();
        }
        self.flush();
    }

    /// Blocks until the session is no longer registered.
    pub fn wait_until_finished(&self, agent_id: &AgentId, session_id: &SessionId) {
        let registry = self.lock();
        let _released = self
            .removed
            .wait_while(registry, |registry| {
                current(registry, agent_id, session_id).is_some()
            })
            .unwrap_or_else(PoisonError::into_inner);
    }

    /// The runtime of the Agent's `ACTIVE` session.
    pub fn active_runtime(&self, agent_id: &AgentId) -> Option<Arc<dyn RuntimeSession>> {
        let registry = self.lock();
        let entry = registry.sessions.get(agent_id)?;
        (entry.state == SessionState::Active)
            .then(|| entry.runtime.clone())
            .flatten()
    }

    /// Keeps a line the session produced, unless the session is no longer
    /// the Agent's current one.
    pub fn record_output(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        stream: OutputStream,
        text: &str,
    ) {
        let mut registry = self.lock();
        if current(&registry, agent_id, session_id).is_none() {
            return;
        }
        if let Some(buffer) = registry.outputs.get_mut(agent_id) {
            buffer.push(stream, text);
        }
    }

    /// The Agent's output after `after`, from its current and earlier sessions.
    pub fn output(&self, agent_id: &AgentId, after: Option<u64>) -> OutputSlice {
        self.lock()
            .outputs
            .get(agent_id)
            .map(|buffer| buffer.since(after))
            .unwrap_or_default()
    }

    /// Drops the output of a removed Agent.
    pub fn forget_output(&self, agent_id: &AgentId) {
        self.lock().outputs.remove(agent_id);
    }

    /// Shutdown: no session opens from now on and every one still opening is
    /// asked to close, so its start ends it instead of activating it. Returns
    /// the Agents that still have a session.
    pub fn stop_accepting(&self) -> Vec<AgentId> {
        let mut registry = self.lock();
        registry.accepting = false;
        for entry in registry.sessions.values_mut() {
            if entry.state == SessionState::Opening {
                entry.move_to(SessionState::Closing);
            }
        }
        registry.sessions.keys().cloned().collect()
    }

    /// Whether every session was finished within `timeout`.
    pub fn wait_until_empty(&self, timeout: Duration) -> bool {
        let registry = self.lock();
        let (registry, _) = self
            .removed
            .wait_timeout_while(registry, timeout, |registry| !registry.sessions.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        registry.sessions.is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enqueue(&self, event_type: &'static str, correlation_id: &CorrelationId, payload: Value) {
        self.outbox.push(Event {
            event_id: EventId::generate(self.ids.as_ref()),
            event_type,
            timestamp: self.clock.now(),
            source: SOURCE,
            correlation_id: correlation_id.clone(),
            payload,
        });
    }

    fn flush(&self) {
        self.outbox.flush(self.events.as_ref());
    }
}

/// The Agent's entry, if it is still the session `session_id`.
fn current<'a>(
    registry: &'a Registry,
    agent_id: &AgentId,
    session_id: &SessionId,
) -> Option<&'a Entry> {
    registry
        .sessions
        .get(agent_id)
        .filter(|entry| entry.session_id == *session_id)
}

fn current_mut<'a>(
    registry: &'a mut Registry,
    agent_id: &AgentId,
    session_id: &SessionId,
) -> Option<&'a mut Entry> {
    registry
        .sessions
        .get_mut(agent_id)
        .filter(|entry| entry.session_id == *session_id)
}

/// The caller's session, still `OPENING`; `agent.state_conflict` when a stop
/// asked to close it.
fn opening<'a>(
    registry: &'a mut Registry,
    agent_id: &AgentId,
    session_id: &SessionId,
    correlation_id: &CorrelationId,
) -> Result<&'a mut Entry, CortexError> {
    match current_mut(registry, agent_id, session_id) {
        Some(entry) if entry.state == SessionState::Opening => Ok(entry),
        _ => Err(CortexError::new(
            "agent.state_conflict",
            ErrorCategory::User,
            format!("Agent {agent_id} was stopped while it was starting"),
            correlation_id,
        )
        .with_remediation("Start the agent again.")),
    }
}

fn session_payload(
    agent_id: &AgentId,
    entry: &Entry,
    runtime: &dyn RuntimeSession,
    reason: Option<&str>,
) -> Value {
    let mut payload = json!({
        "session_id": entry.session_id.as_str(),
        "agent_id": agent_id.as_str(),
        "runtime_id": entry.runtime_id.as_str(),
        "process_id": runtime.process_id().as_str(),
    });
    if let Some(reason) = reason {
        payload["reason"] = json!(reason);
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeClock, FakeRuntimeSession, RecordingEventBus, SequentialIds};

    const ALL: [SessionState; 5] = [
        SessionState::Opening,
        SessionState::Active,
        SessionState::Closing,
        SessionState::Closed,
        SessionState::Lost,
    ];

    const VALID: [(SessionState, SessionState); 6] = [
        (SessionState::Opening, SessionState::Active),
        (SessionState::Opening, SessionState::Closing),
        (SessionState::Opening, SessionState::Closed),
        (SessionState::Active, SessionState::Closing),
        (SessionState::Active, SessionState::Lost),
        (SessionState::Closing, SessionState::Closed),
    ];

    #[test]
    fn accepts_exactly_the_documented_transitions() {
        for from in ALL {
            for to in ALL {
                let result = from.transition_to(to);
                if VALID.contains(&(from, to)) {
                    assert_eq!(result, Ok(to), "{from:?} -> {to:?}");
                } else {
                    assert!(result.is_err(), "{from:?} -> {to:?} must be rejected");
                }
            }
        }
    }

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn runtime_id() -> RuntimeId {
        RuntimeId::parse("test-runtime", &cid()).unwrap()
    }

    fn registry() -> (SessionRegistry, Arc<RecordingEventBus>) {
        let bus = Arc::new(RecordingEventBus::new());
        let registry = SessionRegistry::new(
            bus.clone(),
            Arc::new(FakeClock::new(1_000)),
            Arc::new(SequentialIds::new("session")),
        );
        (registry, bus)
    }

    fn types(bus: &RecordingEventBus) -> Vec<&'static str> {
        bus.published()
            .iter()
            .map(|event| event.event_type)
            .collect()
    }

    #[test]
    fn a_session_without_its_process_never_becomes_active() {
        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry.open(&agent, &runtime_id(), &cid()).unwrap();

        let error = registry.activate(&agent, &session, &cid()).unwrap_err();

        assert_eq!(error.code(), "session.no_process");
        assert!(registry.active_runtime(&agent).is_none());
        assert!(bus.published().is_empty());
    }

    #[test]
    fn one_session_per_agent_until_the_previous_one_is_finished() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let first = registry.open(&agent, &runtime_id(), &cid()).unwrap();

        let refused = registry.open(&agent, &runtime_id(), &cid()).unwrap_err();
        assert_eq!(refused.code(), "agent.state_conflict");

        registry.discard(&agent, &first);
        let second = registry.open(&agent, &runtime_id(), &cid()).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn opened_lost_and_closed_sessions_publish_their_facts() {
        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let runtime = Arc::new(FakeRuntimeSession::new("process-1"));

        let first = registry.open(&agent, &runtime_id(), &cid()).unwrap();
        registry
            .attach(&agent, &first, runtime.clone(), &cid())
            .unwrap();
        registry.activate(&agent, &first, &cid()).unwrap();
        assert!(registry.active_runtime(&agent).is_some());
        assert!(registry.mark_lost(&agent, &first, "process exited", &cid()));
        assert!(
            !registry.mark_lost(&agent, &first, "again", &cid()),
            "only once"
        );
        assert!(
            matches!(registry.begin_close(&agent), CloseTicket::NoSession),
            "a stop never waits for the exit handling, which may be the caller"
        );
        registry.finish(&agent, &first, &cid());

        let second = registry.open(&agent, &runtime_id(), &cid()).unwrap();
        registry.attach(&agent, &second, runtime, &cid()).unwrap();
        registry.activate(&agent, &second, &cid()).unwrap();
        let CloseTicket::Owned { session_id, .. } = registry.begin_close(&agent) else {
            panic!("an ACTIVE session is closed by its stop");
        };
        registry.finish(&agent, &session_id, &cid());

        assert_eq!(
            types(&bus),
            [
                "session.opened",
                "session.lost",
                "session.opened",
                "session.closed"
            ]
        );
        let lost = &bus.published()[1];
        assert_eq!(lost.payload["session_id"], json!(first.as_str()));
        assert_eq!(lost.payload["process_id"], json!("process-1"));
        assert_eq!(lost.payload["reason"], json!("process exited"));
    }

    #[test]
    fn a_stop_during_the_opening_cancels_it_and_waits_for_its_owner() {
        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry.open(&agent, &runtime_id(), &cid()).unwrap();

        let CloseTicket::Await { runtime: None, .. } = registry.begin_close(&agent) else {
            panic!("an OPENING session belongs to its start");
        };
        let refused = registry
            .attach(
                &agent,
                &session,
                Arc::new(FakeRuntimeSession::new("p")),
                &cid(),
            )
            .unwrap_err();
        assert_eq!(refused.code(), "agent.state_conflict");
        assert!(!registry.mark_lost(&agent, &session, "exit", &cid()));

        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| registry.wait_until_finished(&agent, &session));
            registry.finish(&agent, &session, &cid());
            waiter.join().unwrap();
        });
        assert!(
            bus.published().is_empty(),
            "a session never opened is not announced"
        );
    }

    #[test]
    fn output_of_a_stale_session_is_ignored_and_survives_the_session() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry.open(&agent, &runtime_id(), &cid()).unwrap();

        registry.record_output(&agent, &session, OutputStream::Stdout, "kept");
        registry.record_output(
            &agent,
            &SessionId::from_string("old"),
            OutputStream::Stdout,
            "stale",
        );
        registry.discard(&agent, &session);
        registry.record_output(&agent, &session, OutputStream::Stdout, "late");

        let lines: Vec<_> = registry
            .output(&agent, None)
            .lines
            .into_iter()
            .map(|line| line.text)
            .collect();
        assert_eq!(lines, ["kept"]);
        registry.forget_output(&agent);
        assert!(registry.output(&agent, None).lines.is_empty());
    }

    #[test]
    fn the_shutdown_opens_no_session_and_cancels_the_ones_still_opening() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry.open(&agent, &runtime_id(), &cid()).unwrap();

        assert_eq!(registry.stop_accepting(), std::slice::from_ref(&agent));
        let refused = registry
            .open(&AgentId::from_string("agent-2"), &runtime_id(), &cid())
            .unwrap_err();
        assert_eq!(refused.code(), "core.not_ready");
        let cancelled = registry
            .attach(
                &agent,
                &session,
                Arc::new(FakeRuntimeSession::new("p")),
                &cid(),
            )
            .unwrap_err();
        assert_eq!(cancelled.code(), "agent.state_conflict");
        assert!(!registry.wait_until_empty(Duration::from_millis(10)));

        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| registry.wait_until_empty(Duration::from_secs(10)));
            registry.finish(&agent, &session, &cid());
            assert!(waiter.join().unwrap());
        });
    }
}
