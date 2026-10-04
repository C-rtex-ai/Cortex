//! Test doubles shared by the tests of every layer. Available to other crates
//! through the `testing` feature; they are not part of the production API.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::agent::Agent;
use crate::error::{CortexError, ErrorCategory};
use crate::event::{Event, EventSubscriber, Subscription};
use crate::ids::{AgentId, CorrelationId, ProcessId, ProjectId, RuntimeId};
use crate::ports::{
    AgentRepository, ClockPort, EventBusPort, FilesystemPort, IdPort, ProjectRepository,
    RuntimeRegistryPort,
};
use crate::process::{OutputStream, ProcessExit, ProcessState};
use crate::project::Project;
use crate::runtime::{
    AgentRuntime, RuntimeEvent, RuntimeEventSink, RuntimeSession, RuntimeStartRequest,
};
use crate::time::Timestamp;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write_failed(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "storage.write_failed",
        ErrorCategory::Integration,
        "Injected write failure",
        correlation_id,
    )
    .with_cause(std::io::Error::other("disk full"))
}

/// Ids `"<prefix>-1"`, `"<prefix>-2"`, ...
pub struct SequentialIds {
    prefix: String,
    next: AtomicU64,
}

impl SequentialIds {
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            next: AtomicU64::new(1),
        }
    }
}

impl IdPort for SequentialIds {
    fn new_id(&self) -> String {
        format!(
            "{}-{}",
            self.prefix,
            self.next.fetch_add(1, Ordering::SeqCst)
        )
    }
}

/// Clock that only moves when told to.
pub struct FakeClock(AtomicI64);

impl FakeClock {
    pub fn new(millis: i64) -> Self {
        Self(AtomicI64::new(millis))
    }

    pub fn set(&self, millis: i64) {
        self.0.store(millis, Ordering::SeqCst);
    }

    pub fn advance(&self, millis: i64) {
        self.0.fetch_add(millis, Ordering::SeqCst);
    }
}

impl ClockPort for FakeClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(self.0.load(Ordering::SeqCst))
    }
}

#[derive(Default)]
pub struct InMemoryProjectRepository {
    projects: Mutex<Vec<Project>>,
    fail_writes: AtomicBool,
}

impl InMemoryProjectRepository {
    pub fn new() -> Self {
        Self::default()
    }

    /// While `true`, `insert` fails with an `Integration` error.
    pub fn fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::SeqCst);
    }
}

impl ProjectRepository for InMemoryProjectRepository {
    fn insert(&self, project: &Project, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        let mut projects = lock(&self.projects);
        if projects
            .iter()
            .any(|stored| stored.project_id() == project.project_id())
        {
            return Err(CortexError::new(
                "project.duplicate_id",
                ErrorCategory::Internal,
                format!("Project {} already exists", project.project_id()),
                correlation_id,
            ));
        }
        projects.push(project.clone());
        Ok(())
    }

    fn get(
        &self,
        project_id: &ProjectId,
        _correlation_id: &CorrelationId,
    ) -> Result<Option<Project>, CortexError> {
        let projects = lock(&self.projects);
        Ok(projects
            .iter()
            .find(|stored| stored.project_id() == project_id)
            .cloned())
    }

    fn list(&self, _correlation_id: &CorrelationId) -> Result<Vec<Project>, CortexError> {
        Ok(lock(&self.projects).clone())
    }
}

#[derive(Default)]
pub struct InMemoryAgentRepository {
    agents: Mutex<Vec<Agent>>,
    fail_writes: AtomicBool,
}

impl InMemoryAgentRepository {
    pub fn new() -> Self {
        Self::default()
    }

    /// While `true`, `insert`, `update` and `remove` fail with an `Integration`
    /// error and change nothing.
    pub fn fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::SeqCst);
    }
}

impl AgentRepository for InMemoryAgentRepository {
    fn insert(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        let mut agents = lock(&self.agents);
        if agents
            .iter()
            .any(|stored| stored.agent_id() == agent.agent_id())
        {
            return Err(CortexError::new(
                "agent.duplicate_id",
                ErrorCategory::Internal,
                format!("Agent {} already exists", agent.agent_id()),
                correlation_id,
            ));
        }
        agents.push(agent.clone());
        Ok(())
    }

    fn update(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        let mut agents = lock(&self.agents);
        let stored = agents
            .iter_mut()
            .find(|stored| stored.agent_id() == agent.agent_id())
            .ok_or_else(|| Agent::not_found_error(agent.agent_id(), correlation_id))?;
        *stored = agent.clone();
        Ok(())
    }

    fn remove(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        let mut agents = lock(&self.agents);
        let index = agents
            .iter()
            .position(|stored| stored.agent_id() == agent_id)
            .ok_or_else(|| Agent::not_found_error(agent_id, correlation_id))?;
        agents.remove(index);
        Ok(())
    }

    fn get(
        &self,
        agent_id: &AgentId,
        _correlation_id: &CorrelationId,
    ) -> Result<Option<Agent>, CortexError> {
        let agents = lock(&self.agents);
        Ok(agents
            .iter()
            .find(|stored| stored.agent_id() == agent_id)
            .cloned())
    }

