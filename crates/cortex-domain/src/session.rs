//! Runtime Sessions (Plan §4.1, §9.6): the live link between an Agent and a
//! runtime, and the registry that owns their state. Sessions are volatile in
//! V1.0: nothing here is persisted.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use crate::agent::InteractionMode;
use crate::error::{CortexError, ErrorCategory, InvalidStateTransition};
use crate::event::{Event, Outbox, event_types};
use crate::feed::FeedEntry;
use crate::ids::{AgentId, CorrelationId, EventId, ExecutionId, RuntimeId, SessionId, TaskId};
use crate::output::{OutputBuffer, OutputSlice};
use crate::ports::{ClockPort, EventBusPort, IdPort};
use crate::process::OutputStream;
use crate::resource::{ProcessReservation, ProcessSlots};
use crate::runtime::{RuntimeSession, TerminalPrompt, TurnOutcome, turn_in_progress};
use crate::terminal::{TerminalBuffer, TerminalInfo, TerminalSize, TerminalSlice};
use crate::time::Timestamp;
use crate::work::{AgentWork, RuntimeActivity, WorkChange, WorkTracker};

const SOURCE: &str = "SessionRegistry";
/// The line between the output an earlier run of Cortex kept and this run's.
pub const RESTART_BOUNDARY: &str = "— Cortex restarted: the lines above are from before —";
/// The most characters of a turn's result or failure message an event
/// carries; the full text is in the Agent's output.
const MAX_TURN_TEXT_CHARS: usize = 4_096;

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
    /// another stop). Stop `runtime` when given, which is idempotent, to cut
    /// the start short, then `wait_until_finished`.
    Await {
        session_id: SessionId,
        runtime: Option<Arc<dyn RuntimeSession>>,
    },
}

/// The `ACTIVE` terminal session of an Agent, with what operating it needs.
pub struct ActiveTerminal {
    pub info: TerminalInfo,
    pub runtime: Arc<dyn RuntimeSession>,
}

/// The live Runtime Sessions, at most one per Agent (I-A1, I-A3), and each
/// Agent's output and, for a terminal session, its bytes. The only owner of
/// Session state: the Agent Manager of Plan
/// §59 is split so that `AgentManager` keeps only Agent state (ADR 0002 §7).
///
/// A session's entry has one owner at a time, who ends it with `finish`: the
/// start that opened it until it is `ACTIVE`, then the stop that moves it to
/// `CLOSING` or the exit handling that moves it to `LOST`. Others wait for
/// that with `wait_until_finished`. Events are queued under the registry lock
/// and delivered after it is released, in commit order. Never call a
/// `RuntimeSession` while holding the lock: its operations block.
///
/// Each entry holds the [`ProcessReservation`] of its session, taken when it
/// opens and released when the entry is removed, whichever way the session
/// ends (Plan §13.4), also when its process tree could not be ended: the slot
/// is then free while that process may still run (ADR 0005). Lock order: `AgentManager.mutation` → `state` →
/// `ProcessSlots`.
pub struct SessionRegistry {
    state: Mutex<Registry>,
    /// Notified whenever an entry is removed.
    removed: Condvar,
    /// Notified when a terminal receives bytes or its session is removed, for
    /// the readers that wait in `read_terminal`.
    terminal_changed: Condvar,
    events: Arc<dyn EventBusPort>,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdPort>,
    slots: Arc<ProcessSlots>,
    outbox: Outbox,
}

struct Registry {
    /// Cleared by the shutdown: no session opens afterwards.
    accepting: bool,
    sessions: HashMap<AgentId, Entry>,
    outputs: HashMap<AgentId, OutputBuffer>,
    /// The bytes of each Agent's latest terminal session. Like `outputs`, they
    /// outlive their session, so a reader still gets the tail; a new session
    /// replaces them.
    terminals: HashMap<AgentId, TerminalStream>,
    /// The work phase and progress of each Agent (ADR 0018). Like `outputs`
    /// they outlive the session, so the revision keeps growing across
    /// sessions; the session's end clears what they say.
    work: HashMap<AgentId, WorkState>,
}

/// An Agent's work tracker and the turn it describes.
#[derive(Default)]
struct WorkState {
    tracker: WorkTracker,
    /// The turn the snapshot describes; `None` without one.
    turn: Option<TurnRef>,
    /// The turn described before the running one started, given back with
    /// the snapshot when the running one is never sent.
    previous_turn: Option<TurnRef>,
}

/// The ids of the turn a work snapshot is about, taken when it started.
#[derive(Clone)]
struct TurnRef {
    session_id: SessionId,
    runtime_id: RuntimeId,
    execution_id: Option<ExecutionId>,
    task_id: Option<TaskId>,
    correlation_id: CorrelationId,
}

struct TerminalStream {
    session_id: SessionId,
    buffer: TerminalBuffer,
}

