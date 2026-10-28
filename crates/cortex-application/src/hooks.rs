//! Hooks Engine (TODO 11.1–11.2, ADR 0016): runs the hooks of `hooks.json`
//! when their events are published, without ever slowing down or breaking the
//! publisher.
//!
//! The subscriber only copies an event whose type some enabled hook names into
//! a bounded queue, and only while the Core is `READY`. One worker thread
//! takes the events in publication order and, for each, reads its facts (the
//! Agent or Task it names), selects the hooks it triggers in their order
//! (`order`, then `name`) and runs them one after the other. Before a hook
//! runs, the recursion guard checks the chain of hooks behind the event: a
//! hook never runs for an event its own action caused, and no chain grows past
//! `MAX_HOOK_DEPTH`. A notification runs in place; a message or a Task runs
//! through the Core's use cases, as the `hook` caller, on a thread of its own
//! that the worker waits for at most the hook's timeout. An action that
//! outlives its timeout cannot be cancelled safely (it is a use case in
//! progress): it is recorded as timed out with an unknown outcome, left to
//! finish on its own thread, and its late result is logged; while
//! `MAX_ABANDONED` such actions run, new actions are refused. Every run ends
//! with `hook.executed` or `hook.failed` (duration, result, reason); no hook
//! may name a `hook.*` event, so these never start another hook. No lock is
//! held while an action runs.

use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cortex_domain::behavior::InvalidEntry;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::{Event, EventSubscriber, event_types};
use cortex_domain::hook::{HookAction, HookCatalog, HookDefinition, HookOrigin, TriggerFacts};
use cortex_domain::ids::{
    AgentId, CorrelationId, EventId, ExecutionId, ProjectId, RuntimeId, TaskId,
};
use cortex_domain::ports::{ClockPort, EventBusPort, IdPort, LogLevel, LogPort, LogRecord};
use cortex_domain::task::{Objective, Task};
use cortex_domain::time::Timestamp;
use serde_json::{Value, json};

use crate::context::CallContext;
use crate::orchestration::{CreateObjectiveRequest, CreateTaskRequest};
use crate::{Access, CortexApi};

const MODULE: &str = "application.hooks";
/// Source of the `hook.*` events.
const SOURCE: &str = "HooksEngine";
/// Events waiting for the worker; one more is dropped and recorded.
const MAX_QUEUED: usize = 64;
/// Actions still running after their timeout; while this many run, a new
/// action is refused.
const MAX_ABANDONED: usize = 4;
/// How long `DRAINING` waits for the hook in progress: the longest timeout.
const PAUSE_TIMEOUT: Duration = Duration::from_secs(60);
/// The runs the Hooks screen shows; older ones are dropped.
const MAX_RUNS_KEPT: usize = 50;

/// The hooks of `hooks.json` as the Hooks screen shows them: the valid ones
/// in execution order, the invalid entries with their reason, and the latest
/// runs, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HooksView {
    pub hooks: Vec<HookDefinition>,
    pub invalid: Vec<InvalidEntry>,
    pub runs: Vec<HookRun>,
}

/// One run of a hook, as `hook.executed` or `hook.failed` told it. `hook` is
/// `None` for an event dropped before any hook was chosen (a full queue).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookRun {
    pub at: Timestamp,
    pub hook: Option<String>,
    pub trigger: String,
    pub outcome: HookOutcome,
    /// The reason of a failure (`hook.timeout`, ...).
    pub code: Option<String>,
    /// The notification of `notify`, or what went wrong.
    pub message: Option<String>,
    pub duration_ms: u64,
    /// The chain of hooks, first to last.
    pub origin: Vec<String>,
    /// What the action did: the Task it created or the Agent it wrote to.
    pub effect: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookOutcome {
    Executed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Before `READY` and while draining: events are not taken.
    Paused,
    Running,
    Stopped,
}

struct EngineState {
    mode: Mode,
    queue: VecDeque<Event>,
    /// The worker is handling an event.
    in_job: bool,
}

