//! Release of idle Agents (TODO 11.5, ADR 0016): an Agent `READY` without
//! activity for longer than its idle behavior allows has its Session and
//! Process ended and becomes `STOPPED`, keeping its identity and
//! configuration; its process slot returns to the pool and a new start works
//! as usual. It is a stop like the user's, never a crash nor a removal.
//!
//! Idleness is measured from the Session's last activity on the Core's clock
//! (input, turns, output, terminal bytes or typing), never from the absence of
//! events. One thread per Core sleeps until the earliest deadline, woken when
//! an Agent becomes `READY`. Nothing is polled per Agent: an Agent in use is
//! looked at again one idle period later, the earliest it could be due. The
//! decision is atomic with the claim of a Task and fenced against input: the
//! Agent Manager checks it under its lock (`request_stop_if`), and the
//! Session's claim refuses any input, turn or attempt from then on. A stop,
//! start or shutdown in progress wins: only a `READY` Agent is released, and
//! a release is a use case, refused once the Core drains.

use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cortex_domain::agent_manager::StopRequest;
use cortex_domain::error::CortexError;
use cortex_domain::event::{Event, EventSubscriber, event_types};
use cortex_domain::ids::{AgentId, CorrelationId};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::ports::{IdPort, LogLevel, LogPort, LogRecord};

use crate::{Access, CortexApi};

const MODULE: &str = "application.idle";
/// How long `DRAINING` waits for the round in progress (a release ends a
/// runtime, which takes at most its grace period).
const PAUSE_TIMEOUT: Duration = Duration::from_secs(30);
/// The wait before another round after one that could not read the Agents.
const RETRY_AFTER_ERROR: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Paused,
    Running,
    Stopped,
}

struct MonitorState {
    mode: Mode,
    /// Something changed since the last round.
    pending: bool,
    in_round: bool,
}

struct Signal {
    state: Mutex<MonitorState>,
    changed: Condvar,
}

impl Signal {
    fn lock(&self) -> MutexGuard<'_, MonitorState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wake(&self) {
        let mut state = self.lock();
        state.pending = true;
        self.changed.notify_all();
    }
}

/// The idle monitor of a Core: owns its thread, which it ends when dropped or
/// stopped.
pub(crate) struct IdleMonitor {
    signal: Arc<Signal>,
    thread: Mutex<Option<JoinHandle<()>>>,
    log: Arc<dyn LogPort>,
    ids: Arc<dyn IdPort>,
}

impl IdleMonitor {
    /// Starts the thread, paused until the Core is `READY`; it does nothing
    /// unless some behavior sets an idle release.
    pub(crate) fn start(
        enabled: bool,
        api: Weak<CortexApi>,
        log: Arc<dyn LogPort>,
        ids: Arc<dyn IdPort>,
    ) -> Self {
        let signal = Arc::new(Signal {
            state: Mutex::new(MonitorState {
                mode: Mode::Paused,
                pending: false,
                in_round: false,
            }),
            changed: Condvar::new(),
        });
        let mut thread = None;
        if enabled {
            let worker = Arc::clone(&signal);
            let worker_log = Arc::clone(&log);
            let worker_ids = Arc::clone(&ids);
            match thread::Builder::new()
                .name("cortex-idle".to_owned())
                .spawn(move || run(&worker, &api, worker_log.as_ref(), worker_ids.as_ref()))
            {
                Ok(spawned) => thread = Some(spawned),
                Err(_) => log.log(
                    LogRecord::new(
                        LogLevel::Error,
                        MODULE,
                        "idle.monitor_not_started",
                        &CorrelationId::generate(ids.as_ref()),
                    )
                    .field("message", "the idle monitor thread could not be created"),
                ),
            }
        }
        Self {
            signal,
            thread: Mutex::new(thread),
            log,
            ids,
        }
    }

    /// The subscriber that wakes the monitor when an Agent becomes `READY`.
    pub(crate) fn waker(&self) -> IdleWake {
        IdleWake(Arc::clone(&self.signal))
    }

    /// Asks for a round now.
    #[cfg(test)]
    pub(crate) fn wake(&self) {
        self.signal.wake();
    }

    pub(crate) fn resume(&self) {
        let mut state = self.signal.lock();
        if state.mode == Mode::Paused {
            state.mode = Mode::Running;
            state.pending = true;
            self.signal.changed.notify_all();
        }
    }