struct Entry {
    session_id: SessionId,
    runtime_id: RuntimeId,
    interaction: InteractionMode,
    /// The last size given to the console; meaningful for a terminal session.
    terminal_size: TerminalSize,
    state: SessionState,
    runtime: Option<Arc<dyn RuntimeSession>>,
    /// Whether `session.opened` was published, so `session.closed` is too.
    opened: bool,
    /// The main process ended while the session was still `OPENING`: it can
    /// no longer become `ACTIVE`.
    exit_while_opening: Option<String>,
    /// Turns the Core started with `send` (`begin_turn`) whose `TurnEnded` has
    /// not come yet. A runtime with `interactive_input` queues inputs, so
    /// more than one may be in flight.
    turns_in_flight: u32,
    /// The attempt of a Task bound to the session (Plan §9.6, TODO 8.4):
    /// while set, only that attempt starts turns, so every turn that ends
    /// belongs to it.
    execution: Option<ExecutionId>,
    /// The Task of the bound attempt.
    task_id: Option<TaskId>,
    /// The correlation of the latest turn the Core started, which the work
    /// events of that turn carry.
    turn_correlation: Option<CorrelationId>,
    /// The turn in flight is a task typed into a terminal session: nothing
    /// reports its end, so the Supervisor ends it once the terminal has been
    /// quiet for the quiet period (ADR 0032).
    terminal_turn: bool,
    /// The last sign of use, on the Core's clock (TODO 11.5): the session
    /// opened or became `ACTIVE`, an input or a turn started or ended, the
    /// process printed, or the user typed into its terminal.
    last_activity: Timestamp,
    /// The latest heartbeat of the bound attempt's turn (S12, ADR 0028), on
    /// the Core's clock. Kept in memory only, and dropped with the binding, so
    /// a beat of one attempt never counts for the next.
    heartbeat: Option<Timestamp>,
    /// An idle release claimed the session: no input, turn or attempt starts
    /// on it any more, so nothing that comes after the decision is lost when
    /// it closes.
    releasing: bool,
    /// A pause holds the session (ADR 0035): no input, turn or attempt starts
    /// on it, and no idle release claims it, until the hold is released. Only
    /// an idle structured session is held, so nothing is cut midway.
    held: bool,
    /// The question the terminal asks before the CLI takes input (QA-001),
    /// until the user answers it there.
    terminal_prompt: Option<TerminalPrompt>,
    /// Released when the entry is dropped.
    _reservation: ProcessReservation,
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
        slots: Arc<ProcessSlots>,
    ) -> Self {
        Self {
            state: Mutex::new(Registry {
                accepting: true,
                sessions: HashMap::new(),
                outputs: HashMap::new(),
                terminals: HashMap::new(),
                work: HashMap::new(),
            }),
            removed: Condvar::new(),
            terminal_changed: Condvar::new(),
            events,
            clock,
            ids,
            slots,
            outbox: Outbox::default(),
        }
    }

    /// Opens a session in `OPENING`, owned by the caller, and reserves its
    /// process slot in the same critical section. Refused with
    /// `agent.state_conflict` while the Agent still has one (live or being
    /// finished), with `core.not_ready` once the shutdown began and with
    /// `resource.limit_reached` when no slot is free; nothing is opened then. A
    /// `Terminal` session starts a fresh byte stream, replacing the Agent's
    /// previous one; a structured session drops it.
    pub fn open(
        &self,
        agent_id: &AgentId,
        runtime_id: &RuntimeId,
        interaction: InteractionMode,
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
        let reservation = self.slots.request(correlation_id)?;
        registry.sessions.insert(
            agent_id.clone(),
            Entry {
                session_id: session_id.clone(),
                runtime_id: runtime_id.clone(),
                interaction,
                terminal_size: TerminalSize::default(),
                state: SessionState::Opening,
                runtime: None,
                opened: false,
                exit_while_opening: None,
                turns_in_flight: 0,
                execution: None,
                task_id: None,
                turn_correlation: None,
                terminal_turn: false,
                last_activity: self.clock.now(),
                heartbeat: None,
                releasing: false,
                held: false,
                terminal_prompt: None,
                _reservation: reservation,
            },
        );
        registry.outputs.entry(agent_id.clone()).or_default();
        match interaction {
            InteractionMode::Terminal => {
                registry.terminals.insert(
                    agent_id.clone(),
                    TerminalStream {
                        session_id: session_id.clone(),
                        buffer: TerminalBuffer::default(),
                    },
                );
            }
            InteractionMode::Structured => {
                registry.terminals.remove(agent_id);
            }
        }
        Ok(session_id)
    }

    /// Forgets a session that never launched anything, because the Agent
    /// refused to start; its slot is released.
    pub fn discard(&self, agent_id: &AgentId, session_id: &SessionId) {
        let mut registry = self.lock();
        if current(&registry, agent_id, session_id).is_some() {
            registry.sessions.remove(agent_id);
            self.removed.notify_all();
            self.terminal_changed.notify_all();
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
    /// when a stop asked to close it, with `runtime.exited_unexpectedly` when
    /// its process already ended (see `mark_lost`), and as a defect without a
    /// runtime: a session never becomes `ACTIVE` without its process.
    pub fn activate(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        {
            let mut registry = self.lock();
            let entry = opening(&mut registry, agent_id, session_id, correlation_id)?;
            if let Some(reason) = &entry.exit_while_opening {
                // A terminal session that never opened was never shown.
                let remediation = match entry.interaction {
                    InteractionMode::Structured => entry.interaction.exit_remediation(),
                    InteractionMode::Terminal => {
                        "Its terminal never opened: run the runtime's command line in a terminal \
                         of your own to see why it stops, then start the agent again."
                    }
                };
                return Err(CortexError::new(
                    "runtime.exited_unexpectedly",
                    ErrorCategory::Integration,
                    format!(
                        "The runtime process of agent {agent_id} ended before its session opened: {reason}"
                    ),
                    correlation_id,
                )
                .with_remediation(remediation));
            }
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
            entry.last_activity = self.clock.now();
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
            // Closing already: by the shutdown, which cancelled the opening,
            // or by whoever owns the stop. Giving the runtime again lets the
            // caller cut a start short that nobody stopped yet.
            SessionState::Closing | SessionState::Closed => CloseTicket::Await {
                session_id,
                runtime: entry.runtime.clone(),
            },
            SessionState::Lost => CloseTicket::NoSession,
        }
    }

    /// `ACTIVE → LOST`: the main process ended without being asked to. Returns
    /// whether the caller now owns the session; an exit during the opening or
    /// the closing belongs to their owner, and a stale one is ignored. An exit
    /// during the opening is remembered, so that `activate` refuses a session
    /// whose runtime proved ready and then ended before it opened.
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
            if entry.state == SessionState::Opening {
                entry.exit_while_opening = Some(reason.to_owned());
            }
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
            self.end_work(&mut registry, agent_id, correlation_id);
        }
        self.flush();
        true
    }

    /// `ACTIVE → CLOSING` for a session whose process ended by itself in an
    /// orderly way, which only a terminal session can do (the user left the
    /// CLI): returns whether the caller now owns the closing and finishes the
    /// session, its process already gone. Like `begin_close` it never waits: a
    /// session that is not `ACTIVE` (still opening, or a stop owns it) or not
    /// the current one belongs to its owner, and the caller does nothing.
    pub fn claim_ended(&self, agent_id: &AgentId, session_id: &SessionId) -> bool {
        let mut registry = self.lock();
        let Some(entry) = current_mut(&mut registry, agent_id, session_id) else {
            return false;
        };
        if entry.state != SessionState::Active {
            return false;
        }
        entry.move_to(SessionState::Closing);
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
            self.end_work(&mut registry, agent_id, correlation_id);
            registry.sessions.remove(agent_id);
            self.removed.notify_all();
            self.terminal_changed.notify_all();
        }
        self.flush();
    }

    /// Whether `session_id` is still the Agent's registered session. The
    /// start checks it under the Agent's lock before applying a fact of its
    /// session: a session only opens under that lock (`request_start`), so no
    /// newer one can appear between the check and the transition.
    pub fn is_current(&self, agent_id: &AgentId, session_id: &SessionId) -> bool {
        current(&self.lock(), agent_id, session_id).is_some()
    }

    /// Whether `session_id` is the Agent's current session and it is `OPENING`
    /// or `ACTIVE`: the states in which its runtime may act. A session being
    /// closed (`CLOSING`), `LOST`, finished or replaced by a newer one is not
    /// live. The Application layer asks it before it honours the credential
    /// of a Session (ADR 0008), so no path that ends a session has to revoke
    /// anything.
    pub fn is_live(&self, agent_id: &AgentId, session_id: &SessionId) -> bool {
        current(&self.lock(), agent_id, session_id).is_some_and(|entry| {
            matches!(entry.state, SessionState::Opening | SessionState::Active)
        })
    }

    /// Blocks until the session is no longer registered, at most `timeout`;
    /// whether it is gone.
    pub fn wait_until_finished(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        timeout: Duration,
    ) -> bool {
        let registry = self.lock();
        let (_released, waited) = self
            .removed
            .wait_timeout_while(registry, timeout, |registry| {
                current(registry, agent_id, session_id).is_some()
            })
            .unwrap_or_else(PoisonError::into_inner);
        !waited.timed_out()
    }

    /// The runtime of the Agent's `ACTIVE` session.
    pub fn active_runtime(&self, agent_id: &AgentId) -> Option<Arc<dyn RuntimeSession>> {
        let registry = self.lock();
        let entry = registry.sessions.get(agent_id)?;
        (entry.state == SessionState::Active)
            .then(|| entry.runtime.clone())
            .flatten()
    }

    /// Counts a turn the caller is about to start with `send` on the Agent's
    /// `ACTIVE` session and returns that session. A manual input
    /// (`for_execution` `None`) is refused with `agent.state_conflict` while
    /// an attempt is bound; the bound attempt starts turns only on its own
    /// session. If `send` then fails, the caller gives the turn back with
    /// [`Self::abandon_turn`].
    pub fn begin_turn(
        &self,
        agent_id: &AgentId,
        for_execution: Option<&ExecutionId>,
        correlation_id: &CorrelationId,
    ) -> Result<TurnTicket, CortexError> {
        let ticket = self.count_turn(agent_id, for_execution, correlation_id)?;
        self.flush();
        Ok(ticket)
    }

    fn count_turn(
        &self,
        agent_id: &AgentId,
        for_execution: Option<&ExecutionId>,
        correlation_id: &CorrelationId,
    ) -> Result<TurnTicket, CortexError> {
        let now = self.clock.now();
        let mut guard = self.lock();
        let registry = &mut *guard;
        let entry = registry
            .sessions
            .get_mut(agent_id)
            .filter(|entry| entry.state == SessionState::Active)
            .ok_or_else(|| no_active_session(agent_id, correlation_id))?;
        if entry.releasing {
            return Err(being_released(agent_id, correlation_id));
        }
        if entry.held {
            return Err(being_held(agent_id, correlation_id));
        }
        let runtime = entry
            .runtime
            .clone()
            .ok_or_else(|| no_active_session(agent_id, correlation_id))?;
        if entry.execution.as_ref() != for_execution {
            return Err(CortexError::new(
                "agent.state_conflict",
                ErrorCategory::User,
                format!("Agent {agent_id} is working on a task and takes no other input"),
                correlation_id,
            )
            .with_remediation("Wait until its task ends, or cancel the task."));
        }
        entry.turns_in_flight += 1;
        entry.last_activity = now;
        entry.turn_correlation = Some(correlation_id.clone());
        entry.terminal_turn =
            for_execution.is_some() && entry.interaction == InteractionMode::Terminal;
        let ticket = TurnTicket {
            session_id: entry.session_id.clone(),
            runtime,
        };
        let turn = TurnRef::of(entry, correlation_id);
        let state = registry.work.entry(agent_id.clone()).or_default();
        if let Some(change) = state.tracker.turn_started(now) {
            state.previous_turn = state.turn.replace(turn);
            self.enqueue_work(agent_id, state, &change);
        }
        Ok(ticket)
    }

    /// Gives back a turn [`Self::begin_turn`] counted and `send` did not start.
    pub fn abandon_turn(&self, agent_id: &AgentId, session_id: &SessionId) {
        let now = self.clock.now();
        {
            let mut guard = self.lock();
            let registry = &mut *guard;
            let Some(entry) = current_mut(registry, agent_id, session_id) else {
                return;
            };
            entry.turns_in_flight = entry.turns_in_flight.saturating_sub(1);
            entry.terminal_turn = false;
            if entry.turns_in_flight > 0 {
                return;
            }
            let session = entry
                .turn_correlation
                .clone()
                .map(|correlation_id| TurnRef::of(entry, &correlation_id).without_turn());
            if let Some(state) = registry.work.get_mut(agent_id)
                && let Some(change) = state.tracker.turn_not_started(now)
            {
                let abandoned = state.turn.take();
                state.turn = state.previous_turn.take();
                if let Some(mut ids) = state.turn.clone().or(session) {
                    if let Some(abandoned) = abandoned {
                        ids.correlation_id = abandoned.correlation_id;
                    }
                    self.enqueue_work_for(agent_id, &ids, &change);
                }
            }
        }
        self.flush();
    }

    /// Binds the attempt `execution_id` to the Agent's `ACTIVE` session and
    /// returns it. Refused with `runtime.turn_in_progress` while a
    /// turn runs (its end would be taken for the attempt's) and with
    /// `agent.state_conflict` without such a session or while another attempt
    /// is bound. The Agent Manager calls it under its lock (`request_busy`).
    pub fn bind_execution(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        task_id: &TaskId,
        correlation_id: &CorrelationId,
    ) -> Result<TurnTicket, CortexError> {
        let mut registry = self.lock();
        let entry = registry
            .sessions
            .get_mut(agent_id)
            .filter(|entry| {
                entry.state == SessionState::Active
                    && entry.execution.is_none()
                    && !entry.releasing
                    && !entry.held
            })
            .ok_or_else(|| no_active_session(agent_id, correlation_id))?;
        let runtime = entry
            .runtime
            .clone()
            .ok_or_else(|| no_active_session(agent_id, correlation_id))?;
        if entry.turns_in_flight > 0 {
            return Err(turn_in_progress(correlation_id));
        }
        entry.execution = Some(execution_id.clone());
        entry.task_id = Some(task_id.clone());
        entry.heartbeat = None;
        Ok(TurnTicket {
            session_id: entry.session_id.clone(),
            runtime,
        })
    }

    /// Drops the binding of `execution_id` from the Agent's `ACTIVE` session
    /// once none of its turns runs; `true` when it did (or the session was
    /// not bound). `false` while a turn of it runs, and for a session that is
    /// not `ACTIVE` or is gone: its stop or exit handling moves the Agent out
    /// of `BUSY`, so the Agent must not be released to `READY` meanwhile.
    pub fn unbind_if_idle(&self, agent_id: &AgentId, execution_id: &ExecutionId) -> bool {
        let mut registry = self.lock();
        if !turns_done(&registry, agent_id, execution_id) {
            return false;
        }
        unbind(&mut registry, agent_id, execution_id);
        true
    }

    /// Whether [`Self::unbind_if_idle`] would release the attempt, without
    /// changing anything: the first half of a release whose second half,
    /// [`Self::unbind`], runs only once the Agent's `READY` is stored.
    pub fn turns_done(&self, agent_id: &AgentId, execution_id: &ExecutionId) -> bool {
        turns_done(&self.lock(), agent_id, execution_id)
    }

    /// Drops the binding of `execution_id`, whatever the session's state. The
    /// session was in use until now: an Agent released after a long
    /// verification is not idle since its turn ended (ADR 0020).
    pub fn unbind(&self, agent_id: &AgentId, execution_id: &ExecutionId) {
        let now = self.clock.now();
        let mut registry = self.lock();
        if let Some(entry) = registry.sessions.get_mut(agent_id)
            && entry.execution.as_ref() == Some(execution_id)
        {
            entry.last_activity = now;
        }
        unbind(&mut registry, agent_id, execution_id);
    }

    /// The runtime of the Agent's `ACTIVE` session while no attempt is bound
    /// to it: a manual interrupt never reaches the turn of a Task.
    pub fn unbound_runtime(&self, agent_id: &AgentId) -> Option<Arc<dyn RuntimeSession>> {
        let registry = self.lock();
        let entry = registry.sessions.get(agent_id)?;
        (entry.state == SessionState::Active && entry.execution.is_none())
            .then(|| entry.runtime.clone())
            .flatten()
    }

    /// The runtime of the Agent's `ACTIVE` session while `execution_id` is
    /// bound to it: how a cancellation reaches the attempt's turn and nothing
    /// else.
    pub fn bound_runtime(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
    ) -> Option<Arc<dyn RuntimeSession>> {
        let registry = self.lock();
        let entry = registry.sessions.get(agent_id)?;
        (entry.state == SessionState::Active && entry.execution.as_ref() == Some(execution_id))
            .then(|| entry.runtime.clone())
            .flatten()
    }

    /// Whether the Agent's session is `ACTIVE` with no attempt bound and no
    /// turn in flight: it can take the attempt of a Task now.
    pub fn is_idle(&self, agent_id: &AgentId) -> bool {
        self.lock().sessions.get(agent_id).is_some_and(|entry| {
            entry.state == SessionState::Active
                && entry.execution.is_none()
                && entry.turns_in_flight == 0
                && !entry.releasing
                && !entry.held
        })
    }

    /// Since when the Agent's session is idle (TODO 11.5): it is `ACTIVE`,
    /// with no attempt bound, no turn in flight and no release claimed, and
    /// this is the time of its last activity. `None` while it is in use, and
    /// without such a session.
    pub fn idle_since(&self, agent_id: &AgentId) -> Option<Timestamp> {
        let registry = self.lock();
        let entry = registry.sessions.get(agent_id)?;
        is_unused(entry).then_some(entry.last_activity)
    }

    /// Claims the idle release of the Agent's session if it has been idle
    /// (see [`Self::idle_since`]) for at least `idle_for_ms` at `now`; whether
    /// it did. From then on the session takes no input, turn or attempt and
    /// shows no terminal, so an operation that arrives after the decision is
    /// refused instead of lost. The Agent Manager calls it under its lock
    /// (`request_stop_if`), which makes it atomic with the claim of a Task;
    /// [`Self::cancel_idle_release`] undoes it if the stop is not stored.
    pub fn claim_idle_release(&self, agent_id: &AgentId, idle_for_ms: u64, now: Timestamp) -> bool {
        let mut registry = self.lock();
        let Some(entry) = registry.sessions.get_mut(agent_id) else {
            return false;
        };
        let idle_ms = now.as_unix_millis() - entry.last_activity.as_unix_millis();
        if !is_unused(entry) || idle_ms < i64::try_from(idle_for_ms).unwrap_or(i64::MAX) {
            return false;
        }
        entry.releasing = true;
        true
    }

    /// Holds the Agent's session for a pause (ADR 0035) if it is an idle
    /// structured one (see [`Self::is_idle`]); whether it did. From then on
    /// the session takes no input, turn or attempt and no idle release claims
    /// it, so an operation that arrives after the decision is refused instead
    /// of lost. The Agent Manager calls it under its lock (`request_pause`),
    /// which makes it atomic with the claim of a Task;
    /// [`Self::release_hold`] undoes it.
    pub fn hold_if_idle(&self, agent_id: &AgentId) -> bool {
        let mut registry = self.lock();
        let Some(entry) = registry.sessions.get_mut(agent_id) else {
            return false;
        };
        if entry.interaction != InteractionMode::Structured || !is_unused(entry) {
            return false;
        }
        entry.held = true;
        true
    }

    /// Gives back the hold [`Self::hold_if_idle`] took, on a resume or when
    /// `PAUSED` could not be stored. The session counts as used now, so the
    /// time it was held does not make it idle for the release.
    pub fn release_hold(&self, agent_id: &AgentId) {
        let now = self.clock.now();
        if let Some(entry) = self.lock().sessions.get_mut(agent_id)
            && entry.held
        {
            entry.held = false;
            entry.last_activity = now;
        }
    }

    /// Gives back a release [`Self::claim_idle_release`] claimed and the stop
    /// did not take: the session is usable again.
    pub fn cancel_idle_release(&self, agent_id: &AgentId) {
        if let Some(entry) = self.lock().sessions.get_mut(agent_id) {
            entry.releasing = false;
        }
    }

    /// Keeps a line the session produced, unless the session is no longer
    /// the Agent's current one.
    /// Returns whether the line was kept: a line of a stale session is not.
    pub fn record_output(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        stream: OutputStream,
        text: &str,
    ) -> bool {
        let now = self.clock.now();
        let mut registry = self.lock();
        let Some(entry) = current_mut(&mut registry, agent_id, session_id) else {
            return false;
        };
        entry.last_activity = now;
        let Some(buffer) = registry.outputs.get_mut(agent_id) else {
            return false;
        };
        buffer.push_at(stream, text, now);
        true
    }

    /// Keeps a Console feed entry (WIT-30) in the Agent's output, as an
    /// `event` line among its text, unless the session is no longer the
    /// Agent's current one. Returns the line kept, for the transcript: a
    /// stale session records nothing. It is no sign of use of the session.
    pub fn record_feed(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        entry: &FeedEntry,
    ) -> Option<String> {
        let now = self.clock.now();
        let mut registry = self.lock();
        current(&registry, agent_id, session_id)?;
        push_feed(&mut registry, agent_id, entry, now)
    }

    /// [`Self::record_feed`] for a fact about the Agent that no session
    /// produced (a delegation): kept while the Agent has an output, whether
    /// or not it has a session.
    pub fn record_agent_feed(&self, agent_id: &AgentId, entry: &FeedEntry) -> Option<String> {
        let now = self.clock.now();
        push_feed(&mut self.lock(), agent_id, entry, now)
    }

    /// Puts the output an earlier run of Cortex kept for the Agent (QA-002)
    /// before anything of this run, followed by [`RESTART_BOUNDARY`]. Only
    /// an Agent with no output yet is seeded, so a second call adds nothing.
    pub fn seed_output(&self, agent_id: &AgentId, lines: Vec<(OutputStream, String)>) {
        if lines.is_empty() {
            return;
        }
        let mut registry = self.lock();
        if registry.outputs.contains_key(agent_id) {
            return;
        }
        let buffer = registry.outputs.entry(agent_id.clone()).or_default();
        for (stream, text) in lines {
            buffer.push(stream, &text);
        }
        buffer.push(OutputStream::Stdout, RESTART_BOUNDARY);
    }

    /// Keeps the time of a heartbeat of the Agent's current, `ACTIVE` session
    /// while an attempt is bound to it (S12, ADR 0028). A beat of another
    /// session, of a session that is not `ACTIVE`, or with no attempt bound
    /// changes nothing. Publishes nothing: a beat is not an event.
    pub fn record_heartbeat(&self, agent_id: &AgentId, session_id: &SessionId) {
        let now = self.clock.now();
        let mut registry = self.lock();
        if let Some(entry) = current_mut(&mut registry, agent_id, session_id)
            && entry.state == SessionState::Active
            && entry.execution.is_some()
        {
            entry.heartbeat = Some(now);
        }
    }

    /// The latest heartbeat of the turn of the attempt `execution_id`, while
    /// it is bound to the Agent's `ACTIVE` session: how the Supervisor reads
    /// it. `None` when the attempt is not bound, or none came yet.
    pub fn heartbeat_of(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
    ) -> Option<Timestamp> {
        let registry = self.lock();
        let entry = registry.sessions.get(agent_id)?;
        (entry.state == SessionState::Active && entry.execution.as_ref() == Some(execution_id))
            .then_some(entry.heartbeat)
            .flatten()
    }

    /// The task typed into the terminal of the attempt `execution_id`, while
    /// it is bound to the Agent's `ACTIVE` session: the session, the
    /// correlation of the turn, and how long the terminal has printed and
    /// been typed into nothing, in milliseconds at `now`. `None` when the
    /// attempt is not bound, or no turn of it is typed in yet (ADR 0032).
    pub fn terminal_turn_of(
        &self,
        agent_id: &AgentId,
        execution_id: &ExecutionId,
        now: Timestamp,
    ) -> Option<TerminalTurn> {
        let registry = self.lock();
        let entry = registry.sessions.get(agent_id)?;
        if entry.state != SessionState::Active
            || entry.execution.as_ref() != Some(execution_id)
            || !entry.terminal_turn
        {
            return None;
        }
        Some(TerminalTurn {
            session_id: entry.session_id.clone(),
            correlation_id: entry.turn_correlation.clone()?,
            quiet_ms: u64::try_from(now.as_unix_millis() - entry.last_activity.as_unix_millis())
                .unwrap_or(0),
        })
    }

    /// Applies what the runtime reported in a turn of the Agent's current,
    /// `ACTIVE` session (ADR 0018) and publishes the phase or progress it
    /// changed. A fact of another session, of a session that is not
    /// `ACTIVE`, or outside a running turn changes nothing.
    pub fn record_activity(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        activity: &RuntimeActivity,
    ) {
        let now = self.clock.now();
        {
            let mut guard = self.lock();
            let registry = &mut *guard;
            let Some(entry) = current_mut(registry, agent_id, session_id) else {
                return;
            };
            if entry.state != SessionState::Active {
                return;
            }
            entry.last_activity = now;
            if let Some(state) = registry.work.get_mut(agent_id)
                && let Some(change) = state.tracker.activity(activity, now)
            {
                self.enqueue_work(agent_id, state, &change);
            }
        }
        self.flush();
    }

    /// Publishes how a turn of the Agent's current, `ACTIVE` session ended
    /// (`session.turn_completed` or `session.turn_failed`, ADR 0009), with the
    /// bound attempt's `execution_id` when there is one, and counts the turn
    /// out. A turn of a session that is not current, or that is opening or
    /// closing, is nobody's result and is dropped. The text is cut to
    /// `MAX_TURN_TEXT_CHARS`.
    pub fn record_turn(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        outcome: &TurnOutcome,
        correlation_id: &CorrelationId,
    ) {
        let now = self.clock.now();
        {
            let mut guard = self.lock();
            let registry = &mut *guard;
            let Some(entry) = current_mut(registry, agent_id, session_id) else {
                return;
            };
            if entry.state != SessionState::Active {
                return;
            }
            entry.turns_in_flight = entry.turns_in_flight.saturating_sub(1);
            entry.last_activity = now;
            entry.terminal_turn = false;
            // An input the runtime queued starts running when this turn ends.
            let queued = if entry.turns_in_flight > 0 {
                let correlation = entry
                    .turn_correlation
                    .clone()
                    .unwrap_or_else(|| correlation_id.clone());
                Some(TurnRef::of(entry, &correlation))
            } else {
                None
            };
            let mut payload = json!({
                "session_id": entry.session_id.as_str(),
                "agent_id": agent_id.as_str(),
                "runtime_id": entry.runtime_id.as_str(),
            });
            if let Some(execution_id) = &entry.execution {
                payload["execution_id"] = json!(execution_id.as_str());
            }
            let event_type = match outcome {
                TurnOutcome::Completed { result } => {
                    if let Some(result) = result {
                        let (text, truncated) = bounded(result);
                        payload["result"] = json!(text);
                        payload["result_truncated"] = json!(truncated);
                    }
                    event_types::SESSION_TURN_COMPLETED
                }
                TurnOutcome::Failed { cause } => {
                    payload["cause"] = json!(cause.kind.as_str());
                    payload["message"] = json!(bounded(&cause.message).0);
                    // What kind of failure it is, as the runtime's text says
                    // (WIT-58): every subscriber reads it in the same fact.
                    let classified =
                        crate::runtime_error::classify(cause.kind.as_str(), &cause.message);
                    payload["error_kind"] = json!(classified.kind.as_str());
                    payload["retryable"] = json!(classified.kind.retryable());
                    if let Some(status) = classified.http_status {
                        payload["http_status"] = json!(status);
                    }
                    if let Some(code) = classified.provider_code {
                        payload["provider_code"] = json!(code);
                    }
                    event_types::SESSION_TURN_FAILED
                }
            };
            self.enqueue(event_type, correlation_id, payload);
            if let Some(state) = registry.work.get_mut(agent_id) {
                if let Some(change) = state.tracker.turn_ended(outcome, now) {
                    state.previous_turn = None;
                    self.enqueue_work(agent_id, state, &change);
                }
                if let Some(turn) = queued
                    && let Some(change) = state.tracker.turn_started(now)
                {
                    state.previous_turn = state.turn.replace(turn);
                    self.enqueue_work(agent_id, state, &change);
                }
            }
        }
        self.flush();
    }

    /// The Agent's work phase and progress (ADR 0018), with the ids of the
    /// turn they describe. An Agent with no turn since its session opened,
    /// or with no session, has none.
    pub fn work(&self, agent_id: &AgentId) -> AgentWork {
        let registry = self.lock();
        let Some(state) = registry.work.get(agent_id) else {
            return AgentWork::default();
        };
        let turn = state.turn.as_ref();
        AgentWork {
            snapshot: state.tracker.snapshot(),
            session_id: turn.map(|turn| turn.session_id.clone()),
            execution_id: turn.and_then(|turn| turn.execution_id.clone()),
            task_id: turn.and_then(|turn| turn.task_id.clone()),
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

    /// Drops the output and the terminal bytes of a removed Agent.
    pub fn forget_output(&self, agent_id: &AgentId) {
        let mut registry = self.lock();
        registry.outputs.remove(agent_id);
        registry.terminals.remove(agent_id);
        registry.work.remove(agent_id);
    }

    /// The Agent's `ACTIVE` terminal session, if it has one.
    pub fn active_terminal(&self, agent_id: &AgentId) -> Option<ActiveTerminal> {
        let registry = self.lock();
        let entry = registry.sessions.get(agent_id)?;
        if entry.state != SessionState::Active
            || entry.interaction != InteractionMode::Terminal
            || entry.releasing
        {
            return None;
        }
        Some(ActiveTerminal {
            info: TerminalInfo {
                session_id: entry.session_id.clone(),
                size: entry.terminal_size,
            },
            runtime: entry.runtime.clone()?,
        })
    }

    /// Keeps bytes the session's console produced, unless the session is no
    /// longer the Agent's current one: the bytes of an old session are dropped.
    pub fn record_terminal(&self, agent_id: &AgentId, session_id: &SessionId, bytes: &[u8]) {
        let now = self.clock.now();
        let mut registry = self.lock();
        let Some(entry) = current_mut(&mut registry, agent_id, session_id) else {
            return;
        };
        entry.last_activity = now;
        if let Some(stream) = registry
            .terminals
            .get_mut(agent_id)
            .filter(|stream| stream.session_id == *session_id)
        {
            stream.buffer.push(bytes);
            self.terminal_changed.notify_all();
        }
    }

    /// Counts typing into the session's terminal as activity, before it
    /// reaches the process; whether it may go on. `false`, with nothing
    /// recorded, when the session is not the Agent's current `ACTIVE` one or
    /// an idle release already claimed it: the input must then be refused, so
    /// a release never cuts what was just typed.
    pub fn record_terminal_input(&self, agent_id: &AgentId, session_id: &SessionId) -> bool {
        let now = self.clock.now();
        match current_mut(&mut self.lock(), agent_id, session_id) {
            Some(entry) if entry.state == SessionState::Active && !entry.releasing => {
                entry.last_activity = now;
                true
            }
            _ => false,
        }
    }

    /// The terminal of the Agent's current session asks `prompt`, or no
    /// longer asks anything (`None`): the user typed Enter or Esc into it
    /// (QA-001). Publishes `agent.terminal_prompt` when that changes; a
    /// stale session changes nothing.
    pub fn record_terminal_prompt(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        prompt: Option<TerminalPrompt>,
        correlation_id: &CorrelationId,
    ) {
        {
            let mut registry = self.lock();
            let Some(entry) = current_mut(&mut registry, agent_id, session_id) else {
                return;
            };
            if entry.terminal_prompt == prompt {
                return;
            }
            entry.terminal_prompt = prompt;
            self.enqueue(
                event_types::AGENT_TERMINAL_PROMPT,
                correlation_id,
                json!({
                    "agent_id": agent_id.as_str(),
                    "session_id": session_id.as_str(),
                    "prompt": prompt.map(TerminalPrompt::as_str),
                }),
            );
        }
        self.flush();
    }

    /// The question the terminal of the Agent's live session asks, if any.
    pub fn terminal_prompt(&self, agent_id: &AgentId) -> Option<TerminalPrompt> {
        self.lock()
            .sessions
            .get(agent_id)
            .filter(|entry| matches!(entry.state, SessionState::Opening | SessionState::Active))
            .and_then(|entry| entry.terminal_prompt)
    }

    /// Remembers the size last given to the session's console.
    pub fn set_terminal_size(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        size: TerminalSize,
    ) {
        if let Some(entry) = current_mut(&mut self.lock(), agent_id, session_id) {
            entry.terminal_size = size;
        }
    }

    /// At most `max_bytes` bytes of the session's terminal from the cursor
    /// `after` (see `TerminalBuffer::since`), also after the session ended.
    /// Returns at once when there are bytes to read, or when the session is
    /// over and nothing is left (`ended`); otherwise it waits for bytes or for
    /// the removal of the session, at most `wait`, holding no lock while it
    /// waits. The session is over once it is removed (`finish` or `discard`),
    /// which happens after its process ended and its last bytes were kept; one
    /// that is only closing may still print, so its readers keep waiting. A
    /// session that is not the Agent's latest terminal session is `ended` and
    /// shows nothing, never an error: a late reader stops quietly.
    pub fn read_terminal(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        after: Option<u64>,
        max_bytes: usize,
        wait: Duration,
    ) -> TerminalSlice {
        let cursor = after.unwrap_or(0);
        let registry = self.lock();
        let (registry, _) = self
            .terminal_changed
            .wait_timeout_while(registry, wait, |registry| {
                let registered = current(registry, agent_id, session_id).is_some();
                stream(registry, agent_id, session_id)
                    .is_some_and(|stream| stream.buffer.end() == cursor && registered)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let Some(stream) = stream(&registry, agent_id, session_id) else {
            return TerminalSlice {
                next: cursor,
                ended: true,
                ..TerminalSlice::default()
            };
        };
        let mut slice = stream.buffer.since(after, max_bytes);
        slice.ended =
            current(&registry, agent_id, session_id).is_none() && slice.next >= stream.buffer.end();
        slice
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

    /// The Agents that still have a session, whatever its state.
    pub fn open_sessions(&self) -> Vec<AgentId> {
        self.lock().sessions.keys().cloned().collect()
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

    /// Clears the Agent's work state when its session ends; the turn it
    /// described stays in the event.
    fn end_work(
        &self,
        registry: &mut Registry,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) {
        let now = self.clock.now();
        let Some(state) = registry.work.get_mut(agent_id) else {
            return;
        };
        if let Some(change) = state.tracker.session_ended(now) {
            if let Some(turn) = state.turn.as_mut() {
                turn.correlation_id = correlation_id.clone();
            }
            self.enqueue_work(agent_id, state, &change);
        }
        // Nothing of the ended session is current, changed or not.
        state.turn = None;
        state.previous_turn = None;
    }

    /// `agent.phase_changed` and/or `agent.progress_changed` for one change
    /// of the turn the state describes.
    fn enqueue_work(&self, agent_id: &AgentId, state: &WorkState, change: &WorkChange) {
        if let Some(turn) = &state.turn {
            self.enqueue_work_for(agent_id, turn, change);
        }
    }

    /// The events of one change, each with the whole snapshot after it, so a
    /// reader can apply either; `turn` gives the ids and the correlation.
    fn enqueue_work_for(&self, agent_id: &AgentId, turn: &TurnRef, change: &WorkChange) {
        let after = &change.after;
        let mut payload = json!({
            "agent_id": agent_id.as_str(),
            "session_id": turn.session_id.as_str(),
            "runtime_id": turn.runtime_id.as_str(),
            "reason": change.reason.as_str(),
            "revision": after.revision,
            "turn": after.turn.as_str(),
            "phase": phase_value(after.phase),
            "progress": progress_value(after.progress),
        });
        if let Some(execution_id) = &turn.execution_id {
            payload["execution_id"] = json!(execution_id.as_str());
        }
        if let Some(task_id) = &turn.task_id {
            payload["task_id"] = json!(task_id.as_str());
        }
        if change.phase_changed() {
            let mut phase = payload.clone();
            phase["from"] = phase_value(change.before.phase);
            phase["to"] = phase_value(after.phase);
            self.enqueue(
                event_types::AGENT_PHASE_CHANGED,
                &turn.correlation_id,
                phase,
            );
        }
        if change.progress_changed() {
            payload["from"] = progress_value(change.before.progress);
            payload["to"] = progress_value(after.progress);
            self.enqueue(
                event_types::AGENT_PROGRESS_CHANGED,
                &turn.correlation_id,
                payload,
            );
        }
    }
}

impl TurnRef {
    fn of(entry: &Entry, correlation_id: &CorrelationId) -> Self {
        Self {
            session_id: entry.session_id.clone(),
            runtime_id: entry.runtime_id.clone(),
            execution_id: entry.execution.clone(),
            task_id: entry.task_id.clone(),
            correlation_id: correlation_id.clone(),
        }
    }

    /// The session alone, for a snapshot that describes no turn.
    fn without_turn(self) -> Self {
        Self {
            execution_id: None,
            task_id: None,
            ..self
        }
    }
}

fn phase_value(phase: Option<crate::work::WorkPhase>) -> Value {
    phase.map_or(Value::Null, |phase| json!(phase.as_str()))
}

fn progress_value(progress: Option<crate::work::StepProgress>) -> Value {
    progress.map_or(
        Value::Null,
        |progress| json!({ "completed": progress.completed, "total": progress.total }),
    )
}

/// Whether the Agent's `ACTIVE` session has no turn of `execution_id` (or no
/// binding at all) running.
fn turns_done(registry: &Registry, agent_id: &AgentId, execution_id: &ExecutionId) -> bool {
    let Some(entry) = registry
        .sessions
        .get(agent_id)
        .filter(|entry| entry.state == SessionState::Active)
    else {
        return false;
    };
    match &entry.execution {
        Some(bound) if bound == execution_id => entry.turns_in_flight == 0,
        Some(_) => false,
        None => true,
    }
}

fn unbind(registry: &mut Registry, agent_id: &AgentId, execution_id: &ExecutionId) {
    if let Some(entry) = registry.sessions.get_mut(agent_id)
        && entry.execution.as_ref() == Some(execution_id)
    {
        entry.execution = None;
        entry.task_id = None;
        entry.heartbeat = None;
    }
}

/// A task typed into a terminal session and how long its terminal has been quiet.
pub struct TerminalTurn {
    pub session_id: SessionId,
    pub correlation_id: CorrelationId,
    pub quiet_ms: u64,
}

/// The session of a turn the Core starts: the one `send` goes to.
pub struct TurnTicket {
    pub session_id: SessionId,
    pub runtime: Arc<dyn RuntimeSession>,
}

fn no_active_session(agent_id: &AgentId, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!("Agent {agent_id} has no active session to take the input"),
        correlation_id,
    )
    .with_remediation("Start the agent and wait until it is READY.")
}

/// `ACTIVE`, no attempt bound, no turn in flight, no release claimed and not
/// held by a pause.
fn is_unused(entry: &Entry) -> bool {
    entry.state == SessionState::Active
        && entry.execution.is_none()
        && entry.turns_in_flight == 0
        && !entry.releasing
        && !entry.held
}

fn being_held(agent_id: &AgentId, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!("Agent {agent_id} is paused and takes no input"),
        correlation_id,
    )
    .with_remediation("Resume the agent first.")
}

fn being_released(agent_id: &AgentId, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!("Agent {agent_id} is being stopped after staying idle and takes no input"),
        correlation_id,
    )
    .with_remediation("Start the agent again once it is STOPPED.")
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

fn push_feed(
    registry: &mut Registry,
    agent_id: &AgentId,
    entry: &FeedEntry,
    now: Timestamp,
) -> Option<String> {
    let buffer = registry.outputs.get_mut(agent_id)?;
    let line = entry.to_line(now);
    buffer.push_at(OutputStream::Event, &line, now);
    Some(line)
}

/// The Agent's terminal bytes, if they are those of `session_id`.
fn stream<'a>(
    registry: &'a Registry,
    agent_id: &AgentId,
    session_id: &SessionId,
) -> Option<&'a TerminalStream> {
    registry
        .terminals
        .get(agent_id)
        .filter(|stream| stream.session_id == *session_id)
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
    });
    // A per-turn session has no process between turns.
    if let Some(process_id) = runtime.process_id() {
        payload["process_id"] = json!(process_id.as_str());
    }
    if let Some(reason) = reason {
        payload["reason"] = json!(reason);
    }
    payload
}