/// The Hooks Engine of a Core: owns the worker thread, which it ends when it
/// is dropped or stopped.
pub(crate) struct Hooks {
    engine: Arc<HookEngine>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// What the subscriber, the worker and the owner share.
struct HookEngine {
    catalog: HookCatalog,
    state: Mutex<EngineState>,
    changed: Condvar,
    /// Actions running past their timeout.
    abandoned: Arc<AtomicUsize>,
    /// The latest runs, oldest first, at most `MAX_RUNS_KEPT`.
    runs: Mutex<VecDeque<HookRun>>,
    events: Arc<dyn EventBusPort>,
    log: Arc<dyn LogPort>,
    ids: Arc<dyn IdPort>,
    clock: Arc<dyn ClockPort>,
}

impl Hooks {
    /// Starts the worker, paused until the Core is `READY`; without hooks,
    /// no thread. `api` is the Core the actions run through.
    pub(crate) fn start(
        catalog: HookCatalog,
        api: Weak<CortexApi>,
        events: Arc<dyn EventBusPort>,
        log: Arc<dyn LogPort>,
        ids: Arc<dyn IdPort>,
        clock: Arc<dyn ClockPort>,
    ) -> Self {
        let engine = Arc::new(HookEngine {
            catalog,
            state: Mutex::new(EngineState {
                mode: Mode::Paused,
                queue: VecDeque::new(),
                in_job: false,
            }),
            changed: Condvar::new(),
            abandoned: Arc::new(AtomicUsize::new(0)),
            runs: Mutex::new(VecDeque::new()),
            events,
            log,
            ids,
            clock,
        });
        let mut thread = None;
        if !engine.catalog.hooks().is_empty() {
            let worker = Arc::clone(&engine);
            match thread::Builder::new()
                .name("cortex-hooks".to_owned())
                .spawn(move || worker.run(&api))
            {
                Ok(spawned) => thread = Some(spawned),
                Err(_) => engine.log.log(
                    LogRecord::new(
                        LogLevel::Error,
                        MODULE,
                        "hooks.worker_not_started",
                        &CorrelationId::generate(engine.ids.as_ref()),
                    )
                    .field("message", "the hooks worker thread could not be created"),
                ),
            }
        }
        Self {
            engine,
            thread: Mutex::new(thread),
        }
    }

    /// The catalog and the latest runs, newest first.
    pub(crate) fn view(&self) -> HooksView {
        HooksView {
            hooks: self.engine.catalog.hooks().to_vec(),
            invalid: self.engine.catalog.invalid().to_vec(),
            runs: lock(&self.engine.runs).iter().rev().cloned().collect(),
        }
    }

    /// The subscriber that feeds the worker from the Event Bus.
    pub(crate) fn trigger(&self) -> HookTrigger {
        HookTrigger(Arc::clone(&self.engine))
    }

    /// The Core is `READY`: take events from now on.
    pub(crate) fn resume(&self) {
        self.engine.resume();
    }

    /// See [`HookEngine::pause`].
    pub(crate) fn pause(&self) {
        self.engine.pause();
    }

    /// Ends the worker and waits for it, unless the caller is the worker
    /// itself (the last owner of the Core may be it). Idempotent.
    pub(crate) fn stop(&self) {
        self.engine.stop();
        let thread = lock(&self.thread).take();
        if let Some(thread) = thread
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        self.stop();
    }
}

impl HookEngine {
    fn resume(&self) {
        let mut state = self.lock();
        if state.mode == Mode::Paused {
            state.mode = Mode::Running;
            self.changed.notify_all();
        }
    }