    fn list(&self, _correlation_id: &CorrelationId) -> Result<Vec<Agent>, CortexError> {
        Ok(lock(&self.agents).clone())
    }
}

/// Records what was published instead of delivering it, so a test can assert
/// on the events a component emits.
#[derive(Default)]
pub struct RecordingEventBus {
    events: Mutex<Vec<Event>>,
}

impl RecordingEventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn published(&self) -> Vec<Event> {
        lock(&self.events).clone()
    }
}

impl EventBusPort for RecordingEventBus {
    fn publish(&self, event: Event) {
        lock(&self.events).push(event);
    }

    fn subscribe(&self, _subscriber: Arc<dyn EventSubscriber>) -> Subscription {
        unimplemented!("RecordingEventBus only records published events and has no subscribers")
    }
}

/// Filesystem where only the listed directories exist; every other operation
/// succeeds without doing anything.
#[derive(Default)]
pub struct FakeFilesystem {
    directories: BTreeSet<PathBuf>,
}

impl FakeFilesystem {
    pub fn with_directories(directories: impl IntoIterator<Item = impl Into<PathBuf>>) -> Self {
        Self {
            directories: directories.into_iter().map(Into::into).collect(),
        }
    }
}

impl FilesystemPort for FakeFilesystem {
    fn create_dir_all(
        &self,
        _path: &Path,
        _correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        Ok(())
    }

    fn is_directory(
        &self,
        path: &Path,
        _correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        Ok(self.directories.contains(path))
    }

    fn read_file(
        &self,
        _path: &Path,
        _correlation_id: &CorrelationId,
    ) -> Result<Option<Vec<u8>>, CortexError> {
        Ok(None)
    }

    fn write_file_atomic(
        &self,
        _path: &Path,
        _contents: &[u8],
        _correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        Ok(())
    }
}

/// One [`FakeRuntime`] per given id.
#[derive(Default)]
pub struct FakeRuntimeRegistry {
    runtimes: Vec<Arc<FakeRuntime>>,
}

impl FakeRuntimeRegistry {
    pub fn with(runtime_ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            runtimes: runtime_ids
                .into_iter()
                .map(|id| Arc::new(FakeRuntime::new(&id.into())))
                .collect(),
        }
    }

    /// The fake registered as `runtime_id`, to script and inspect it.
    pub fn fake(&self, runtime_id: &str) -> Arc<FakeRuntime> {
        self.runtimes
            .iter()
            .find(|runtime| runtime.runtime_id.as_str() == runtime_id)
            .cloned()
            .expect("the runtime is registered in the fake registry")
    }
}

impl RuntimeRegistryPort for FakeRuntimeRegistry {
    fn runtime(&self, runtime_id: &RuntimeId) -> Option<Arc<dyn AgentRuntime>> {
        self.runtimes
            .iter()
            .find(|runtime| runtime.runtime_id == *runtime_id)
            .map(|runtime| Arc::clone(runtime) as Arc<dyn AgentRuntime>)
    }
}

/// How the sessions a [`FakeRuntime`] starts behave until they are ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeStart {
    /// The handshake succeeds at once.
    Ready,
    /// `start` fails before any process exists, like a missing executable.
    FailToLaunch,
    /// The process exits with code 1 during the handshake.
    ExitDuringStartup,
    /// The handshake never comes: `wait_ready` returns when the session is
    /// stopped or the timeout passes.
    Hang,
}

/// Deterministic runtime without processes: the base of the runtime contract
/// tests. Its sessions echo every input as `echo: <input>` on stdout.
pub struct FakeRuntime {
    runtime_id: RuntimeId,
    start: Mutex<FakeStart>,
    sessions: Mutex<Vec<Arc<FakeRuntimeSession>>>,
}

impl FakeRuntime {
    pub fn new(runtime_id: &str) -> Self {
        let correlation_id = CorrelationId::generate(&SequentialIds::new("fake"));
        Self {
            runtime_id: RuntimeId::parse(runtime_id, &correlation_id).unwrap(),
            start: Mutex::new(FakeStart::Ready),
            sessions: Mutex::default(),
        }
    }

    pub fn set_start(&self, start: FakeStart) {
        *lock(&self.start) = start;
    }

    /// Every session started so far, oldest first.
    pub fn sessions(&self) -> Vec<Arc<FakeRuntimeSession>> {
        lock(&self.sessions).clone()
    }

    /// Sessions whose process has not ended.
    pub fn running(&self) -> usize {
        self.sessions()
            .iter()
            .filter(|session| session.is_running())
            .count()
    }
}

