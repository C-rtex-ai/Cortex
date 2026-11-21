//! The Usage Monitor's service (ADR 0042): a cache of what each runtime CLI
//! reports about its plan limits, kept fresh in the background.
//!
//! It is not a use case of the Core: it holds no Agent, Session or Core phase,
//! runs while the Core is starting, stopping or failed, and no failure of a
//! CLI's reader reaches anything but that CLI's own entry. Asking never waits
//! for a CLI: [`UsageMonitor::snapshot`] answers from the cache and starts, on
//! a thread of its own, the read of each source whose cache ran out. A CLI
//! that is read is read once at a time.
//!
//! What a source reported is shown until a window of it starts over (then the
//! number is no longer true and is dropped) and marked stale when it is older
//! than the source says it stays fresh. A failed read keeps the previous
//! reading, with the reason beside it, and never invents a new one.
//!
//! Beside the CLIs' own numbers it sums, per runtime and in memory, what the
//! turns of Cortex's agents used since it started, as their adapters report
//! it at each turn's end (ADR 0047).

use std::collections::HashMap;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{ClockPort, IdPort, LogLevel, LogPort, LogRecord};
use cortex_domain::runtime::TurnUsage;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::{UsageReading, UsageSource, UsageUnavailable};

use crate::threads::{Spawn, os_thread};

const MODULE: &str = "usage";

/// The shortest time between two reads of a source that keeps failing or
/// whose reading has a window over: the ask of a window that polls does not
/// start a CLI each time.
const MIN_RETRY: Duration = Duration::from_secs(60);

/// What the monitor knows now, one entry per source, in the order they were
/// registered.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageSnapshot {
    pub runtimes: Vec<RuntimeUsage>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeUsage {
    pub runtime_id: String,
    pub display_name: String,
    /// Whether a read of this CLI is running now.
    pub refreshing: bool,
    pub state: UsageState,
    /// What Cortex's agents on this runtime used; `None` before their first
    /// turn.
    pub agents: Option<AgentsUsage>,
}

/// What the turns of Cortex's agents on one runtime used since the monitor
/// started: the sum of what the adapter reported at each turn's end.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentsUsage {
    pub since: Timestamp,
    pub turns: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// `None` once a turn came without its cost: a sum that misses one would
    /// look whole.
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UsageState {
    /// Nothing was read yet.
    Checking,
    Available {
        /// Without the windows that started over.
        reading: UsageReading,
        /// Older than the source keeps its readings fresh.
        stale: bool,
        /// Why the latest read failed, when the reading is from an earlier one.
        note: Option<String>,
    },
    Unavailable(UsageUnavailable),
}

#[derive(Default)]
struct SlotState {
    /// The last reading a source gave.
    reading: Option<UsageReading>,
    /// Why the latest read failed; cleared by a read that succeeds.
    problem: Option<UsageUnavailable>,
    checked_at: Option<Timestamp>,
    refreshing: bool,
}

impl SlotState {
    fn is_due(&self, now: Timestamp, every: Duration) -> bool {
        if self.refreshing {
            return false;
        }
        let Some(checked_at) = self.checked_at else {
            return true;
        };
        let elapsed = now.as_unix_millis() - checked_at.as_unix_millis();
        let over = self
            .reading
            .as_ref()
            .is_some_and(|reading| reading.has_window_over_at(now));
        // A clock that went back reads again rather than wait for ever.
        elapsed < 0 || elapsed >= millis(every) || (over && elapsed >= millis(MIN_RETRY))
    }

    fn state(&self, now: Timestamp, fresh_for: Duration) -> UsageState {
        let current = self
            .reading
            .as_ref()
            .and_then(|reading| reading.current_at(now));
        match (current, &self.problem) {
            (Some(reading), problem) => UsageState::Available {
                stale: now.as_unix_millis() - reading.observed_at.as_unix_millis()
                    > millis(fresh_for),
                note: problem.as_ref().map(|problem| problem.reason.clone()),
                reading,
            },
            (None, Some(problem)) => UsageState::Unavailable(problem.clone()),
            (None, None) if self.checked_at.is_some() => {
                UsageState::Unavailable(UsageUnavailable::new(
                    "usage.expired",
                    "The last reading is out of date: its limits started over",
                ))
            }
            (None, None) => UsageState::Checking,
        }
    }
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

pub struct UsageMonitor {
    sources: Vec<Arc<dyn UsageSource>>,
    state: Mutex<Vec<SlotState>>,
    /// Notified when a read ends.
    settled: Condvar,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdPort>,
    log: Arc<dyn LogPort>,
    /// Starts the threads of the reads; tests replace it with one the OS
    /// refuses.
    spawn: Spawn,
    started_at: Timestamp,
    /// What Cortex's agents used, by runtime id.
    agents: Mutex<HashMap<String, AgentsUsage>>,
}

impl UsageMonitor {
    pub fn new(
        sources: Vec<Arc<dyn UsageSource>>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdPort>,
        log: Arc<dyn LogPort>,
    ) -> Arc<Self> {
        Self::with_spawn(sources, clock, ids, log, os_thread)
    }