    /// The Core drains: no new event is taken, those still queued are dropped
    /// (logged), and the hook in progress ends before this returns, or
    /// `PAUSE_TIMEOUT` passed.
    fn pause(&self) {
        let mut state = self.lock();
        if state.mode == Mode::Running {
            state.mode = Mode::Paused;
        }
        let dropped = state.queue.len();
        state.queue.clear();
        let (_state, waited) = self
            .changed
            .wait_timeout_while(state, PAUSE_TIMEOUT, |state| state.in_job)
            .unwrap_or_else(PoisonError::into_inner);
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        if dropped > 0 {
            self.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "hooks.dropped_on_shutdown",
                    &correlation_id,
                )
                .field("events", u32::try_from(dropped).unwrap_or(u32::MAX)),
            );
        }
        if waited.timed_out() {
            self.log.log(LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "hooks.pause_timeout",
                &correlation_id,
            ));
        }
    }

    fn stop(&self) {
        let mut state = self.lock();
        state.mode = Mode::Stopped;
        state.queue.clear();
        self.changed.notify_all();
    }

    /// Queues an event a hook may react to; called on the publisher's thread,
    /// so it never blocks beyond a short lock.
    fn enqueue(&self, event: &Event) {
        let full = {
            let mut state = self.lock();
            if state.mode != Mode::Running {
                return;
            }
            if state.queue.len() >= MAX_QUEUED {
                true
            } else {
                state.queue.push_back(event.clone());
                self.changed.notify_all();
                false
            }
        };
        if full {
            self.publish_failure(
                None,
                event,
                &Failure {
                    code: "hook.queue_full",
                    message: format!(
                        "{MAX_QUEUED} events already wait for their hooks; this one is dropped"
                    ),
                    outcome_unknown: false,
                },
                None,
                Duration::ZERO,
            );
        }
    }

    fn run(&self, api: &Weak<CortexApi>) {
        loop {
            let event = {
                let mut state = self.lock();
                loop {
                    match state.mode {
                        Mode::Stopped => return,
                        Mode::Running if !state.queue.is_empty() => break,
                        Mode::Running | Mode::Paused => {
                            state = self
                                .changed
                                .wait(state)
                                .unwrap_or_else(PoisonError::into_inner);
                        }
                    }
                }
                state.in_job = true;
                state.queue.pop_front().expect("checked above")
            };
            // A panic while handling an event (a bug) must neither end the
            // worker nor leave `in_job` set, which `pause` waits on.
            let handled = panic::catch_unwind(AssertUnwindSafe(|| {
                if let Some(api) = api.upgrade() {
                    self.handle(&api, &event);
                }
            }));
            if handled.is_err() {
                self.log.log(
                    LogRecord::new(
                        LogLevel::Error,
                        MODULE,
                        "hooks.job_panicked",
                        &event.correlation_id,
                    )
                    .field("event_type", event.event_type)
                    .field("event_id", event.event_id.as_str()),
                );
            }
            let mut state = self.lock();
            state.in_job = false;
            self.changed.notify_all();
        }
    }

    /// Runs, in order, every hook the event triggers. A draining Core stops
    /// it between two hooks.
    fn handle(&self, api: &Arc<CortexApi>, event: &Event) {
        let facts = api.trigger_facts(event);
        for hook in self.catalog.triggered(event.event_type, &facts) {
            if self.lock().mode != Mode::Running {
                return;
            }
            self.run_hook(api, hook, event, &facts);
        }
    }

    fn run_hook(
        &self,
        api: &Arc<CortexApi>,
        hook: &HookDefinition,
        event: &Event,
        facts: &TriggerFacts,
    ) {
        let started = Instant::now();
        let origin = match hook.admit(facts.origin.as_ref()) {
            Ok(origin) => origin,
            Err(refusal) => {
                let failure = Failure {
                    code: refusal.code(),
                    message: refusal.message(),
                    outcome_unknown: false,
                };
                self.publish_failure(
                    Some(hook),
                    event,
                    &failure,
                    facts.origin.as_ref(),
                    Duration::ZERO,
                );
                return;
            }
        };
        let result = match hook.action() {
            // Done in place: nothing to wait for (Plan §42.5.7).
            HookAction::Notify { message } => {
                self.log.log(
                    LogRecord::new(
                        LogLevel::Info,
                        MODULE,
                        "hook.notification",
                        &event.correlation_id,
                    )
                    .field("hook", hook.name())
                    .field("trigger", event.event_type)
                    .field("message", message.as_str()),
                );
                Ok(json!({ "message": message }))
            }
            HookAction::SendMessage { .. } | HookAction::CreateTask { .. } => {
                self.run_with_timeout(api, hook, event, facts, &origin)
            }
        };
        match result {
            Ok(effect) => self.publish_executed(hook, event, &origin, started.elapsed(), effect),
            Err(failure) => {
                self.publish_failure(
                    Some(hook),
                    event,
                    &failure,
                    Some(&origin),
                    started.elapsed(),
                );
            }
        }
    }

    /// Runs the action on a thread of its own and waits at most the hook's
    /// timeout for it.
    fn run_with_timeout(
        &self,
        api: &Arc<CortexApi>,
        hook: &HookDefinition,
        event: &Event,
        facts: &TriggerFacts,
        origin: &HookOrigin,
    ) -> Result<Value, Failure> {
        if self.abandoned.load(Ordering::SeqCst) >= MAX_ABANDONED {
            return Err(Failure {
                code: "hook.saturated",
                message: format!(
                    "{MAX_ABANDONED} actions of hooks still run past their timeout; this one does not start"
                ),
                outcome_unknown: false,
            });
        }
        let slot = Arc::new(Mutex::new(Slot::Waiting));
        let (sender, receiver) = mpsc::channel();
        let action = Pending {
            api: Arc::clone(api),
            context: CallContext::hook(origin.clone()),
            action: hook.action().clone(),
            facts: facts.clone(),
            slot: Arc::clone(&slot),
            abandoned: Arc::clone(&self.abandoned),
            log: Arc::clone(&self.log),
            hook: hook.name().to_owned(),
            correlation_id: event.correlation_id.clone(),
        };
        let spawned = thread::Builder::new()
            .name("cortex-hook-action".to_owned())
            .spawn(move || action.run(&sender));
        if spawned.is_err() {
            return Err(Failure {
                code: "hook.not_started",
                message: "the thread of the action could not be created".to_owned(),
                outcome_unknown: false,
            });
        }
        let outcome = match receiver.recv_timeout(Duration::from_millis(hook.timeout_ms())) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => {
                let mut slot = lock(&slot);
                // It may have finished between the timeout and the lock.
                if let Ok(outcome) = receiver.try_recv() {
                    outcome
                } else {
                    *slot = Slot::Abandoned;
                    self.abandoned.fetch_add(1, Ordering::SeqCst);
                    return Err(Failure {
                        code: "hook.timeout",
                        message: format!(
                            "the action did not end within {} ms; it keeps running and its outcome is unknown",
                            hook.timeout_ms()
                        ),
                        outcome_unknown: true,
                    });
                }
            }
            Err(RecvTimeoutError::Disconnected) => ActionOutcome::Panicked(
                "the thread of the action ended without a result".to_owned(),
            ),
        };
        match outcome {
            ActionOutcome::Done(effect) => Ok(effect),
            ActionOutcome::Failed(error) => Err(Failure {
                code: "hook.action_failed",
                message: format!("{}: {}", error.code(), error.message()),
                outcome_unknown: false,
            }),
            ActionOutcome::Panicked(message) => Err(Failure {
                code: "hook.panicked",
                message,
                outcome_unknown: false,
            }),
        }
    }

    fn publish_executed(
        &self,
        hook: &HookDefinition,
        event: &Event,
        origin: &HookOrigin,
        duration: Duration,
        effect: Value,
    ) {
        let mut payload = self.payload(Some(hook), event, Some(origin), duration);
        payload["outcome"] = json!("executed");
        let text = |key: &str| effect.get(key).and_then(Value::as_str).map(str::to_owned);
        self.remember(HookRun {
            at: self.clock.now(),
            hook: Some(hook.name().to_owned()),
            trigger: event.event_type.to_owned(),
            outcome: HookOutcome::Executed,
            code: None,
            message: text("message"),
            duration_ms: millis(duration),
            origin: origin.hooks().to_vec(),
            effect: text("task_id")
                .map(|task_id| format!("task {task_id}"))
                .or_else(|| text("agent_id").map(|agent_id| format!("agent {agent_id}"))),
        });
        if let Value::Object(fields) = effect {
            for (key, value) in fields {
                payload[key.as_str()] = value;
            }
        }
        self.log.log(
            LogRecord::new(
                LogLevel::Info,
                MODULE,
                event_types::HOOK_EXECUTED,
                &event.correlation_id,
            )
            .field("hook", hook.name())
            .field("trigger", event.event_type)
            .field("action", hook.action().kind())
            .field(
                "duration_ms",
                u32::try_from(millis(duration)).unwrap_or(u32::MAX),
            ),
        );
        self.publish(event_types::HOOK_EXECUTED, event, payload);
    }

    fn publish_failure(
        &self,
        hook: Option<&HookDefinition>,
        event: &Event,
        failure: &Failure,
        origin: Option<&HookOrigin>,
        duration: Duration,
    ) {
        self.remember(HookRun {
            at: self.clock.now(),
            hook: hook.map(|hook| hook.name().to_owned()),
            trigger: event.event_type.to_owned(),
            outcome: HookOutcome::Failed,
            code: Some(failure.code.to_owned()),
            message: Some(failure.message.clone()),
            duration_ms: millis(duration),
            origin: origin
                .map(|origin| origin.hooks().to_vec())
                .unwrap_or_default(),
            effect: None,
        });
        let mut payload = self.payload(hook, event, origin, duration);
        payload["outcome"] = json!("failed");
        payload["code"] = json!(failure.code);
        payload["message"] = json!(failure.message);
        payload["outcome_unknown"] = json!(failure.outcome_unknown);
        self.log.log(
            LogRecord::new(
                LogLevel::Warn,
                MODULE,
                event_types::HOOK_FAILED,
                &event.correlation_id,
            )
            .field("hook", hook.map_or("", HookDefinition::name))
            .field("trigger", event.event_type)
            .field("code", failure.code)
            .field("message", failure.message.as_str())
            .field(
                "duration_ms",
                u32::try_from(millis(duration)).unwrap_or(u32::MAX),
            ),
        );
        self.publish(event_types::HOOK_FAILED, event, payload);
    }

    fn remember(&self, run: HookRun) {
        let mut runs = lock(&self.runs);
        if runs.len() == MAX_RUNS_KEPT {
            runs.pop_front();
        }
        runs.push_back(run);
    }

    /// The fields every `hook.*` event has. `origin` is the chain up to and
    /// including the hook, or, for a refused one, the chain that caused the
    /// event.
    fn payload(
        &self,
        hook: Option<&HookDefinition>,
        event: &Event,
        origin: Option<&HookOrigin>,
        duration: Duration,
    ) -> Value {
        json!({
            "hook": hook.map(HookDefinition::name),
            "action": hook.map(|hook| hook.action().kind()),
            "scope": hook.map(|hook| hook.scope().describe()),
            "trigger": event.event_type,
            "trigger_event_id": event.event_id.as_str(),
            "origin": origin.map(HookOrigin::to_json),
            "duration_ms": millis(duration),
        })
    }

    /// A `hook.*` event, under the correlation id of the event that triggered
    /// the hook.
    fn publish(&self, event_type: &'static str, trigger: &Event, payload: Value) {
        self.events.publish(Event {
            event_id: EventId::generate(self.ids.as_ref()),
            event_type,
            timestamp: self.clock.now(),
            source: SOURCE,
            correlation_id: trigger.correlation_id.clone(),
            payload,
        });
    }

    fn lock(&self) -> MutexGuard<'_, EngineState> {
        lock(&self.state)
    }
}