impl AgentRuntime for FakeRuntime {
    fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    fn start(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let start = *lock(&self.start);
        if start == FakeStart::FailToLaunch {
            return Err(CortexError::new(
                "runtime.not_installed",
                ErrorCategory::Integration,
                "The fake runtime cannot be launched",
                correlation_id,
            )
            .with_remediation("Install the fake runtime."));
        }
        let session = Arc::new(FakeRuntimeSession {
            process_id: ProcessId::from_string(format!("process-of-{}", request.session_id)),
            start,
            events: Some(events),
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        lock(&self.sessions).push(Arc::clone(&session));
        Ok(Box::new(FakeSessionHandle(session)))
    }
}

/// A fake session and its pretend process.
pub struct FakeRuntimeSession {
    process_id: ProcessId,
    start: FakeStart,
    events: Option<Arc<dyn RuntimeEventSink>>,
    state: Mutex<FakeProcess>,
    changed: Condvar,
}

#[derive(Default)]
struct FakeProcess {
    exit: Option<ProcessExit>,
    inputs: Vec<String>,
    stops: usize,
}

impl FakeRuntimeSession {
    /// A ready session that reports to nobody.
    pub fn new(process_id: &str) -> Self {
        Self {
            process_id: ProcessId::from_string(process_id),
            start: FakeStart::Ready,
            events: None,
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    pub fn inputs(&self) -> Vec<String> {
        lock(&self.state).inputs.clone()
    }

    pub fn stops(&self) -> usize {
        lock(&self.state).stops
    }

    pub fn is_running(&self) -> bool {
        lock(&self.state).exit.is_none()
    }

    /// The process ends without being asked to: `EXITED` for code 0,
    /// `CRASHED` otherwise.
    pub fn exit_by_itself(&self, code: i32) {
        let state = if code == 0 {
            ProcessState::Exited
        } else {
            ProcessState::Crashed
        };
        self.end(state, code);
    }

    pub fn emit_output(&self, stream: OutputStream, text: &str) {
        self.report(RuntimeEvent::Output {
            stream,
            text: text.to_owned(),
        });
    }

    /// Ends the process once and reports the exit outside the lock, like the
    /// Process Manager does before `stop` returns.
    fn end(&self, state: ProcessState, code: i32) -> ProcessExit {
        let exit = {
            let mut process = lock(&self.state);
            if let Some(exit) = process.exit {
                return exit;
            }
            let exit = ProcessExit {
                state,
                exit_code: Some(code),
            };
            process.exit = Some(exit);
            exit
        };
        self.changed.notify_all();
        self.report(RuntimeEvent::Exited(exit));
        exit
    }

    fn report(&self, event: RuntimeEvent) {
        if let Some(events) = &self.events {
            events.on_event(event);
        }
    }
}

/// `Box<dyn RuntimeSession>` over a session the fake keeps a handle on.
struct FakeSessionHandle(Arc<FakeRuntimeSession>);

impl RuntimeSession for FakeSessionHandle {
    fn process_id(&self) -> &ProcessId {
        self.0.process_id()
    }

    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.0.wait_ready(timeout, correlation_id)
    }

    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.0.send(input, correlation_id)
    }

    fn stop(&self, correlation_id: &CorrelationId) -> Result<ProcessExit, CortexError> {
        self.0.stop(correlation_id)
    }
}

impl RuntimeSession for FakeRuntimeSession {
    fn process_id(&self) -> &ProcessId {
        &self.process_id
    }

    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let start_failed = |message: &str| {
            CortexError::new(
                "runtime.start_failed",
                ErrorCategory::Integration,
                message,
                correlation_id,
            )
        };
        match self.start {
            FakeStart::Ready | FakeStart::FailToLaunch => Ok(()),
            FakeStart::ExitDuringStartup => {
                self.end(ProcessState::Crashed, 1);
                Err(start_failed(
                    "The runtime exited during startup with code 1",
                ))
            }
            FakeStart::Hang => {
                let process = lock(&self.state);
                let (process, waited) = self
                    .changed
                    .wait_timeout_while(process, timeout, |process| process.exit.is_none())
                    .unwrap_or_else(PoisonError::into_inner);
                Err(start_failed(
                    if waited.timed_out() && process.exit.is_none() {
                        "The runtime did not become ready in time"
                    } else {
                        "The runtime exited before it was ready"
                    },
                ))
            }
        }
    }

    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        {
            let mut process = lock(&self.state);
            if process.exit.is_some() {
                return Err(CortexError::new(
                    "runtime.send_failed",
                    ErrorCategory::Integration,
                    "The runtime process has ended",
                    correlation_id,
                ));
            }
            process.inputs.push(input.to_owned());
        }
        self.emit_output(OutputStream::Stdout, &format!("echo: {input}"));
        Ok(())
    }

    fn stop(&self, _correlation_id: &CorrelationId) -> Result<ProcessExit, CortexError> {
        lock(&self.state).stops += 1;
        Ok(self.end(ProcessState::Exited, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_in_memory_agent_repository_reports_a_missing_agent_like_the_real_one() {
        let repository = InMemoryAgentRepository::new();
        let missing = AgentId::from_string("missing");
        let correlation_id = CorrelationId::generate(&SequentialIds::new("corr"));

        let error = repository.remove(&missing, &correlation_id).unwrap_err();

        let expected = Agent::not_found_error(&missing, &correlation_id);
        assert_eq!(error.code(), expected.code());
        assert_eq!(error.message(), expected.message());
        assert_eq!(error.remediation(), expected.remediation());
    }
}
