//! The Supervisor (S12, ADR 0028): ends an Execution that runs past what its
//! Task declares, or whose runtime stops sending the heartbeat it declares,
//! and leaves what follows to the retry policy of the Orchestrator.
//!
//! One thread per Core sleeps until the nearest limit of any running
//! Execution, woken when a Task starts. A round reads the Executions, the
//! heartbeats and the Core's clock and keeps nothing: a restart loses nothing
//! (the boot recovery ends every Execution it interrupted), and two rounds
//! that overlap agree, because the one that ends an Execution first wins under
//! the Orchestrator's lock and the other finds it already ended.
//!
//! The order is the point. The Execution ends first, so its reservation
//! (ceilings, lease) is free and the failure counts toward the retry ceiling;
//! only then is its Agent stopped, which ends the process tree and returns the
//! process slot. Stopping first would end the attempt as a cancellation, which
//! spends no retry. A step that did not happen (a failure, a panic) is done by
//! the next round, which stops any Agent still `BUSY` with an attempt the
//! Supervisor ended. An attempt whose turn ended and is being verified is the
//! Verifier's, with a timeout of its own (ADR 0020): it is not looked at.
//!
//! The same round keeps the patience of a person's decision (S15, ADR 0033):
//! cancelling an attempt, or pausing an Objective with `interrupt`, asks the
//! turn to stop and ends the Execution at once. An Agent that still hosts it
//! once the shutdown grace has passed is stopped, so a runtime too slow to
//! stop never leaves the work running.

use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cortex_domain::agent::InteractionMode;
use cortex_domain::error::CortexError;
use cortex_domain::event::{Event, EventSubscriber, event_types};
use cortex_domain::execution::Execution;
use cortex_domain::flow::{PAUSED_CAUSE, SHUTDOWN_GRACE_SECS, ended_by_control};
use cortex_domain::ids::CorrelationId;
use cortex_domain::lifecycle::AgentState;
use cortex_domain::ports::{IdPort, LogLevel, LogPort, LogRecord};
use cortex_domain::runtime::TurnOutcome;
use cortex_domain::time::Timestamp;
use cortex_domain::supervision::{
    Beat, Breach, HEARTBEAT_INTERVAL_SECS, HEARTBEAT_WINDOW_SECS, Liveness, Watch,
};
use cortex_domain::task::{AttemptEnd, AttemptOutcome, Cause, FailureClass, Task};

use crate::orchestration::TERMINAL_QUIET_PERIOD;
use crate::{Access, CortexApi};

const MODULE: &str = "application.supervisor";
/// How long `DRAINING` waits for the round in progress (a verdict stops an
/// Agent, which takes at most its runtime's grace period).
const PAUSE_TIMEOUT: Duration = Duration::from_secs(30);
/// The wait before another round after one that could not read or record.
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

/// The Supervisor of a Core: owns its thread, which it ends when dropped or
/// stopped.
pub(crate) struct Supervisor {
    signal: Arc<Signal>,
    thread: Mutex<Option<JoinHandle<()>>>,
    log: Arc<dyn LogPort>,
    ids: Arc<dyn IdPort>,
}

impl Supervisor {
    /// Starts the thread, paused until the Core is `READY`.
    pub(crate) fn start(api: Weak<CortexApi>, log: Arc<dyn LogPort>, ids: Arc<dyn IdPort>) -> Self {
        let signal = Arc::new(Signal {
            state: Mutex::new(MonitorState {
                mode: Mode::Paused,
                pending: false,
                in_round: false,
            }),
            changed: Condvar::new(),
        });
        let worker = Arc::clone(&signal);
        let worker_log = Arc::clone(&log);
        let worker_ids = Arc::clone(&ids);
        let thread = match thread::Builder::new()
            .name("cortex-supervisor".to_owned())
            .spawn(move || run(&worker, &api, worker_log.as_ref(), worker_ids.as_ref()))
        {
            Ok(spawned) => Some(spawned),
            Err(_) => {
                log.log(
                    LogRecord::new(
                        LogLevel::Error,
                        MODULE,
                        "supervisor.not_started",
                        &CorrelationId::generate(ids.as_ref()),
                    )
                    .field("message", "the supervisor thread could not be created"),
                );
                None
            }
        };
        Self {
            signal,
            thread: Mutex::new(thread),
            log,
            ids,
        }
    }