/// Feeds the engine from the Event Bus.
pub(crate) struct HookTrigger(Arc<HookEngine>);

impl EventSubscriber for HookTrigger {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        if self.0.catalog.listens_to(event.event_type) {
            self.0.enqueue(event);
        }
        Ok(())
    }
}

/// Why a hook did not complete.
struct Failure {
    code: &'static str,
    message: String,
    /// The action may still be running and may yet take effect.
    outcome_unknown: bool,
}

/// Who receives the outcome of an action: the worker while it waits, the
/// action's own thread once the worker gave up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Waiting,
    Abandoned,
}

enum ActionOutcome {
    Done(Value),
    Failed(CortexError),
    Panicked(String),
}

/// An action about to run on its own thread.
struct Pending {
    api: Arc<CortexApi>,
    context: CallContext,
    action: HookAction,
    facts: TriggerFacts,
    slot: Arc<Mutex<Slot>>,
    abandoned: Arc<AtomicUsize>,
    log: Arc<dyn LogPort>,
    hook: String,
    correlation_id: CorrelationId,
}

impl Pending {
    fn run(self, sender: &mpsc::Sender<ActionOutcome>) {
        let outcome = match panic::catch_unwind(AssertUnwindSafe(|| {
            self.api
                .run_hook_action(&self.context, &self.action, &self.facts)
        })) {
            Ok(Ok(effect)) => ActionOutcome::Done(effect),
            Ok(Err(error)) => ActionOutcome::Failed(error),
            Err(panic) => ActionOutcome::Panicked(panic_message(panic.as_ref())),
        };
        let slot = lock(&self.slot);
        if *slot == Slot::Abandoned {
            let (level, result) = match &outcome {
                ActionOutcome::Done(_) => (LogLevel::Info, "executed".to_owned()),
                ActionOutcome::Failed(error) => (LogLevel::Warn, error.code().to_owned()),
                ActionOutcome::Panicked(_) => (LogLevel::Warn, "panicked".to_owned()),
            };
            self.log.log(
                LogRecord::new(level, MODULE, "hook.late_outcome", &self.correlation_id)
                    .field("hook", self.hook.as_str())
                    .field("result", result),
            );
            self.abandoned.fetch_sub(1, Ordering::SeqCst);
        } else {
            let _ = sender.send(outcome);
        }
        // The Core is released only after the outcome was handed over: the
        // worker may be the one that waits for this thread's result.
        drop(slot);
        drop(self.api);
    }
}

