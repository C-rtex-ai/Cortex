//! What the Core knows about its runtimes (TODO 7.5, 7.6; ADR 0009): the
//! registered adapters, what they declare (identity, capabilities in state
//! `declared`, models, process strategy) and their last known health.
//!
//! Health is never asked on a caller's thread. A check runs the adapter's
//! `health` on a thread of its own, bounded by `HEALTH_TIMEOUT` from another
//! thread, outside every Core lock and every write use case; the board only
//! records results under a short lock. Checks run at boot, when a surface
//! lists the runtimes and the last result is older than `HEALTH_MAX_AGE`, and
//! never twice at once for one runtime (a check that timed out still counts
//! until its thread returns). A change of state or cause publishes
//! `runtime.health_changed`.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use cortex_domain::error::CortexError;
use cortex_domain::event::{Event, event_types};
use cortex_domain::ids::{CorrelationId, EventId, RuntimeId};
use cortex_domain::permission::Action;
use cortex_domain::ports::{ClockPort, EventBusPort, IdPort, LogLevel, LogPort, LogRecord};
use cortex_domain::runtime::{AgentRuntime, HealthReport};
use cortex_domain::time::Timestamp;
use serde_json::json;

use crate::CortexApi;
use crate::agent::runtime_not_registered;
use crate::context::CallContext;
use crate::threads::{Spawn, os_thread};

const MODULE: &str = "application.runtimes";
const SOURCE: &str = "RuntimeHealth";
/// How long a health check may take before the runtime counts as unavailable.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(5);
/// How old the last check may be before listing the runtimes starts another.
const HEALTH_MAX_AGE: Duration = Duration::from_secs(60);

/// Whether a runtime can start now, as far as the Core knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthState {
    /// Not checked yet.
    Unknown,
    Available,
    Unavailable,
}

impl HealthState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Available => "available",
            Self::Unavailable => "unavailable",
        }
    }
}

/// The last health check of a runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeHealth {
    pub state: HealthState,
    /// When the check answered (or timed out); `None` while `unknown`.
    pub checked_at: Option<Timestamp>,
    /// What an available runtime's check found.
    pub detail: Option<String>,
    /// Why an unavailable runtime cannot start, and what to do about it.
    pub code: Option<String>,
    pub message: Option<String>,
    pub remediation: Option<String>,
}

impl RuntimeHealth {
    fn unknown() -> Self {
        Self {
            state: HealthState::Unknown,
            checked_at: None,
            detail: None,
            code: None,
            message: None,
            remediation: None,
        }
    }

    fn from_check(result: Result<HealthReport, CortexError>, at: Timestamp) -> Self {
        match result {
            Ok(report) => Self {
                state: HealthState::Available,
                checked_at: Some(at),
                detail: Some(report.detail),
                ..Self::unknown()
            },
            Err(error) => Self {
                state: HealthState::Unavailable,
                checked_at: Some(at),
                detail: None,
                code: Some(error.code().to_owned()),
                message: Some(error.message().to_owned()),
                remediation: error.remediation().map(str::to_owned),
            },
        }
    }

    fn not_started(at: Timestamp) -> Self {
        Self {
            state: HealthState::Unavailable,
            checked_at: Some(at),
            detail: None,
            code: Some("runtime.health_check_not_started".to_owned()),
            message: Some(
                "The health check could not start: the system refused to create a thread"
                    .to_owned(),
            ),
            remediation: Some(
                "Close programs to free resources; Cortex checks again the next time the runtimes are listed."
                    .to_owned(),
            ),
        }
    }

    fn timed_out(at: Timestamp) -> Self {
        Self {
            state: HealthState::Unavailable,
            checked_at: Some(at),
            detail: None,
            code: Some("runtime.health_timeout".to_owned()),
            message: Some(format!(
                "The runtime did not answer its health check within {} s",
                HEALTH_TIMEOUT.as_secs()
            )),
            remediation: Some(
                "Check that the runtime's executable responds (a slow disk or antivirus scan \
                 can delay it); Cortex checks again the next time the runtimes are listed."
                    .to_owned(),
            ),
        }
    }