    pub(crate) fn with_spawn(
        sources: Vec<Arc<dyn UsageSource>>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdPort>,
        log: Arc<dyn LogPort>,
        spawn: Spawn,
    ) -> Arc<Self> {
        let state = sources.iter().map(|_| SlotState::default()).collect();
        Arc::new(Self {
            sources,
            state: Mutex::new(state),
            settled: Condvar::new(),
            started_at: clock.now(),
            clock,
            ids,
            log,
            spawn,
            agents: Mutex::default(),
        })
    }

    /// Adds what a turn of a Cortex agent on `runtime_id` used.
    pub fn record_turn(&self, runtime_id: &str, used: &TurnUsage) {
        let mut agents = self.agents.lock().unwrap_or_else(PoisonError::into_inner);
        let sum = agents
            .entry(runtime_id.to_owned())
            .or_insert_with(|| AgentsUsage {
                since: self.started_at,
                turns: 0,
                input_tokens: 0,
                output_tokens: 0,
                cost_usd: Some(0.0),
            });
        sum.turns += 1;
        sum.input_tokens = sum.input_tokens.saturating_add(used.input_tokens);
        sum.output_tokens = sum.output_tokens.saturating_add(used.output_tokens);
        sum.cost_usd = sum
            .cost_usd
            .zip(used.cost_usd)
            .map(|(sum, cost)| sum + cost);
    }

    /// What Cortex's agents on `runtime_id` used since the monitor started;
    /// `None` before their first turn.
    pub fn agents_usage(&self, runtime_id: &str) -> Option<AgentsUsage> {
        self.agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(runtime_id)
            .cloned()
    }

    /// What is known now; reads again, in the background, each source whose
    /// cache ran out. Never waits for a CLI.
    pub fn snapshot(self: &Arc<Self>) -> UsageSnapshot {
        self.look(false)
    }

    /// Like [`Self::snapshot`], but reads every source that is not being read
    /// now, whatever its cache holds.
    pub fn refresh(self: &Arc<Self>) -> UsageSnapshot {
        self.look(true)
    }

    /// Waits until no read is running; `false` if `timeout` passed first.
    pub fn wait_until_idle(&self, timeout: Duration) -> bool {
        let states = self.lock();
        let (_states, result) = self
            .settled
            .wait_timeout_while(states, timeout, |states| {
                states.iter().any(|state| state.refreshing)
            })
            .unwrap_or_else(PoisonError::into_inner);
        !result.timed_out()
    }

    fn look(self: &Arc<Self>, force: bool) -> UsageSnapshot {
        let now = self.clock.now();
        let due: Vec<usize> = {
            let mut states = self.lock();
            self.sources
                .iter()
                .zip(states.iter_mut())
                .enumerate()
                .filter_map(|(index, (source, state))| {
                    let wanted =
                        (force && !state.refreshing) || state.is_due(now, source.refresh_every());
                    wanted.then(|| {
                        state.refreshing = true;
                        index
                    })
                })
                .collect()
        };
        for index in due {
            self.start_read(index);
        }
        let states = self.lock();
        UsageSnapshot {
            runtimes: self
                .sources
                .iter()
                .zip(states.iter())
                .map(|(source, state)| RuntimeUsage {
                    runtime_id: source.runtime_id().to_owned(),
                    display_name: source.display_name().to_owned(),
                    refreshing: state.refreshing,
                    state: state.state(now, source.fresh_for()),
                    agents: self.agents_usage(source.runtime_id()),
                })
                .collect(),
        }
    }

    fn start_read(self: &Arc<Self>, index: usize) {
        let monitor = Arc::clone(self);
        let started = (self.spawn)("cortex-usage", Box::new(move || monitor.read(index)));
        if started.is_err() {
            self.finish(
                index,
                Err(UsageUnavailable::new(
                    "usage.not_started",
                    "Cortex could not start a thread to read this CLI's usage",
                )
                .with_hint("Close programs to free resources; Cortex tries again soon.")),
            );
        }
    }

    fn read(&self, index: usize) {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        let now = self.clock.now();
        // A reader that panics ends its own read, not the thread of a caller
        // or the entries of the other CLIs.
        let result = panic::catch_unwind(AssertUnwindSafe(|| {
            self.sources[index].read(now, &correlation_id)
        }))
        .unwrap_or_else(|_| {
            Err(UsageUnavailable::new(
                "usage.read_panicked",
                "The reader of this CLI's usage failed unexpectedly",
            ))
        });
        self.finish(index, result);
    }

    fn finish(&self, index: usize, result: Result<UsageReading, UsageUnavailable>) {
        let now = self.clock.now();
        {
            let mut states = self.lock();
            let state = &mut states[index];
            match result {
                Ok(reading) => {
                    state.reading = Some(reading);
                    state.problem = None;
                }
                Err(problem) => {
                    // Once per cause: a CLI that stays unavailable does not
                    // fill the log at every read.
                    if state.problem.as_ref().map(|known| known.code) != Some(problem.code) {
                        self.log.log(
                            LogRecord::new(
                                LogLevel::Warn,
                                MODULE,
                                "usage.read_failed",
                                &CorrelationId::generate(self.ids.as_ref()),
                            )
                            .field("runtime_id", self.sources[index].runtime_id())
                            .field("code", problem.code),
                        );
                    }
                    state.problem = Some(problem);
                }
            }
            state.checked_at = Some(now);
            state.refreshing = false;
        }
        self.settled.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, Vec<SlotState>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