impl CortexApi {
    /// The hooks read at boot, valid or not, and their latest runs (the
    /// Hooks screen, ADR 0016). Changing them takes editing `hooks.json` and
    /// a restart.
    pub fn list_hooks(&self) -> Result<HooksView, CortexError> {
        self.run_use_case("list_hooks", Access::Read, |_| Ok(self.hooks.view()))
    }

    /// The typed facts of a trigger event: its payload first, then the Task
    /// or Agent it names (read directly: no use case, nothing authorized).
    /// A fact that cannot be read stays `None`, so a scope or filter on it
    /// does not match.
    pub(crate) fn trigger_facts(&self, event: &Event) -> TriggerFacts {
        let text = |field: &str| event.payload.get(field).and_then(Value::as_str);
        let correlation_id = &event.correlation_id;
        let mut facts = TriggerFacts {
            origin: HookOrigin::from_payload(&event.payload),
            ..TriggerFacts::default()
        };
        if event.event_type.starts_with("task.") {
            facts.failure_code = text("cause_code").map(str::to_owned);
            let found = text("task_id").and_then(|task_id| {
                let task_id = TaskId::from_string(task_id);
                let objective = self
                    .orchestrator
                    .objective_of(&task_id, correlation_id)
                    .ok()?;
                Some((objective, task_id))
            });
            if let Some((objective, task_id)) = &found
                && let Some(task) = objective.task(task_id)
            {
                facts.project_id = Some(task.project_id().clone());
                facts.task_type = Some(task.task_type());
                // The attempt the event names: by the time the worker reads
                // the Task, a retry may already run on another Agent.
                let attempt = match text("execution_id") {
                    Some(execution_id) => objective
                        .execution(&ExecutionId::from_string(execution_id))
                        .filter(|execution| execution.task_id() == task_id),
                    None => objective.last_execution(task_id),
                };
                if let Some(attempt) = attempt {
                    facts.agent_id = Some(attempt.agent_id().clone());
                    facts.runtime_id = Some(attempt.runtime_id().clone());
                }
                facts.origin = facts.origin.or_else(|| task.origin().cloned());
            }
            return facts;
        }
        let Some(agent_id) = text("agent_id").map(AgentId::from_string) else {
            return facts;
        };
        facts.failure_code = text("failure_code").map(str::to_owned);
        match self.agents.get(&agent_id, correlation_id) {
            Ok(agent) => {
                facts.project_id = Some(agent.project_id().clone());
                facts.runtime_id = Some(agent.runtime_id().clone());
            }
            Err(_) => {
                facts.project_id = text("project_id").map(ProjectId::from_string);
                facts.runtime_id = text("runtime_id")
                    .and_then(|runtime| RuntimeId::try_from(runtime.to_owned()).ok());
            }
        }
        facts.agent_id = Some(agent_id);
        // An Agent leaving `BUSY` names the attempt: its Task's origin is the
        // event's (an Agent released after the Task of a hook).
        if facts.origin.is_none()
            && let Some(execution_id) = text("execution_id")
        {
            facts.origin = self
                .orchestrator
                .list(correlation_id)
                .ok()
                .and_then(|objectives| {
                    task_of(&objectives, &ExecutionId::from_string(execution_id))
                        .and_then(|task| task.origin().cloned())
                });
        }
        facts
    }