    /// Whether `other` says something different enough to announce.
    fn differs_from(&self, other: &Self) -> bool {
        self.state != other.state || self.code != other.code
    }
}

/// A registered runtime as surfaces see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeView {
    pub runtime_id: String,
    pub display_name: String,
    pub adapter_version: String,
    pub cli_version: Option<String>,
    /// `persistent` or `per_turn`.
    pub process_strategy: &'static str,
    /// The capabilities the adapter declares (state `declared`).
    pub capabilities: Vec<&'static str>,
    /// Whether the Agent config's `model` entry chooses the model.
    pub model_selectable: bool,
    pub model_hint: Option<String>,
    pub health: RuntimeHealth,
}

/// The last health of each runtime, and the checks in flight.
pub(crate) struct RuntimeHealthBoard {
    entries: Mutex<HashMap<String, Entry>>,
    timeout: Mutex<Duration>,
    spawn: Mutex<Spawn>,
    events: Arc<dyn EventBusPort>,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdPort>,
    log: Arc<dyn LogPort>,
}

struct Entry {
    health: RuntimeHealth,
    /// When the current health was recorded.
    recorded: Option<Instant>,
    /// Number of the latest check; a result of an older one is ignored.
    check: u64,
    /// Whether the latest check already has a result (or its timeout).
    settled: bool,
    /// Whether the thread of the latest check has not returned yet.
    in_flight: bool,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            health: RuntimeHealth::unknown(),
            recorded: None,
            check: 0,
            settled: true,
            in_flight: false,
        }
    }
}