    /// The subscriber that wakes the Supervisor when a Task starts (a new
    /// Execution to time) or a person's decision ends an attempt (a shutdown
    /// grace to watch).
    pub(crate) fn waker(&self) -> SupervisorWake {
        SupervisorWake(Arc::clone(&self.signal))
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
                "supervisor.pause_timeout",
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

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
impl Supervisor {
    /// Waits until no round runs or is asked for, at most 5 s.
    pub(crate) fn wait_quiet(&self) {
        let state = self.signal.lock();
        let _quiet = self
            .signal
            .changed
            .wait_timeout_while(state, Duration::from_secs(5), |state| {
                state.mode == Mode::Running && (state.pending || state.in_round)
            })
            .unwrap_or_else(PoisonError::into_inner);
    }

    /// Whether the thread was joined: nothing of the Supervisor runs.
    pub(crate) fn ended(&self) -> bool {
        self.thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }
}

/// Wakes the Supervisor when a Task starts. Waking only sets a flag, so it
/// never blocks the publisher.
pub(crate) struct SupervisorWake(Arc<Signal>);

impl EventSubscriber for SupervisorWake {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        // A started Task has limits to watch; a decision of a person that ends
        // an attempt starts the clock of its shutdown grace (S15).
        if matches!(
            event.event_type,
            event_types::TASK_STARTED
                | event_types::TASK_CANCELLED
                | event_types::OBJECTIVE_PAUSED
                | event_types::OBJECTIVE_CANCELLED
        ) {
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
        // A panic in a round (a bug) must neither end the Supervisor nor leave
        // `in_round` set, which `pause` waits on.
        let round = panic::catch_unwind(AssertUnwindSafe(|| {
            api.upgrade().map(|api| api.supervise_executions())
        }));
        next = match round {
            Ok(Some(next)) => next,
            Ok(None) => None,
            Err(_) => {
                log.log(LogRecord::new(
                    LogLevel::Error,
                    MODULE,
                    "supervisor.round_panicked",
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
    /// One round of the Supervisor: ends every running Execution that broke a
    /// limit, and returns how long until the next one may be due (`None`:
    /// nothing is timed).
    pub(crate) fn supervise_executions(&self) -> Option<Duration> {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        let read = self
            .orchestrator
            .list(&correlation_id)
            .and_then(|objectives| {
                self.agents
                    .list(&correlation_id)
                    .map(|agents| (objectives, agents))
            });
        let (objectives, agents) = match read {
            Ok(read) => read,
            Err(error) => {
                self.log.log(
                    LogRecord::new(
                        LogLevel::Error,
                        MODULE,
                        "supervisor.round_failed",
                        &correlation_id,
                    )
                    .field("code", error.code())
                    .field("message", error.message()),
                );
                return Some(RETRY_AFTER_ERROR);
            }
        };
        let now = self.clock.now();
        let mut next_ms: Option<u64> = None;
        let mut trouble = false;
        for (task, execution) in objectives.iter().flat_map(|objective| {
            objective
                .executions()
                .iter()
                .filter(|execution| execution.is_running())
                .filter_map(move |execution| {
                    Some((objective.task(execution.task_id())?, execution))
                })
        }) {
            if execution.verification().is_some() {
                continue;
            }
            if agents.iter().any(|agent| {
                agent.agent_id() == execution.agent_id()
                    && agent.interaction() == InteractionMode::Terminal
            }) {
                let ms = self.watch_terminal_turn(execution, now);
                next_ms = Some(next_ms.map_or(ms, |next| next.min(ms)));
            }
            let assessment = Watch {
                started_at: execution.started_at(),
                timeout_secs: task.timeout_secs(),
                beat: self.beat_of(execution),
            }
            .assess(now);
            match (assessment.breach, assessment.next_in_ms) {
                (Some(breach), _) => {
                    trouble |= !self.end_overdue(execution, task, breach, assessment.liveness);
                }
                (None, Some(ms)) => next_ms = Some(next_ms.map_or(ms, |next| next.min(ms))),
                (None, None) => {}
            }
        }
        // The Agent of an attempt this Supervisor ended and did not get to stop.
        for agent in agents
            .iter()
            .filter(|agent| agent.state() == AgentState::Busy)
        {
            let Some(execution) = agent.current_execution_id().and_then(|id| {
                objectives
                    .iter()
                    .find_map(|objective| objective.execution(id))
            }) else {
                continue;
            };
            let breach = execution
                .cause()
                .and_then(|cause| Breach::from_cause_code(&cause.code));
            if let Some(breach) = breach
                && !execution.is_running()
            {
                trouble |= self
                    .run_use_case("supervise_execution", Access::Write, |correlation_id| {
                        self.stop_agent_of_attempt(
                            execution.agent_id(),
                            execution.execution_id(),
                            breach.reason(),
                            correlation_id,
                        );
                        Ok(())
                    })
                    .is_err();
            }
            // A person's decision ended the attempt (a cancellation, or a
            // pause that interrupts) and its Agent still hosts it: the turn
            // was asked to stop, and once the shutdown grace has passed the
            // Agent is stopped, which ends the process tree (S15, ADR 0033).
            if !execution.is_running()
                && let (Some(cause), Some(ended)) = (execution.cause(), execution.finished_at())
                && ended_by_control(&cause.code)
            {
                let grace_ms = i64::try_from(SHUTDOWN_GRACE_SECS)
                    .unwrap_or(i64::MAX)
                    .saturating_mul(1_000);
                let left_ms = ended
                    .as_unix_millis()
                    .saturating_add(grace_ms)
                    .saturating_sub(now.as_unix_millis());
                if left_ms > 0 {
                    let left = u64::try_from(left_ms).unwrap_or(u64::MAX);
                    next_ms = Some(next_ms.map_or(left, |next| next.min(left)));
                } else {
                    let what = if cause.code == PAUSED_CAUSE {
                        "objective paused"
                    } else {
                        "task cancelled"
                    };
                    trouble |= self
                        .run_use_case("supervise_execution", Access::Write, |correlation_id| {
                            self.stop_agent_of_attempt(
                                execution.agent_id(),
                                execution.execution_id(),
                                &format!(
                                    "{what}: the turn did not stop within {SHUTDOWN_GRACE_SECS} s"
                                ),
                                correlation_id,
                            );
                            Ok(())
                        })
                        .is_err();
                }
            }
        }
        if trouble {
            Some(RETRY_AFTER_ERROR)
        } else {
            next_ms.map(Duration::from_millis)
        }
    }

    /// A task typed into a terminal reports no end: its turn ends once the
    /// terminal has been quiet for the quiet period (ADR 0032). Returns the
    /// milliseconds until the next look.
    fn watch_terminal_turn(&self, execution: &Execution, now: Timestamp) -> u64 {
        let quiet = u64::try_from(TERMINAL_QUIET_PERIOD.as_millis()).unwrap_or(u64::MAX);
        let Some(turn) =
            self.sessions
                .terminal_turn_of(execution.agent_id(), execution.execution_id(), now)
        else {
            // The turn is not typed in yet.
            return quiet;
        };
        if turn.quiet_ms < quiet {
            return quiet - turn.quiet_ms;
        }
        // Refused once the Core drains: the stop of the Agent then ends the attempt.
        drop(
            self.run_use_case("supervise_terminal_turn", Access::Write, |_| {
                self.sessions.record_turn(
                    execution.agent_id(),
                    &turn.session_id,
                    &TurnOutcome::Completed { result: None },
                    &turn.correlation_id,
                );
                Ok(())
            }),
        );
        quiet
    }

    /// What the Core knows of the heartbeat of the runtime of `execution`.
    fn beat_of(&self, execution: &Execution) -> Beat {
        let declared = self
            .runtimes
            .runtime(execution.runtime_id())
            .is_some_and(|runtime| runtime.capabilities().heartbeat);
        if declared {
            Beat::Declared {
                last: self
                    .sessions
                    .heartbeat_of(execution.agent_id(), execution.execution_id()),
            }
        } else {
            Beat::Unsupported
        }
    }

    /// Ends the running `execution` that broke a limit and stops its Agent,
    /// as one use case under one correlation id. Whether it went through: an
    /// Execution another fact already ended is nobody's to end again, and
    /// counts as done, since that fact owns what follows (its Agent may be
    /// running another Task by now). `false` when the end could not be
    /// recorded; the next round tries again.
    pub(crate) fn end_overdue(
        &self,
        execution: &Execution,
        task: &Task,
        breach: Breach,
        liveness: Liveness,
    ) -> bool {
        self.run_use_case("supervise_execution", Access::Write, |correlation_id| {
            let waited_secs = self.waited_secs(execution);
            let end = overdue_end(breach, task, waited_secs);
            if self
                .orchestrator
                .finish_attempt(execution.execution_id(), end, correlation_id)?
                .is_none()
            {
                return Ok(());
            }
            let mut record = LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "supervisor.execution_ended",
                correlation_id,
            )
            .field("execution_id", execution.execution_id().as_str())
            .field("task_id", task.task_id().as_str())
            .field("agent_id", execution.agent_id().as_str())
            .field("cause", breach.cause_code())
            .field("liveness", liveness.as_str())
            .field("waited_secs", waited_secs);
            if let Some(timeout_secs) = task.timeout_secs() {
                record = record.field("timeout_secs", timeout_secs);
            }
            self.log.log(record);
            self.stop_agent_of_attempt(
                execution.agent_id(),
                execution.execution_id(),
                breach.reason(),
                correlation_id,
            );
            Ok(())
        })
        .is_ok()
    }

    /// Whole seconds since `execution` started, on the Core's clock.
    fn waited_secs(&self, execution: &Execution) -> u32 {
        let waited_ms = self.clock.now().as_unix_millis() - execution.started_at().as_unix_millis();
        u32::try_from(waited_ms.max(0) / 1_000).unwrap_or(u32::MAX)
    }
}

/// How an attempt ends when the Supervisor ends it: retryable, so the retry
/// policy of its Task decides (ADR 0028). A deadline is a failed turn; a lost
/// heartbeat is an attempt lost.
fn overdue_end(breach: Breach, task: &Task, waited_secs: u32) -> AttemptEnd {
    let (outcome, message) = match breach {
        Breach::Deadline => (
            AttemptOutcome::Failed,
            format!(
                "The attempt ran for {waited_secs} s, past the {} s its task declares",
                task.timeout_secs().unwrap_or_default()
            ),
        ),
        Breach::HeartbeatLost => (
            AttemptOutcome::Crashed,
            format!(
                "No heartbeat for {HEARTBEAT_WINDOW_SECS} s; its runtime sends one at least \
                 every {HEARTBEAT_INTERVAL_SECS} s"
            ),
        ),
    };
    AttemptEnd {
        outcome,
        cause: Some(Cause::new(breach.cause_code(), message)),
        failure_class: Some(FailureClass::Retryable),
        result: None,
    }
}

#[cfg(test)]
mod tests;