/// `text` cut to `MAX_TURN_TEXT_CHARS`, and whether it was cut.
fn bounded(text: &str) -> (String, bool) {
    match text.char_indices().nth(MAX_TURN_TEXT_CHARS) {
        Some((end, _)) => (text[..end].to_owned(), true),
        None => (text.to_owned(), false),
    }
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

    fn task() -> TaskId {
        TaskId::from_string("task-1")
    }

    fn runtime_id() -> RuntimeId {
        RuntimeId::parse("test-runtime", &cid()).unwrap()
    }

    fn registry() -> (SessionRegistry, Arc<RecordingEventBus>) {
        let (registry, bus, _slots) = registry_with_limit(2);
        (registry, bus)
    }

    fn registry_with_limit(
        limit: usize,
    ) -> (SessionRegistry, Arc<RecordingEventBus>, Arc<ProcessSlots>) {
        let bus = Arc::new(RecordingEventBus::new());
        let slots = ProcessSlots::new(limit);
        let registry = SessionRegistry::new(
            bus.clone(),
            Arc::new(FakeClock::new(1_000)),
            Arc::new(SequentialIds::new("session")),
            slots.clone(),
        );
        (registry, bus, slots)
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
        let session = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();

        let error = registry.activate(&agent, &session, &cid()).unwrap_err();

        assert_eq!(error.code(), "session.no_process");
        assert!(registry.active_runtime(&agent).is_none());
        assert!(bus.published().is_empty());
    }

    #[test]
    fn one_session_per_agent_until_the_previous_one_is_finished() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let first = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();

        let refused = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap_err();
        assert_eq!(refused.code(), "agent.state_conflict");

        registry.discard(&agent, &first);
        let second = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn opened_lost_and_closed_sessions_publish_their_facts() {
        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let runtime = Arc::new(FakeRuntimeSession::new("process-1"));

        let first = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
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

        let second = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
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
    fn a_turn_is_published_only_for_the_current_active_session() {
        use crate::runtime::{TurnFailure, TurnFailureKind};

        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let runtime = Arc::new(FakeRuntimeSession::new("process-1"));
        let completed = TurnOutcome::Completed {
            result: Some("é".repeat(MAX_TURN_TEXT_CHARS + 1)),
        };
        let session = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        registry
            .attach(&agent, &session, runtime.clone(), &cid())
            .unwrap();
        registry.record_turn(&agent, &session, &completed, &cid());
        assert!(
            !types(&bus).contains(&event_types::SESSION_TURN_COMPLETED),
            "an OPENING session has no turns to report"
        );
        registry.activate(&agent, &session, &cid()).unwrap();
        bus.clear();

        registry.record_turn(&agent, &session, &completed, &cid());
        registry.record_turn(
            &agent,
            &SessionId::from_string("an-older-session"),
            &completed,
            &cid(),
        );
        registry.record_turn(
            &agent,
            &session,
            &TurnOutcome::Failed {
                cause: TurnFailure {
                    kind: TurnFailureKind::Interrupted,
                    message: "Interrupted".to_owned(),
                },
            },
            &cid(),
        );

        let published = bus.published();
        assert_eq!(
            types(&bus),
            [
                event_types::SESSION_TURN_COMPLETED,
                event_types::SESSION_TURN_FAILED
            ]
        );
        let result = published[0].payload["result"].as_str().unwrap();
        assert_eq!(result.chars().count(), MAX_TURN_TEXT_CHARS);
        assert_eq!(published[0].payload["result_truncated"], true);
        assert_eq!(published[0].payload["session_id"], session.as_str());
        assert_eq!(published[1].payload["cause"], "interrupted");
        assert_eq!(published[1].payload["message"], "Interrupted");
    }

    #[test]
    fn a_session_is_live_only_while_it_is_opening_or_active() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let runtime = Arc::new(FakeRuntimeSession::new("process-1"));
        let other_agent = AgentId::from_string("agent-2");
        let stranger = SessionId::from_string("never-opened");
        assert!(!registry.is_live(&agent, &stranger), "no session yet");

        let opening = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        assert!(registry.is_live(&agent, &opening), "OPENING");
        assert!(!registry.is_live(&agent, &stranger), "another session id");
        assert!(!registry.is_live(&other_agent, &opening), "another agent");

        registry
            .attach(&agent, &opening, runtime.clone(), &cid())
            .unwrap();
        registry.activate(&agent, &opening, &cid()).unwrap();
        assert!(registry.is_live(&agent, &opening), "ACTIVE");

        let CloseTicket::Owned { .. } = registry.begin_close(&agent) else {
            panic!("an ACTIVE session is closed by its stop");
        };
        assert!(!registry.is_live(&agent, &opening), "CLOSING");
        registry.finish(&agent, &opening, &cid());
        assert!(!registry.is_live(&agent, &opening), "finished");

        let lost = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        registry.attach(&agent, &lost, runtime, &cid()).unwrap();
        registry.activate(&agent, &lost, &cid()).unwrap();
        assert!(registry.mark_lost(&agent, &lost, "exit", &cid()));
        assert!(!registry.is_live(&agent, &lost), "LOST");
        registry.finish(&agent, &lost, &cid());

        let replaced = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        assert!(registry.is_live(&agent, &replaced));
        assert!(
            !registry.is_live(&agent, &lost),
            "an earlier session of the Agent"
        );
        registry.discard(&agent, &replaced);
        assert!(!registry.is_live(&agent, &replaced), "discarded");
    }

    #[test]
    fn a_stop_during_the_opening_cancels_it_and_waits_for_its_owner() {
        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();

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

        assert!(
            !registry.wait_until_finished(&agent, &session, Duration::from_millis(10)),
            "the wait gives up while the session is registered"
        );
        std::thread::scope(|scope| {
            let waiter = scope
                .spawn(|| registry.wait_until_finished(&agent, &session, Duration::from_secs(30)));
            registry.finish(&agent, &session, &cid());
            assert!(waiter.join().unwrap());
        });
        assert!(
            bus.published().is_empty(),
            "a session never opened is not announced"
        );
    }

    /// A slot is taken when the session opens and given back when its entry is
    /// removed, on every way a session can end.
    #[test]
    fn a_session_holds_its_slot_until_it_is_discarded_closed_or_lost() {
        let (registry, _bus, slots) = registry_with_limit(2);
        let agent = AgentId::from_string("agent-1");
        let runtime = Arc::new(FakeRuntimeSession::new("process-1"));

        let discarded = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        assert_eq!(slots.in_use(), 1);
        registry.discard(&agent, &discarded);
        assert_eq!(slots.in_use(), 0);

        let closed = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        registry
            .attach(&agent, &closed, runtime.clone(), &cid())
            .unwrap();
        registry.activate(&agent, &closed, &cid()).unwrap();
        assert!(matches!(
            registry.begin_close(&agent),
            CloseTicket::Owned { .. }
        ));
        assert_eq!(slots.in_use(), 1, "a closing session still has its process");
        registry.finish(&agent, &closed, &cid());
        assert_eq!(slots.in_use(), 0);

        let lost = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        registry.attach(&agent, &lost, runtime, &cid()).unwrap();
        registry.activate(&agent, &lost, &cid()).unwrap();
        assert!(registry.mark_lost(&agent, &lost, "exit", &cid()));
        registry.finish(&agent, &lost, &cid());
        assert_eq!(slots.in_use(), 0);
    }

    #[test]
    fn a_session_over_the_limit_is_refused_and_opens_nothing() {
        let (registry, bus, slots) = registry_with_limit(1);
        let first = AgentId::from_string("agent-1");
        let second = AgentId::from_string("agent-2");
        let kept = registry
            .open(&first, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();

        let refused = registry
            .open(&second, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap_err();

        assert_eq!(refused.code(), "resource.limit_reached");
        assert_eq!(slots.in_use(), 1);
        assert!(!registry.is_current(&second, &kept));
        // The per-Agent rule is checked first and takes no slot.
        let duplicate = registry
            .open(&first, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap_err();
        assert_eq!(duplicate.code(), "agent.state_conflict");
        assert_eq!(slots.in_use(), 1);

        registry.discard(&first, &kept);
        registry
            .open(&second, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        assert!(bus.published().is_empty());
    }

    #[test]
    fn an_exit_during_the_opening_keeps_the_session_from_becoming_active() {
        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        registry
            .attach(
                &agent,
                &session,
                Arc::new(FakeRuntimeSession::new("p")),
                &cid(),
            )
            .unwrap();

        assert!(
            !registry.mark_lost(&agent, &session, "exit", &cid()),
            "the opening belongs to its start"
        );
        let refused = registry.activate(&agent, &session, &cid()).unwrap_err();

        assert_eq!(refused.code(), "runtime.exited_unexpectedly");
        assert!(registry.active_runtime(&agent).is_none());
        assert!(registry.is_current(&agent, &session));
        registry.finish(&agent, &session, &cid());
        assert!(!registry.is_current(&agent, &session));
        assert!(bus.published().is_empty());
    }

    #[test]
    fn output_of_a_stale_session_is_ignored_and_survives_the_session() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();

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
    fn a_feed_entry_is_kept_in_order_with_the_text_and_a_stale_session_records_none() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        let entry = FeedEntry::Denied { call_id: None };

        registry.record_output(&agent, &session, OutputStream::Stdout, "before");
        let kept = registry.record_feed(&agent, &session, &entry);
        let stale = registry.record_feed(&agent, &SessionId::from_string("old"), &entry);
        registry.record_output(&agent, &session, OutputStream::Stdout, "after");
        let about_the_agent = registry.record_agent_feed(&agent, &entry);
        let unknown = registry.record_agent_feed(&AgentId::from_string("other"), &entry);

        let lines = registry.output(&agent, None).lines;
        let seen: Vec<_> = lines.iter().map(|line| (line.seq, line.stream)).collect();
        assert_eq!(
            seen,
            [
                (0, OutputStream::Stdout),
                (1, OutputStream::Event),
                (2, OutputStream::Stdout),
                (3, OutputStream::Event),
            ]
        );
        assert_eq!(kept.as_deref(), Some(lines[1].text.as_str()));
        assert_eq!(about_the_agent.as_deref(), Some(lines[3].text.as_str()));
        assert!(lines.iter().all(|line| line.at.is_some()));
        assert_eq!(stale, None, "a session that is not current records nothing");
        assert_eq!(unknown, None, "an Agent without an output records nothing");
        registry.discard(&agent, &session);
        assert_eq!(registry.record_feed(&agent, &session, &entry), None);
    }

    /// The shutdown cancels an opening whose runtime is attached and waiting
    /// for its handshake: the stop must still be able to reach that runtime.
    #[test]
    fn a_stop_after_the_shutdown_cancelled_the_opening_still_reaches_its_runtime() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        registry
            .attach(
                &agent,
                &session,
                Arc::new(FakeRuntimeSession::new("p")),
                &cid(),
            )
            .unwrap();
        registry.stop_accepting();

        let CloseTicket::Await {
            runtime: Some(runtime),
            ..
        } = registry.begin_close(&agent)
        else {
            panic!("the start that is waiting for its runtime must be cut short");
        };
        assert_eq!(runtime.process_id().unwrap().as_str(), "p");
    }

    #[test]
    fn the_shutdown_opens_no_session_and_cancels_the_ones_still_opening() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();

        assert_eq!(registry.stop_accepting(), std::slice::from_ref(&agent));
        let refused = registry
            .open(
                &AgentId::from_string("agent-2"),
                &runtime_id(),
                InteractionMode::Structured,
                &cid(),
            )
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

    /// A terminal session that is `ACTIVE` for `agent`.
    fn active_terminal_session(registry: &SessionRegistry, agent: &AgentId) -> SessionId {
        let session = registry
            .open(agent, &runtime_id(), InteractionMode::Terminal, &cid())
            .unwrap();
        registry
            .attach(
                agent,
                &session,
                Arc::new(FakeRuntimeSession::new("process-1")),
                &cid(),
            )
            .unwrap();
        registry.activate(agent, &session, &cid()).unwrap();
        session
    }

    const NO_WAIT: Duration = Duration::ZERO;

    #[test]
    fn terminal_bytes_are_read_by_offset_and_only_the_current_session_feeds_them() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let first = active_terminal_session(&registry, &agent);

        registry.record_terminal(&agent, &first, b"hello ");
        registry.record_terminal(&agent, &first, b"world");
        let all = registry.read_terminal(&agent, &first, None, 1024, NO_WAIT);
        assert_eq!(
            (all.data.as_slice(), all.next, all.dropped, all.ended),
            (&b"hello world"[..], 11, 0, false)
        );
        let part = registry.read_terminal(&agent, &first, Some(6), 3, NO_WAIT);
        assert_eq!((part.data.as_slice(), part.next), (&b"wor"[..], 9));

        registry.begin_close(&agent);
        registry.finish(&agent, &first, &cid());
        let second = active_terminal_session(&registry, &agent);
        registry.record_terminal(&agent, &first, b"late bytes of the old session");
        registry.record_terminal(&agent, &second, b"new");

        let current = registry.read_terminal(&agent, &second, None, 1024, NO_WAIT);
        assert_eq!(current.data, b"new", "a new session starts a fresh stream");
        let old = registry.read_terminal(&agent, &first, None, 1024, NO_WAIT);
        assert_eq!(
            (old.data.len(), old.ended),
            (0, true),
            "the old session shows nothing and is over"
        );
    }

    #[test]
    fn one_agents_terminal_never_shows_another_agents_bytes() {
        let (registry, _bus) = registry();
        let (one, other) = (
            AgentId::from_string("agent-1"),
            AgentId::from_string("agent-2"),
        );
        let session = active_terminal_session(&registry, &one);
        let other_session = active_terminal_session(&registry, &other);
        registry.record_terminal(&one, &session, b"secret");

        let crossed = registry.read_terminal(&other, &session, None, 1024, NO_WAIT);
        registry.record_terminal(&other, &session, b"injected");

        assert_eq!((crossed.data.len(), crossed.ended), (0, true));
        let own = registry.read_terminal(&other, &other_session, None, 1024, NO_WAIT);
        assert_eq!(own.data.len(), 0, "nothing was injected into the other");
    }

    #[test]
    fn the_bytes_outlive_their_session_until_a_session_of_another_mode_or_the_removal() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_terminal_session(&registry, &agent);
        registry.record_terminal(&agent, &session, b"goodbye");

        registry.begin_close(&agent);
        let closing = registry.read_terminal(&agent, &session, None, 1024, NO_WAIT);
        assert_eq!(
            (closing.data.as_slice(), closing.ended),
            (&b"goodbye"[..], false)
        );
        registry.finish(&agent, &session, &cid());

        let tail = registry.read_terminal(&agent, &session, Some(3), 2, NO_WAIT);
        assert_eq!(
            (tail.data.as_slice(), tail.ended),
            (&b"db"[..], false),
            "an ended session still has bytes to read"
        );
        let rest = registry.read_terminal(&agent, &session, Some(tail.next), 1024, NO_WAIT);
        assert_eq!((rest.data.as_slice(), rest.ended), (&b"ye"[..], true));

        let structured = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        assert!(
            registry
                .read_terminal(&agent, &session, None, 1024, NO_WAIT)
                .data
                .is_empty()
        );
        registry.discard(&agent, &structured);
        let again = active_terminal_session(&registry, &agent);
        registry.begin_close(&agent);
        registry.finish(&agent, &again, &cid());
        registry.forget_output(&agent);
        assert!(
            registry
                .read_terminal(&agent, &again, None, 1024, NO_WAIT)
                .ended
        );
    }

    #[test]
    fn a_reader_waits_for_bytes_and_a_write_wakes_it() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_terminal_session(&registry, &agent);

        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let started = std::time::Instant::now();
                let slice = registry.read_terminal(&agent, &session, None, 1024, WAITED);
                (slice, started.elapsed())
            });
            std::thread::sleep(Duration::from_millis(50));
            registry.record_terminal(&agent, &session, b"x");
            let (slice, took) = reader.join().unwrap();
            assert_eq!(slice.data, b"x");
            assert!(took < WAITED / 2, "the write woke the reader ({took:?})");
        });
    }

    /// Far longer than any test takes: a reader that is not woken fails.
    const WAITED: Duration = Duration::from_secs(20);

    #[test]
    fn a_reader_waiting_is_bounded_and_the_end_of_the_session_wakes_it() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_terminal_session(&registry, &agent);

        let started = std::time::Instant::now();
        let idle = registry.read_terminal(&agent, &session, None, 1024, Duration::from_millis(80));
        assert!(started.elapsed() >= Duration::from_millis(80));
        assert_eq!((idle.data.len(), idle.next, idle.ended), (0, 0, false));

        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let started = std::time::Instant::now();
                let slice = registry.read_terminal(&agent, &session, None, 1024, WAITED);
                (slice, started.elapsed())
            });
            std::thread::sleep(Duration::from_millis(50));
            registry.begin_close(&agent);
            std::thread::sleep(Duration::from_millis(50));
            assert!(
                !reader.is_finished(),
                "a session that is only closing may still print"
            );
            registry.finish(&agent, &session, &cid());
            let (slice, took) = reader.join().unwrap();
            assert!(slice.ended, "the session is over and nothing is left");
            assert!(took < WAITED / 2, "the end woke the reader ({took:?})");
        });
    }

    #[test]
    fn a_session_ended_from_its_terminal_is_closed_not_lost_and_only_one_caller_claims_it() {
        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let opening = registry
            .open(&agent, &runtime_id(), InteractionMode::Terminal, &cid())
            .unwrap();
        assert!(
            !registry.claim_ended(&agent, &opening),
            "a session still opening belongs to its start"
        );
        registry.discard(&agent, &opening);
        let session = active_terminal_session(&registry, &agent);

        assert!(!registry.claim_ended(&agent, &SessionId::from_string("other")));
        assert!(registry.claim_ended(&agent, &session));
        assert!(!registry.claim_ended(&agent, &session), "only once");
        assert!(
            registry.active_terminal(&agent).is_none(),
            "a closing session is no longer active"
        );
        assert!(
            !registry.mark_lost(&agent, &session, "late exit", &cid()),
            "the exit handling does not own it any more"
        );
        registry.finish(&agent, &session, &cid());

        assert_eq!(types(&bus), ["session.opened", "session.closed"]);
    }

    #[test]
    fn only_an_active_terminal_session_is_operable_and_its_size_is_remembered() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let structured = registry
            .open(&agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        registry
            .attach(
                &agent,
                &structured,
                Arc::new(FakeRuntimeSession::new("p")),
                &cid(),
            )
            .unwrap();
        registry.activate(&agent, &structured, &cid()).unwrap();
        assert!(registry.active_terminal(&agent).is_none(), "structured");
        registry.begin_close(&agent);
        registry.finish(&agent, &structured, &cid());

        let opening = registry
            .open(&agent, &runtime_id(), InteractionMode::Terminal, &cid())
            .unwrap();
        assert!(registry.active_terminal(&agent).is_none(), "still opening");
        registry.discard(&agent, &opening);
        let session = active_terminal_session(&registry, &agent);

        let active = registry.active_terminal(&agent).unwrap();
        assert_eq!(active.info.session_id, session);
        assert_eq!(active.info.size, TerminalSize::default());
        let resized = TerminalSize::parse(100, 30, &cid()).unwrap();
        registry.set_terminal_size(&agent, &SessionId::from_string("old"), resized);
        assert_eq!(
            registry.active_terminal(&agent).unwrap().info.size,
            TerminalSize::default(),
            "a size for another session changes nothing"
        );
        registry.set_terminal_size(&agent, &session, resized);
        assert_eq!(registry.active_terminal(&agent).unwrap().info.size, resized);
    }

    fn active_session(registry: &SessionRegistry, agent: &AgentId) -> SessionId {
        let runtime = Arc::new(FakeRuntimeSession::new("process-1"));
        let session = registry
            .open(agent, &runtime_id(), InteractionMode::Structured, &cid())
            .unwrap();
        registry.attach(agent, &session, runtime, &cid()).unwrap();
        registry.activate(agent, &session, &cid()).unwrap();
        session
    }

    fn completed() -> TurnOutcome {
        TurnOutcome::Completed {
            result: Some("done".to_owned()),
        }
    }

    #[test]
    fn an_execution_binds_only_to_an_idle_session_and_owns_its_turns() {
        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_session(&registry, &agent);
        let execution = ExecutionId::from_string("exec-1");
        assert!(registry.is_idle(&agent));

        registry.begin_turn(&agent, None, &cid()).unwrap();
        assert!(!registry.is_idle(&agent));
        let refused = registry
            .bind_execution(&agent, &execution, &task(), &cid())
            .err()
            .unwrap();
        assert_eq!(refused.code(), "runtime.turn_in_progress");

        registry.record_turn(&agent, &session, &completed(), &cid());
        assert!(registry.is_idle(&agent));
        let ticket = registry
            .bind_execution(&agent, &execution, &task(), &cid())
            .unwrap();
        assert_eq!(ticket.session_id, session);
        assert!(!registry.is_idle(&agent));

        let manual = registry.begin_turn(&agent, None, &cid()).err().unwrap();
        assert_eq!(manual.code(), "agent.state_conflict");
        let other = ExecutionId::from_string("exec-2");
        assert!(registry.begin_turn(&agent, Some(&other), &cid()).is_err());
        registry
            .begin_turn(&agent, Some(&execution), &cid())
            .unwrap();
        assert!(
            !registry.unbind_if_idle(&agent, &execution),
            "a turn of the attempt runs"
        );

        bus.clear();
        registry.record_turn(&agent, &session, &completed(), &cid());
        assert_eq!(bus.published()[0].payload["execution_id"], json!("exec-1"));
        assert!(registry.unbind_if_idle(&agent, &execution));
        assert!(registry.is_idle(&agent));
        bus.clear();
        registry.record_turn(&agent, &session, &completed(), &cid());
        assert_eq!(
            bus.published()[0].payload.get("execution_id"),
            None,
            "a turn after the binding is nobody's attempt"
        );
    }

    #[test]
    fn a_heartbeat_counts_only_for_the_attempt_bound_to_the_session_it_came_from() {
        let (registry, clock, _slots) = clocked_registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_session(&registry, &agent);
        let first = ExecutionId::from_string("exec-1");
        let second = ExecutionId::from_string("exec-2");

        registry.record_heartbeat(&agent, &session);
        assert_eq!(
            registry.heartbeat_of(&agent, &first),
            None,
            "no attempt is bound: a beat is nobody's"
        );

        registry
            .bind_execution(&agent, &first, &task(), &cid())
            .unwrap();
        assert_eq!(registry.heartbeat_of(&agent, &first), None, "none came yet");
        clock.advance(30_000);
        registry.record_heartbeat(&agent, &session);
        assert_eq!(
            registry.heartbeat_of(&agent, &first),
            Some(Timestamp::from_unix_millis(31_000))
        );
        clock.advance(30_000);
        registry.record_heartbeat(&agent, &SessionId::from_string("an-old-session"));
        assert_eq!(
            registry.heartbeat_of(&agent, &first),
            Some(Timestamp::from_unix_millis(31_000)),
            "a beat of another session changes nothing"
        );
        assert_eq!(
            registry.heartbeat_of(&agent, &second),
            None,
            "the beat belongs to the attempt bound when it came"
        );

        registry.unbind(&agent, &first);
        assert_eq!(registry.heartbeat_of(&agent, &first), None);
        registry
            .bind_execution(&agent, &second, &task(), &cid())
            .unwrap();
        assert_eq!(
            registry.heartbeat_of(&agent, &second),
            None,
            "the next attempt starts without the beats of the last"
        );
    }

    #[test]
    fn a_task_typed_into_a_terminal_is_quiet_once_nothing_is_printed_or_typed() {
        let (registry, clock, _slots) = clocked_registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_terminal_session(&registry, &agent);
        let execution = ExecutionId::from_string("exec-1");

        registry
            .bind_execution(&agent, &execution, &task(), &cid())
            .unwrap();
        assert!(
            registry
                .terminal_turn_of(&agent, &execution, clock.now())
                .is_none(),
            "no turn is typed in yet"
        );

        clock.set(2_000);
        registry
            .begin_turn(&agent, Some(&execution), &cid())
            .unwrap();
        clock.set(5_000);
        let quiet = registry
            .terminal_turn_of(&agent, &execution, clock.now())
            .unwrap();
        assert_eq!(
            (quiet.session_id.clone(), quiet.quiet_ms),
            (session.clone(), 3_000)
        );

        clock.set(6_000);
        registry.record_terminal(&agent, &session, b"working");
        clock.set(7_000);
        let quiet = registry
            .terminal_turn_of(&agent, &execution, clock.now())
            .unwrap();
        assert_eq!(
            quiet.quiet_ms, 1_000,
            "a printed byte restarts the quiet period"
        );

        registry.record_turn(&agent, &session, &completed(), &quiet.correlation_id);
        assert!(
            registry
                .terminal_turn_of(&agent, &execution, clock.now())
                .is_none(),
            "an ended turn is not watched"
        );
        assert!(registry.turns_done(&agent, &execution));
    }

    #[test]
    fn an_abandoned_turn_is_counted_out_and_a_session_that_ends_keeps_the_agent_bound() {
        let (registry, _bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_session(&registry, &agent);
        let execution = ExecutionId::from_string("exec-1");
        registry
            .bind_execution(&agent, &execution, &task(), &cid())
            .unwrap();
        registry
            .begin_turn(&agent, Some(&execution), &cid())
            .unwrap();

        registry.abandon_turn(&agent, &session);
        assert!(registry.unbind_if_idle(&agent, &execution));

        registry
            .bind_execution(&agent, &execution, &task(), &cid())
            .unwrap();
        registry
            .begin_turn(&agent, Some(&execution), &cid())
            .unwrap();
        let CloseTicket::Owned { session_id, .. } = registry.begin_close(&agent) else {
            panic!("the stop owns the active session");
        };
        assert!(
            !registry.unbind_if_idle(&agent, &execution),
            "a closing session belongs to its stop"
        );
        registry.finish(&agent, &session_id, &cid());
        assert!(!registry.unbind_if_idle(&agent, &execution));
        assert!(registry.begin_turn(&agent, None, &cid()).is_err());
    }

    fn clocked_registry() -> (SessionRegistry, Arc<FakeClock>, Arc<ProcessSlots>) {
        let clock = Arc::new(FakeClock::new(1_000));
        let slots = ProcessSlots::new(2);
        let registry = SessionRegistry::new(
            Arc::new(RecordingEventBus::new()),
            clock.clone(),
            Arc::new(SequentialIds::new("session")),
            slots.clone(),
        );
        (registry, clock, slots)
    }

    #[test]
    fn every_sign_of_use_moves_the_last_activity_and_a_session_in_use_is_never_idle() {
        let (registry, clock, _slots) = clocked_registry();
        let agent = AgentId::from_string("agent-1");
        clock.set(2_000);
        let session = active_session(&registry, &agent);
        assert_eq!(
            registry.idle_since(&agent),
            Some(Timestamp::from_unix_millis(2_000))
        );

        clock.set(3_000);
        registry.record_output(&agent, &session, OutputStream::Stdout, "working");
        assert_eq!(
            registry.idle_since(&agent),
            Some(Timestamp::from_unix_millis(3_000))
        );

        clock.set(4_000);
        registry.begin_turn(&agent, None, &cid()).unwrap();
        assert_eq!(registry.idle_since(&agent), None, "a turn in flight is use");
        clock.set(5_000);
        registry.record_turn(&agent, &session, &completed(), &cid());
        assert_eq!(
            registry.idle_since(&agent),
            Some(Timestamp::from_unix_millis(5_000))
        );

        let execution = ExecutionId::from_string("exec-1");
        registry
            .bind_execution(&agent, &execution, &task(), &cid())
            .unwrap();
        assert_eq!(registry.idle_since(&agent), None, "a bound attempt is use");
        registry.unbind(&agent, &execution);

        clock.set(6_000);
        registry.record_output(
            &AgentId::from_string("agent-2"),
            &session,
            OutputStream::Stdout,
            "x",
        );
        assert_eq!(
            registry.idle_since(&agent),
            Some(Timestamp::from_unix_millis(5_000)),
            "another Agent's output is not this one's activity"
        );
        assert_eq!(registry.idle_since(&AgentId::from_string("nobody")), None);
    }

    #[test]
    fn terminal_bytes_and_typed_input_are_activity() {
        let (registry, clock, _slots) = clocked_registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_terminal_session(&registry, &agent);
        clock.set(7_000);
        registry.record_terminal(&agent, &session, b"prompt");
        assert_eq!(
            registry.idle_since(&agent),
            Some(Timestamp::from_unix_millis(7_000))
        );
        clock.set(8_000);
        assert!(registry.record_terminal_input(&agent, &session));
        assert_eq!(
            registry.idle_since(&agent),
            Some(Timestamp::from_unix_millis(8_000))
        );
        clock.set(68_000);
        assert!(registry.claim_idle_release(&agent, 60_000, clock.now()));
        assert!(
            !registry.record_terminal_input(&agent, &session),
            "typing after the release was claimed is refused"
        );
    }

    /// QA-001: the terminal's question is kept until answered, published
    /// once per change, and gone with the session; a stale one is ignored.
    #[test]
    fn a_terminal_question_is_published_once_per_change_and_ends_with_its_session() {
        let (registry, bus) = registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_terminal_session(&registry, &agent);
        let prompts = |bus: &RecordingEventBus| {
            bus.published()
                .into_iter()
                .filter(|event| event.event_type == event_types::AGENT_TERMINAL_PROMPT)
                .map(|event| event.payload["prompt"].clone())
                .collect::<Vec<_>>()
        };

        let asked = Some(TerminalPrompt::TrustFolder);
        registry.record_terminal_prompt(&agent, &session, asked, &cid());
        registry.record_terminal_prompt(&agent, &session, asked, &cid());
        assert_eq!(registry.terminal_prompt(&agent), asked);
        let stale = SessionId::from_string("an-older-session");
        registry.record_terminal_prompt(&agent, &stale, None, &cid());
        assert_eq!(registry.terminal_prompt(&agent), asked);

        registry.record_terminal_prompt(&agent, &session, None, &cid());
        assert_eq!(registry.terminal_prompt(&agent), None);
        assert_eq!(prompts(&bus), [json!("trust_folder"), Value::Null]);

        registry.record_terminal_prompt(&agent, &session, asked, &cid());
        registry.begin_close(&agent);
        assert_eq!(
            registry.terminal_prompt(&agent),
            None,
            "a closing session asks nothing"
        );
    }

    #[test]
    fn a_release_is_claimed_only_after_the_idle_time_and_then_fences_every_new_use() {
        let (registry, clock, _slots) = clocked_registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_session(&registry, &agent);
        let idle_for: u64 = 60_000;

        clock.set(61_000 - 1);
        assert!(!registry.claim_idle_release(&agent, idle_for, clock.now()));
        assert!(registry.is_idle(&agent), "nothing was claimed");

        clock.set(61_000);
        assert!(registry.claim_idle_release(&agent, idle_for, clock.now()));
        assert!(
            !registry.claim_idle_release(&agent, idle_for, clock.now()),
            "claimed once"
        );
        assert_eq!(registry.idle_since(&agent), None);
        assert!(
            !registry.is_idle(&agent),
            "the dispatcher sees no free Agent"
        );
        let input = registry.begin_turn(&agent, None, &cid()).err().unwrap();
        assert_eq!(input.code(), "agent.state_conflict");
        assert!(input.message().contains("idle"));
        assert!(
            registry
                .bind_execution(&agent, &ExecutionId::from_string("exec-1"), &task(), &cid())
                .is_err()
        );

        registry.cancel_idle_release(&agent);
        assert!(
            registry.is_idle(&agent),
            "a cancelled claim gives the session back"
        );
        registry.begin_turn(&agent, None, &cid()).unwrap();
        assert!(
            !registry.claim_idle_release(&agent, idle_for, clock.now()),
            "a session with a turn in flight is never claimed"
        );
        registry.record_turn(&agent, &session, &completed(), &cid());
    }

    /// ADR 0035: a pause holds only an idle structured session, and while it
    /// is held nothing starts on it and no idle release can claim it.
    #[test]
    fn a_hold_is_taken_only_by_an_idle_session_and_then_fences_every_new_use() {
        let (registry, clock, _slots) = clocked_registry();
        let agent = AgentId::from_string("agent-1");
        let session = active_session(&registry, &agent);

        registry.begin_turn(&agent, None, &cid()).unwrap();
        assert!(!registry.hold_if_idle(&agent), "a turn is running");
        registry.record_turn(&agent, &session, &completed(), &cid());

        assert!(registry.hold_if_idle(&agent));
        assert!(
            !registry.hold_if_idle(&agent),
            "a held session is not idle, so it is held once"
        );
        assert!(
            !registry.is_idle(&agent),
            "the dispatcher sees no free Agent"
        );
        let input = registry.begin_turn(&agent, None, &cid()).err().unwrap();
        assert_eq!(input.code(), "agent.state_conflict");
        assert!(input.message().contains("paused"), "{}", input.message());
        assert!(
            registry
                .bind_execution(&agent, &ExecutionId::from_string("exec-1"), &task(), &cid())
                .is_err(),
            "a Task cannot bind to a held session"
        );
        clock.advance(10 * 60_000);
        assert_eq!(
            registry.idle_since(&agent),
            None,
            "a held session is never idle"
        );
        assert!(
            !registry.claim_idle_release(&agent, 60_000, clock.now()),
            "no idle release claims a paused Agent, however long it stays so"
        );
    }

    #[test]
    fn releasing_a_hold_makes_the_session_usable_and_counts_as_use_now() {
        let (registry, clock, _slots) = clocked_registry();
        let agent = AgentId::from_string("agent-1");
        active_session(&registry, &agent);
        assert!(registry.hold_if_idle(&agent));

        clock.advance(30 * 60_000);
        registry.release_hold(&agent);

        assert!(registry.is_idle(&agent));
        assert_eq!(
            registry.idle_since(&agent),
            Some(clock.now()),
            "the pause is not idle time: a resumed Agent is not released at once"
        );
        assert!(!registry.claim_idle_release(&agent, 60_000, clock.now()));
        registry.begin_turn(&agent, None, &cid()).unwrap();

        // Releasing what is not held, or of an Agent without a session, is a no-op.
        registry.release_hold(&agent);
        registry.release_hold(&AgentId::from_string("nobody"));
        assert!(!registry.hold_if_idle(&AgentId::from_string("nobody")));
    }

    #[test]
    fn a_terminal_session_is_never_held() {
        let (registry, _clock, _slots) = clocked_registry();
        let agent = AgentId::from_string("agent-1");
        active_terminal_session(&registry, &agent);

        assert!(
            !registry.hold_if_idle(&agent),
            "the user types into a terminal session: Cortex cannot hold it"
        );
        assert!(registry.is_idle(&agent));
    }

    #[test]
    fn a_claimed_terminal_session_shows_no_terminal() {
        let (registry, clock, _slots) = clocked_registry();
        let agent = AgentId::from_string("agent-1");
        active_terminal_session(&registry, &agent);
        clock.advance(60_000);
        assert!(registry.active_terminal(&agent).is_some());

        assert!(registry.claim_idle_release(&agent, 60_000, clock.now()));

        assert!(registry.active_terminal(&agent).is_none());
    }

    mod work {
        use super::*;
        use crate::work::{
            AgentWork, PlanStepStatus, RuntimeActivity, ToolDetail, ToolKind, WorkPhase, WorkTurn,
        };

        fn edit(call_id: &str) -> RuntimeActivity {
            RuntimeActivity::ToolStarted {
                call_id: call_id.to_owned(),
                tool: ToolKind::Edit,
                detail: ToolDetail::default(),
            }
        }

        fn work_events(bus: &RecordingEventBus) -> Vec<Event> {
            bus.published()
                .into_iter()
                .filter(|event| {
                    event.event_type == event_types::AGENT_PHASE_CHANGED
                        || event.event_type == event_types::AGENT_PROGRESS_CHANGED
                })
                .collect()
        }

        #[test]
        fn a_turn_publishes_its_phases_and_progress_with_the_turn_ids() {
            let (registry, bus) = registry();
            let agent = AgentId::from_string("agent-1");
            let session = active_session(&registry, &agent);
            let execution = ExecutionId::from_string("exec-1");
            registry
                .bind_execution(&agent, &execution, &task(), &cid())
                .unwrap();
            bus.clear();

            registry
                .begin_turn(
                    &agent,
                    Some(&execution),
                    &CorrelationId::generate(&SequentialIds::new("turn")),
                )
                .unwrap();
            registry.record_activity(
                &agent,
                &session,
                &RuntimeActivity::PlanUpdated {
                    steps: vec![PlanStepStatus::Completed, PlanStepStatus::Pending],
                },
            );
            registry.record_activity(&agent, &session, &edit("c1"));
            registry.record_turn(&agent, &session, &completed(), &cid());

            let events = work_events(&bus);
            let summary: Vec<_> = events
                .iter()
                .map(|event| {
                    (
                        event.event_type,
                        event.payload["from"].clone(),
                        event.payload["to"].clone(),
                        event.payload["reason"].clone(),
                    )
                })
                .collect();
            assert_eq!(
                summary,
                [
                    (
                        event_types::AGENT_PHASE_CHANGED,
                        json!(null),
                        json!("unclassified"),
                        json!("turn_started")
                    ),
                    (
                        event_types::AGENT_PHASE_CHANGED,
                        json!("unclassified"),
                        json!("planning"),
                        json!("plan_updated")
                    ),
                    (
                        event_types::AGENT_PROGRESS_CHANGED,
                        json!(null),
                        json!({ "completed": 1, "total": 2 }),
                        json!("plan_updated")
                    ),
                    (
                        event_types::AGENT_PHASE_CHANGED,
                        json!("planning"),
                        json!("writing_code"),
                        json!("tool_edit")
                    ),
                    (
                        event_types::AGENT_PHASE_CHANGED,
                        json!("writing_code"),
                        json!("finished"),
                        json!("turn_completed")
                    ),
                ]
            );
            let revisions: Vec<u64> = events
                .iter()
                .map(|event| event.payload["revision"].as_u64().unwrap())
                .collect();
            assert_eq!(
                revisions,
                [1, 2, 2, 3, 4],
                "one fact, one revision, two events"
            );
            for event in &events {
                assert_eq!(event.payload["agent_id"], "agent-1");
                assert_eq!(event.payload["session_id"], session.as_str());
                assert_eq!(event.payload["execution_id"], "exec-1");
                assert_eq!(event.payload["task_id"], "task-1");
                assert_eq!(event.correlation_id.as_str(), "turn-1");
                assert_eq!(event.source, SOURCE);
            }
            assert_eq!(events[4].payload["turn"], "completed");
            assert_eq!(
                events[4].payload["progress"],
                json!({ "completed": 1, "total": 2 })
            );

            let work = registry.work(&agent);
            assert_eq!(work.snapshot.phase, Some(WorkPhase::Finished));
            assert_eq!(work.snapshot.revision, 4);
            assert_eq!(work.task_id, Some(task()));
            assert_eq!(work.execution_id, Some(execution.clone()));
            assert!(
                registry.unbind_if_idle(&agent, &execution),
                "the turn ended, the attempt can go"
            );
            assert_eq!(
                registry.work(&agent).task_id,
                Some(task()),
                "the finished phase still names the Task it finished"
            );
        }

        #[test]
        fn a_repeated_phase_publishes_nothing_and_a_stale_fact_is_ignored() {
            let (registry, bus) = registry();
            let agent = AgentId::from_string("agent-1");
            let session = active_session(&registry, &agent);
            registry.record_activity(&agent, &session, &edit("before"));
            assert!(work_events(&bus).is_empty(), "no turn runs");

            registry.begin_turn(&agent, None, &cid()).unwrap();
            registry.record_activity(&agent, &session, &edit("c1"));
            bus.clear();
            registry.record_activity(&agent, &session, &edit("c2"));
            registry.record_activity(
                &agent,
                &SessionId::from_string("an-older-session"),
                &RuntimeActivity::PermissionDenied { call_id: None },
            );
            assert!(work_events(&bus).is_empty());
            assert_eq!(
                registry.work(&agent).snapshot.phase,
                Some(WorkPhase::WritingCode)
            );

            registry.record_turn(&agent, &session, &completed(), &cid());
            bus.clear();
            registry.record_activity(&agent, &session, &edit("late"));
            assert!(
                work_events(&bus).is_empty(),
                "a late fact never reopens the turn"
            );
            assert_eq!(
                registry.work(&agent).snapshot.phase,
                Some(WorkPhase::Finished)
            );
        }

        #[test]
        fn a_task_turn_that_is_never_sent_gives_back_the_ids_of_the_turn_before() {
            let (registry, bus) = registry();
            let agent = AgentId::from_string("agent-1");
            let session = active_session(&registry, &agent);
            registry.begin_turn(&agent, None, &cid()).unwrap();
            registry.record_turn(&agent, &session, &completed(), &cid());
            let execution = ExecutionId::from_string("exec-b");
            registry
                .bind_execution(&agent, &execution, &TaskId::from_string("task-b"), &cid())
                .unwrap();
            let ticket = registry
                .begin_turn(&agent, Some(&execution), &cid())
                .unwrap();
            assert_eq!(
                registry.work(&agent).task_id,
                Some(TaskId::from_string("task-b"))
            );

            registry.abandon_turn(&agent, &ticket.session_id);

            let work = registry.work(&agent);
            assert_eq!(work.snapshot.phase, Some(WorkPhase::Finished));
            assert_eq!(work.task_id, None, "the finished turn was no Task's");
            assert_eq!(work.execution_id, None);
            let last = work_events(&bus).pop().unwrap();
            assert_eq!(last.payload["reason"], "turn_not_started");
            assert_eq!(last.payload.get("task_id"), None);
        }

        #[test]
        fn the_ids_of_an_abandoned_first_turn_never_outlive_the_session() {
            let (registry, bus) = registry();
            let agent = AgentId::from_string("agent-1");
            let session = active_session(&registry, &agent);
            let ticket = registry.begin_turn(&agent, None, &cid()).unwrap();
            registry.abandon_turn(&agent, &ticket.session_id);
            let reverted = work_events(&bus).pop().unwrap();
            assert_eq!(reverted.payload["session_id"], session.as_str());
            assert_eq!(reverted.payload["to"], json!(null));
            assert_eq!(registry.work(&agent).session_id, None);

            registry.begin_turn(&agent, None, &cid()).unwrap();
            registry.record_turn(&agent, &session, &completed(), &cid());
            assert!(registry.mark_lost(&agent, &session, "exit", &cid()));
            registry.finish(&agent, &session, &cid());
            assert_eq!(
                registry.work(&agent),
                AgentWork {
                    snapshot: registry.work(&agent).snapshot,
                    ..AgentWork::default()
                }
            );
            assert_eq!(registry.work(&agent).session_id, None);
        }

        #[test]
        fn a_turn_that_could_not_be_sent_gives_back_the_previous_state() {
            let (registry, bus) = registry();
            let agent = AgentId::from_string("agent-1");
            active_session(&registry, &agent);
            let ticket = registry.begin_turn(&agent, None, &cid()).unwrap();
            assert_eq!(registry.work(&agent).snapshot.turn, WorkTurn::Running);

            registry.abandon_turn(&agent, &ticket.session_id);

            let work = registry.work(&agent);
            assert_eq!(work.snapshot.turn, WorkTurn::Idle);
            assert_eq!(work.snapshot.phase, None);
            let last = work_events(&bus).pop().unwrap();
            assert_eq!(last.payload["reason"], "turn_not_started");
            assert_eq!(last.payload["to"], json!(null));
            assert!(registry.is_idle(&agent));
        }

        #[test]
        fn the_end_of_the_session_clears_the_phase_and_progress() {
            let (registry, bus) = registry();
            let agent = AgentId::from_string("agent-1");
            let session = active_session(&registry, &agent);
            registry.begin_turn(&agent, None, &cid()).unwrap();
            registry.record_activity(
                &agent,
                &session,
                &RuntimeActivity::PlanUpdated {
                    steps: vec![PlanStepStatus::InProgress],
                },
            );
            bus.clear();

            assert!(registry.mark_lost(
                &agent,
                &session,
                "exit",
                &CorrelationId::generate(&SequentialIds::new("crash"))
            ));
            registry.finish(&agent, &session, &cid());

            let events = work_events(&bus);
            assert_eq!(
                events
                    .iter()
                    .map(|event| event.event_type)
                    .collect::<Vec<_>>(),
                [
                    event_types::AGENT_PHASE_CHANGED,
                    event_types::AGENT_PROGRESS_CHANGED
                ],
                "cleared once, by the first end"
            );
            assert_eq!(events[0].payload["reason"], "session_ended");
            assert_eq!(events[0].payload["turn"], "idle");
            assert_eq!(events[0].correlation_id.as_str(), "crash-1");
            assert_eq!(events[1].payload["to"], json!(null));
            let work = registry.work(&agent);
            assert_eq!(work.snapshot.phase, None);
            assert_eq!(work.snapshot.progress, None);
            assert_eq!(work.session_id, None);

            let next = active_session(&registry, &agent);
            registry.begin_turn(&agent, None, &cid()).unwrap();
            assert!(
                registry.work(&agent).snapshot.revision
                    > events[1].payload["revision"].as_u64().unwrap(),
                "the revision keeps growing across sessions"
            );
            assert_eq!(registry.work(&agent).session_id, Some(next));
        }

        #[test]
        fn a_queued_input_starts_a_fresh_turn_when_the_running_one_ends() {
            let (registry, bus) = registry();
            let agent = AgentId::from_string("agent-1");
            let session = active_session(&registry, &agent);
            registry.begin_turn(&agent, None, &cid()).unwrap();
            registry.record_activity(&agent, &session, &edit("c1"));
            registry.begin_turn(&agent, None, &cid()).unwrap();
            assert_eq!(
                registry.work(&agent).snapshot.phase,
                Some(WorkPhase::WritingCode),
                "the queued input does not restart the running turn"
            );
            bus.clear();

            registry.record_turn(&agent, &session, &completed(), &cid());

            let to: Vec<Value> = work_events(&bus)
                .iter()
                .map(|event| event.payload["to"].clone())
                .collect();
            assert_eq!(to, [json!("finished"), json!("unclassified")]);
            assert_eq!(registry.work(&agent).snapshot.turn, WorkTurn::Running);
        }

        #[test]
        fn a_removed_agent_has_no_work_state() {
            let (registry, _bus) = registry();
            let agent = AgentId::from_string("agent-1");
            active_session(&registry, &agent);
            registry.begin_turn(&agent, None, &cid()).unwrap();
            registry.forget_output(&agent);
            assert_eq!(registry.work(&agent), AgentWork::default());
        }
    }
}