impl RuntimeHealthBoard {
    pub(crate) fn new(
        events: Arc<dyn EventBusPort>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdPort>,
        log: Arc<dyn LogPort>,
    ) -> Self {
        Self {
            entries: Mutex::default(),
            timeout: Mutex::new(HEALTH_TIMEOUT),
            spawn: Mutex::new(os_thread),
            events,
            clock,
            ids,
            log,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_timeout(&self, timeout: Duration) {
        *lock(&self.timeout) = timeout;
    }

    #[cfg(test)]
    pub(crate) fn set_spawn(&self, spawn: Spawn) {
        *lock(&self.spawn) = spawn;
    }

    pub(crate) fn health(&self, runtime_id: &str) -> RuntimeHealth {
        lock(&self.entries)
            .get(runtime_id)
            .map_or_else(RuntimeHealth::unknown, |entry| entry.health.clone())
    }

    /// Starts a check of `runtime` in the background and returns at once:
    /// always when `force`, otherwise only when its health is unknown or
    /// older than `HEALTH_MAX_AGE`. Never while a check of it is in flight.
    pub(crate) fn refresh(self: &Arc<Self>, runtime: &Arc<dyn AgentRuntime>, force: bool) {
        let runtime_id = runtime.runtime_id().as_str().to_owned();
        let check = {
            let mut entries = lock(&self.entries);
            let entry = entries.entry(runtime_id.clone()).or_default();
            let fresh = entry
                .recorded
                .is_some_and(|recorded| recorded.elapsed() < HEALTH_MAX_AGE);
            if entry.in_flight || (fresh && !force) {
                return;
            }
            entry.check += 1;
            entry.settled = false;
            entry.in_flight = true;
            entry.check
        };
        let timeout = *lock(&self.timeout);
        let (answered, answer) = mpsc::channel::<()>();
        let worker = {
            let board = Arc::clone(self);
            let runtime = Arc::clone(runtime);
            let runtime_id = runtime_id.clone();
            move || {
                let correlation_id = CorrelationId::generate(board.ids.as_ref());
                let result = runtime.health(&correlation_id);
                let health = RuntimeHealth::from_check(result, board.clock.now());
                board.record(&runtime_id, check, health, true, &correlation_id);
                let _ = answered.send(());
            }
        };
        let spawn = *lock(&self.spawn);
        // The watcher bounds the check; the worker may outlive it.
        let watcher = {
            let board = Arc::clone(self);
            let runtime_id = runtime_id.clone();
            move || {
                if let Err(error) = spawn("cortex-health-check", Box::new(worker)) {
                    board.not_started(&runtime_id, check, &error);
                    return;
                }
                if answer.recv_timeout(timeout).is_err() {
                    let correlation_id = CorrelationId::generate(board.ids.as_ref());
                    let health = RuntimeHealth::timed_out(board.clock.now());
                    board.record(&runtime_id, check, health, false, &correlation_id);
                }
            }
        };
        if let Err(error) = spawn("cortex-health-watch", Box::new(watcher)) {
            self.not_started(&runtime_id, check, &error);
        }
    }

    /// The thread of check `check` could not be created, so nothing will
    /// answer it: the runtime is recorded unavailable, and the check counts as
    /// returned, so the next one is not held back by it.
    fn not_started(&self, runtime_id: &str, check: u64, error: &io::Error) {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        self.log.log(
            LogRecord::new(
                LogLevel::Error,
                MODULE,
                "runtime.health_check_not_started",
                &correlation_id,
            )
            .field("runtime_id", runtime_id)
            .field("reason", error.to_string()),
        );
        let health = RuntimeHealth::not_started(self.clock.now());
        self.record(runtime_id, check, health, true, &correlation_id);
        // This says nothing about the runtime: the next listing checks again
        // instead of trusting it for `HEALTH_MAX_AGE`.
        if let Some(entry) = lock(&self.entries).get_mut(runtime_id)
            && entry.check == check
        {
            entry.recorded = None;
        }
    }

    /// Records the result of check `check` (`worker_returned`) or its
    /// timeout, then announces a change. A timeout does not override a
    /// result; a late result overrides a timeout, since it is newer.
    fn record(
        &self,
        runtime_id: &str,
        check: u64,
        health: RuntimeHealth,
        worker_returned: bool,
        correlation_id: &CorrelationId,
    ) {
        let previous = {
            let mut entries = lock(&self.entries);
            let entry = entries.entry(runtime_id.to_owned()).or_default();
            if worker_returned && entry.check == check {
                entry.in_flight = false;
            }
            if entry.check != check || (!worker_returned && entry.settled) {
                return;
            }
            entry.settled = true;
            entry.recorded = Some(Instant::now());
            std::mem::replace(&mut entry.health, health.clone())
        };
        if previous.differs_from(&health) {
            self.announce(runtime_id, &previous, &health, correlation_id);
        }
    }

    fn announce(
        &self,
        runtime_id: &str,
        previous: &RuntimeHealth,
        health: &RuntimeHealth,
        correlation_id: &CorrelationId,
    ) {
        let level = match health.state {
            HealthState::Unavailable => LogLevel::Warn,
            HealthState::Available | HealthState::Unknown => LogLevel::Info,
        };
        let mut record = LogRecord::new(level, MODULE, "runtime.health_changed", correlation_id)
            .field("runtime_id", runtime_id)
            .field("from", previous.state.as_str())
            .field("to", health.state.as_str());
        if let Some(code) = &health.code {
            record = record.field("code", code.as_str());
        }
        self.log.log(record);
        let mut payload = json!({
            "runtime_id": runtime_id,
            "from": previous.state.as_str(),
            "to": health.state.as_str(),
        });
        if let Some(code) = &health.code {
            payload["code"] = json!(code);
            payload["message"] = json!(health.message);
        }
        self.events.publish(Event {
            event_id: EventId::generate(self.ids.as_ref()),
            event_type: event_types::RUNTIME_HEALTH_CHANGED,
            timestamp: self.clock.now(),
            source: SOURCE,
            correlation_id: correlation_id.clone(),
            payload,
        });
    }
}

impl CortexApi {
    /// The registered runtimes, ordered by id, with what they declare and
    /// their last known health (Plan §10.5, §23; TODO 7.5). Never waits for a
    /// health check: a stale or unknown health starts one in the background,
    /// whose result a later call sees (and `runtime.health_changed`
    /// announces).
    pub fn list_runtimes(&self) -> Result<Vec<RuntimeView>, CortexError> {
        self.list_runtimes_as(&CallContext::DESKTOP)
    }

    /// `list_runtimes` for `context`, a read action.
    pub fn list_runtimes_as(&self, context: &CallContext) -> Result<Vec<RuntimeView>, CortexError> {
        self.run_use_case_as(context, Action::ListRuntimes, |_| {
            Ok(self
                .runtimes
                .runtimes()
                .into_iter()
                .map(|runtime| {
                    self.runtime_health.refresh(&runtime, false);
                    let identity = runtime.identity();
                    let capabilities = runtime.capabilities();
                    let models = runtime.models();
                    RuntimeView {
                        health: self.runtime_health.health(identity.runtime_id.as_str()),
                        runtime_id: identity.runtime_id.as_str().to_owned(),
                        display_name: identity.display_name,
                        adapter_version: identity.adapter_version,
                        cli_version: identity.cli_version,
                        process_strategy: capabilities.process_strategy.as_str(),
                        capabilities: capabilities.declared(),
                        model_selectable: models.selectable,
                        model_hint: models.hint,
                    }
                })
                .collect())
        })
    }

    /// The model names the New agent dialog offers for a runtime. The runtime
    /// must be registered; how its names are found is `list_models`'s.
    pub fn list_runtime_models(&self, runtime_id: &str) -> Result<Vec<String>, CortexError> {
        self.run_use_case_as(&CallContext::DESKTOP, Action::ListRuntimes, |correlation_id| {
            let runtime_id = RuntimeId::parse(runtime_id, correlation_id)?;
            let runtime = self
                .runtimes
                .runtime(&runtime_id)
                .ok_or_else(|| runtime_not_registered(&runtime_id, correlation_id))?;
            self.runtime_setup.list_models(runtime.as_ref(), correlation_id)
        })
    }

    /// Checks every registered runtime again, in the background; returns at
    /// once. The composition root calls it when the Core is `READY`.
    pub fn refresh_runtime_health(&self) {
        for runtime in self.runtimes.runtimes() {
            self.runtime_health.refresh(&runtime, true);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Instant;

    use cortex_domain::lifecycle::CorePhase;
    use cortex_domain::runtime::{ModelListing, ModelOptions};
    use cortex_domain::setup::CommandOutcome;
    use cortex_domain::testing::{FakeRuntime, FakeRuntimeRegistry};

    use super::*;
    use crate::fixture::{Fixture, PER_TURN_RUNTIME, RUNTIME, TERMINAL_RUNTIME, TURN_RUNTIME};
    use crate::threads::refused_thread;

    /// Waits until `done` holds, failing after 10 s.
    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn health_of(fixture: &Fixture, runtime_id: &str) -> RuntimeHealth {
        fixture
            .api
            .list_runtimes()
            .unwrap()
            .into_iter()
            .find(|view| view.runtime_id == runtime_id)
            .expect("the runtime is listed")
            .health
    }

    fn health_events(fixture: &Fixture) -> Vec<serde_json::Value> {
        fixture
            .bus
            .published()
            .into_iter()
            .filter(|event| event.event_type == event_types::RUNTIME_HEALTH_CHANGED)
            .map(|event| event.payload)
            .collect()
    }

    /// Reads a CLI's output as one name per line, the way a runtime's own list prints them.
    fn read_names(outcome: &CommandOutcome) -> Vec<String> {
        outcome.stdout.lines().map(str::to_owned).collect()
    }

    #[test]
    fn offers_the_names_a_runtime_declares_or_its_cli_lists_and_fails_loudly_otherwise() {
        let registry = FakeRuntimeRegistry::with(["none"])
            .with_runtime(FakeRuntime::new("fixed").with_models(ModelOptions::Fixed(&["alpha", "beta"])))
            .with_runtime(FakeRuntime::new("listed").with_models(ModelOptions::Listed(ModelListing {
                args: &["models"],
                read: read_names,
            })));
        let fixture = Fixture::with_runtimes(registry);
        fixture.commands.respond(|_| {
            (
                Vec::new(),
                Ok(CommandOutcome {
                    exit_code: Some(0),
                    stdout: "one/a\ntwo/b\n".to_owned(),
                    ..CommandOutcome::default()
                }),
            )
        });

        assert!(fixture.api.list_runtime_models("none").unwrap().is_empty());
        assert_eq!(fixture.api.list_runtime_models("fixed").unwrap(), ["alpha", "beta"]);
        assert_eq!(fixture.api.list_runtime_models("listed").unwrap(), ["one/a", "two/b"]);

        // A CLI that exits with an error, or does not answer, is an error, never an empty list.
        fixture.commands.respond(|_| {
            (Vec::new(), Ok(CommandOutcome { exit_code: Some(1), ..CommandOutcome::default() }))
        });
        let failed = fixture.api.list_runtime_models("listed").unwrap_err();
        assert_eq!(failed.code(), "runtime.models_unavailable");
        fixture.commands.respond(|_| {
            (Vec::new(), Ok(CommandOutcome { timed_out: true, ..CommandOutcome::default() }))
        });
        let silent = fixture.api.list_runtime_models("listed").unwrap_err();
        assert_eq!(silent.code(), "runtime.models_unavailable");
        assert_eq!(
            fixture.api.list_runtime_models("missing").unwrap_err().code(),
            "agent.runtime_not_registered"
        );
    }

    #[test]
    fn lists_every_registered_runtime_with_what_it_declares() {
        let fixture = Fixture::new();

        let views = fixture.api.list_runtimes().unwrap();

        let ids: Vec<_> = views.iter().map(|view| view.runtime_id.as_str()).collect();
        assert_eq!(
            ids,
            [PER_TURN_RUNTIME, TERMINAL_RUNTIME, RUNTIME, TURN_RUNTIME]
        );
        assert_eq!(views[0].process_strategy, "per_turn");
        let terminal = &views[1];
        assert_eq!(terminal.display_name, format!("Fake {TERMINAL_RUNTIME}"));
        assert_eq!(terminal.capabilities, ["interactive_terminal"]);
        assert_eq!(terminal.process_strategy, "persistent");
        let turns = &views[3];
        assert_eq!(
            turns.capabilities,
            ["interrupt", "streaming", "turn_completion", "context_handoff"]
        );
        assert!(turns.model_selectable);
    }

    /// Refuses only the thread of the check itself, not the one that bounds it.
    fn refuse_the_check_thread(name: &str, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        if name == "cortex-health-check" {
            return refused_thread(name, work);
        }
        os_thread(name, work)
    }

    #[test]
    fn a_check_whose_thread_cannot_start_is_recorded_unavailable_and_does_not_block_the_next() {
        for spawn in [refused_thread as Spawn, refuse_the_check_thread as Spawn] {
            let fixture = Fixture::new();
            wait_until("the first check", || {
                health_of(&fixture, RUNTIME).state == HealthState::Available
            });

            fixture.api.runtime_health.set_spawn(spawn);
            fixture.api.refresh_runtime_health();
            wait_until("the refused check", || {
                health_of(&fixture, RUNTIME).state == HealthState::Unavailable
            });
            let refused = health_of(&fixture, RUNTIME);
            assert_eq!(
                refused.code.as_deref(),
                Some("runtime.health_check_not_started")
            );
            assert!(refused.remediation.is_some());

            // The refused check does not count as still running, and its
            // answer is not trusted for a minute: the next listing checks again.
            fixture.api.runtime_health.set_spawn(os_thread);
            wait_until("the next check", || {
                health_of(&fixture, RUNTIME).state == HealthState::Available
            });
        }
    }

    #[test]
    fn a_check_runs_in_the_background_and_its_result_is_announced_once() {
        let fixture = Fixture::new();

        assert_eq!(health_of(&fixture, RUNTIME).state, HealthState::Unknown);
        wait_until("the check", || {
            health_of(&fixture, RUNTIME).state == HealthState::Available
        });
        let available = health_of(&fixture, RUNTIME);

        assert!(available.checked_at.is_some());
        assert_eq!(
            available.detail.as_deref(),
            Some("the fake runtime is always there")
        );
        let changes: Vec<_> = health_events(&fixture)
            .into_iter()
            .filter(|payload| payload["runtime_id"] == RUNTIME)
            .collect();
        assert_eq!(
            changes,
            [json!({"runtime_id": RUNTIME, "from": "unknown", "to": "available"})]
        );
        assert_eq!(
            fixture.runtimes.fake(RUNTIME).health_checks(),
            1,
            "a fresh result is not checked again"
        );
    }

    #[test]
    fn a_missing_cli_is_unavailable_with_its_remediation_and_the_change_is_announced() {
        let fixture = Fixture::new();
        fixture.api.refresh_runtime_health();
        wait_until("the first check", || {
            health_of(&fixture, RUNTIME).state == HealthState::Available
        });
        fixture
            .runtimes
            .fake(RUNTIME)
            .set_unavailable(Some("fake.exe was not found in PATH"));

        fixture.api.refresh_runtime_health();
        wait_until("the second check", || {
            health_of(&fixture, RUNTIME).state == HealthState::Unavailable
        });

        let health = health_of(&fixture, RUNTIME);
        assert_eq!(health.code.as_deref(), Some("runtime.not_installed"));
        assert_eq!(
            health.message.as_deref(),
            Some("fake.exe was not found in PATH")
        );
        assert_eq!(
            health.remediation.as_deref(),
            Some("Install the fake runtime.")
        );
        let last = health_events(&fixture).pop().unwrap();
        assert_eq!(last["from"], "available");
        assert_eq!(last["to"], "unavailable");
        assert_eq!(last["code"], "runtime.not_installed");
        assert!(fixture.log.records().iter().any(|record| {
            record.event == "runtime.health_changed" && record.level == LogLevel::Warn
        }));
    }

    #[test]
    fn a_slow_check_blocks_neither_the_listing_nor_the_use_cases_and_times_out() {
        let fixture = Fixture::new();
        fixture
            .api
            .runtime_health
            .set_timeout(Duration::from_millis(200));
        let slow = fixture.runtimes.fake(RUNTIME);
        slow.set_health_delay(Duration::from_secs(3));

        let started = Instant::now();
        let first = health_of(&fixture, RUNTIME);
        let agent = fixture.agent_on(RUNTIME);
        fixture.api.start_agent(agent.agent_id()).unwrap();
        fixture.api.send_to_agent(agent.agent_id(), "hi").unwrap();
        fixture.api.stop_agent(agent.agent_id()).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "nothing waited for the slow check: {:?}",
            started.elapsed()
        );
        assert_eq!(first.state, HealthState::Unknown);

        wait_until("the timeout", || {
            health_of(&fixture, RUNTIME).state == HealthState::Unavailable
        });
        assert_eq!(
            health_of(&fixture, RUNTIME).code.as_deref(),
            Some("runtime.health_timeout")
        );
        // The slow check is still in flight: listing again starts no second.
        fixture.api.refresh_runtime_health();
        assert_eq!(slow.health_checks(), 1);
        // Its late answer is newer than the timeout and replaces it.
        wait_until("the late answer", || {
            health_of(&fixture, RUNTIME).state == HealthState::Available
        });
    }

    #[test]
    fn listing_the_runtimes_is_a_read_and_needs_no_ready_core() {
        let fixture = Fixture::starting();
        assert_eq!(fixture.api.phase(), CorePhase::Starting);

        assert_eq!(fixture.api.list_runtimes().unwrap().len(), 4);
    }
}