    /// The Core drains: no new round, and the one in progress is over when
    /// this returns, or `PAUSE_TIMEOUT` passed.
    pub(crate) fn pause(&self) {
        let mut state = self.signal.lock();
        if state.mode == Mode::Running {
            state.mode = Mode::Paused;
        }
        let (_state, waited) = self
            .signal
            .changed
            .wait_timeout_while(state, PAUSE_TIMEOUT, |state| state.in_round)
            .unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            self.log.log(LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "idle.pause_timeout",
                &CorrelationId::generate(self.ids.as_ref()),
            ));
        }
    }

    /// Ends the thread and waits for it, unless the caller is that thread.
    /// Idempotent.
    pub(crate) fn stop(&self) {
        {
            let mut state = self.signal.lock();
            state.mode = Mode::Stopped;
            self.signal.changed.notify_all();
        }
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

impl Drop for IdleMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
impl IdleMonitor {
    /// Waits until no round runs or is asked for, at most 5 s; at once
    /// without a thread.
    pub(crate) fn wait_quiet(&self) {
        if self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
        {
            return;
        }
        let state = self.signal.lock();
        let _quiet = self
            .signal
            .changed
            .wait_timeout_while(state, Duration::from_secs(5), |state| {
                state.mode == Mode::Running && (state.pending || state.in_round)
            })
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// Wakes the monitor when an Agent becomes `READY`: a new deadline. Waking
/// only sets a flag, so it never blocks the publisher.
pub(crate) struct IdleWake(Arc<Signal>);

impl EventSubscriber for IdleWake {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        if event.event_type == event_types::AGENT_READY {
            self.0.wake();
        }
        Ok(())
    }
}

fn run(signal: &Signal, api: &Weak<CortexApi>, log: &dyn LogPort, ids: &dyn IdPort) {
    let mut next: Option<Duration> = None;
    loop {
        {
            let mut state = signal.lock();
            loop {
                match state.mode {
                    Mode::Stopped => return,
                    Mode::Running if state.pending => break,
                    Mode::Running => {
                        if let Some(timeout) = next {
                            let (woken, waited) = signal
                                .changed
                                .wait_timeout(state, timeout)
                                .unwrap_or_else(PoisonError::into_inner);
                            state = woken;
                            if waited.timed_out() {
                                state.pending = true;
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
        // A panic in a round (a bug) must neither end the monitor nor leave
        // `in_round` set, which `pause` waits on.
        let round = panic::catch_unwind(AssertUnwindSafe(|| {
            api.upgrade().map(|api| api.release_idle_agents())
        }));
        next = match round {
            Ok(Some(next)) => next,
            Ok(None) => None,
            Err(_) => {
                log.log(LogRecord::new(
                    LogLevel::Error,
                    MODULE,
                    "idle.round_panicked",
                    &CorrelationId::generate(ids),
                ));
                Some(RETRY_AFTER_ERROR)
            }
        };
        let mut state = signal.lock();
        state.in_round = false;
        signal.changed.notify_all();
    }
}

impl CortexApi {
    /// One round of the idle monitor: releases every `READY` Agent idle for
    /// at least its behavior's limit, and returns how long until the next
    /// one may be due (`None`: no `READY` Agent has an idle release).
    pub(crate) fn release_idle_agents(&self) -> Option<Duration> {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        let agents = match self.agents.list(&correlation_id) {
            Ok(agents) => agents,
            Err(error) => {
                self.log.log(
                    LogRecord::new(
                        LogLevel::Error,
                        MODULE,
                        "idle.round_failed",
                        &correlation_id,
                    )
                    .field("code", error.code())
                    .field("message", error.message()),
                );
                return Some(RETRY_AFTER_ERROR);
            }
        };
        let mut next_ms: Option<u64> = None;
        let mut due = |ms: u64| next_ms = Some(next_ms.map_or(ms, |next| next.min(ms)));
        for agent in agents
            .iter()
            .filter(|agent| agent.state() == AgentState::Ready)
        {
            let Some(limit_secs) = self
                .behaviors
                .current()
                .resolve(Some(agent.project_id()), Some(agent.agent_id()))
                .idle_limit_secs()
            else {
                continue;
            };
            let limit_ms = limit_secs.saturating_mul(1_000);
            let Some(since) = self.sessions.idle_since(agent.agent_id()) else {
                // In use: it cannot be due before one idle period from now.
                due(limit_ms);
                continue;
            };
            let now = self.clock.now();
            let idle_ms = u64::try_from(now.as_unix_millis() - since.as_unix_millis()).unwrap_or(0);
            if idle_ms < limit_ms {
                due(limit_ms - idle_ms);
                continue;
            }
            if !matches!(
                self.release_idle_agent(agent.agent_id(), limit_secs),
                Ok(true)
            ) {
                // In use again, or a failure already logged: look again later.
                due(limit_ms);
            }
        }
        next_ms.map(Duration::from_millis)
    }

    /// Releases the Agent if it is still `READY` and its Session still idle
    /// for `limit_secs`, both checked atomically with any claim of the Agent;
    /// whether it did. A use case: refused once the Core drains, logged if it
    /// fails. A removed Agent is not an error: there is nothing to release.
    fn release_idle_agent(&self, agent_id: &AgentId, limit_secs: u64) -> Result<bool, CortexError> {
        self.run_use_case("release_idle_agent", Access::Write, |correlation_id| {
            let limit_ms = limit_secs.saturating_mul(1_000);
            let mut claimed = false;
            let reason = format!(
                "idle release: READY without activity for {limit_secs} s (behavior idle.release_after_secs)"
            );
            let requested = self.agents.request_stop_if(
                agent_id,
                |agent| {
                    claimed = agent.state() == AgentState::Ready
                        && self
                            .sessions
                            .claim_idle_release(agent_id, limit_ms, self.clock.now());
                    claimed
                },
                &reason,
                correlation_id,
            );
            match requested {
                Ok(StopRequest::Stopping(_)) => {
                    let stopped = self.close_session(agent_id, correlation_id)?;
                    self.log.log(
                        LogRecord::new(LogLevel::Info, MODULE, "agent.idle_released", correlation_id)
                            .field("agent_id", agent_id.as_str())
                            .field("idle_limit_secs", u32::try_from(limit_secs).unwrap_or(u32::MAX))
                            .field("state", stopped.state().as_str()),
                    );
                    Ok(true)
                }
                Ok(StopRequest::AlreadyStopping(_) | StopRequest::Inactive(_)) => Ok(false),
                Err(error) => {
                    if claimed {
                        self.sessions.cancel_idle_release(agent_id);
                    }
                    if error.code() == "agent.not_found" {
                        Ok(false)
                    } else {
                        Err(error)
                    }
                }
            }
        })
    }

    /// Asks the idle monitor for a round now (tests that move the clock).
    #[cfg(test)]
    pub(crate) fn wake_idle_monitor(&self) {
        self.idle_monitor.wake();
    }
}

#[cfg(test)]
mod tests;