    /// Runs the action of a hook through the Core's use cases, as `context`
    /// (the `hook` caller): authorized and validated like any other call.
    /// Returns what it did, for `hook.executed`.
    fn run_hook_action(
        &self,
        context: &CallContext,
        action: &HookAction,
        facts: &TriggerFacts,
    ) -> Result<Value, CortexError> {
        match action {
            HookAction::Notify { message } => Ok(json!({ "message": message })),
            HookAction::SendMessage { agent_id, text } => {
                self.send_to_agent_as(context, agent_id, text)?;
                Ok(json!({ "agent_id": agent_id.as_str() }))
            }
            HookAction::CreateTask {
                title,
                description,
                task_type,
                priority,
                agent_id,
            } => {
                let project_id = facts.project_id.clone().ok_or_else(|| {
                    CortexError::new(
                        "hook.project_unknown",
                        ErrorCategory::User,
                        "The project of the event that triggered the hook is not known",
                        &CorrelationId::generate(self.ids.as_ref()),
                    )
                })?;
                let view = self.create_objective_as(
                    context,
                    CreateObjectiveRequest {
                        project_id,
                        title: title.clone(),
                        tasks: vec![CreateTaskRequest {
                            model: None,
                            key: "task".to_owned(),
                            title: title.clone(),
                            description: description.clone(),
                            task_type: Some(task_type.as_str().to_owned()),
                            priority: Some(priority.as_str().to_owned()),
                            depends_on: Vec::new(),
                            assigned_agent_id: agent_id.clone(),
                            requirements: Vec::new(),
                            outputs: Vec::new(),
                            paths: Vec::new(),
                            timeout_secs: None,
                            max_retries: None,
                        }],
                    },
                )?;
                Ok(json!({
                    "objective_id": view.objective.objective_id().as_str(),
                    "task_id": view.tasks.first().map(|task| task.task.task_id().as_str()),
                }))
            }
        }
    }
}

/// The Task one of whose attempts is `execution_id`.
fn task_of<'a>(objectives: &'a [Objective], execution_id: &ExecutionId) -> Option<&'a Task> {
    objectives.iter().find_map(|objective| {
        objective
            .execution(execution_id)
            .and_then(|execution| objective.task(execution.task_id()))
    })
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "the action panicked".to_owned())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
