//! A `CortexApi` over the Domain fakes. The test keeps handles to the fakes
//! and to the shared `AgentManager`, so it can inspect what the use cases did
//! and drive an Agent into states the use cases cannot reach yet.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::agent_manager::AgentManager;
use cortex_domain::ids::CorrelationId;
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::ports::{LogPort, LogRecord};
use cortex_domain::session::SessionRegistry;
use cortex_domain::testing::{
    FakeClock, FakeFilesystem, FakeRuntimeRegistry, InMemoryAgentRepository,
    InMemoryProjectRepository, RecordingEventBus, SequentialIds,
};

use crate::{ApiDependencies, CortexApi};

/// The only runtime registered in the fixture.
pub(crate) const RUNTIME: &str = "test-runtime";

#[derive(Default)]
pub(crate) struct RecordingLog(Mutex<Vec<LogRecord>>);

impl RecordingLog {
    pub(crate) fn records(&self) -> Vec<LogRecord> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// What the boundary logged for use cases that failed or were refused.
    pub(crate) fn failures(&self) -> Vec<LogRecord> {
        let mut records = self.records();
        records.retain(|record| record.event == "api.command_failed");
        records
    }
}

impl LogPort for RecordingLog {
    fn log(&self, record: LogRecord) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(record);
    }
}

pub(crate) struct Fixture {
    pub(crate) api: CortexApi,
    pub(crate) log: Arc<RecordingLog>,
    pub(crate) bus: Arc<RecordingEventBus>,
    pub(crate) projects: Arc<InMemoryProjectRepository>,
    pub(crate) agents: Arc<AgentManager>,
    pub(crate) runtimes: Arc<FakeRuntimeRegistry>,
    /// An existing directory whose path contains spaces.
    pub(crate) root: PathBuf,
}

impl Fixture {
    /// A Core in `READY`, the only phase that accepts commands.
    pub(crate) fn new() -> Self {
        Self::with_directories(&[])
    }

    /// Like `new`; `directories` exist in addition to `root`.
    pub(crate) fn with_directories(directories: &[PathBuf]) -> Self {
        let fixture = Self::starting_with(directories);
        let startup = CorrelationId::generate(&SequentialIds::new("startup"));
        fixture
            .api
            .advance_lifecycle(CorePhase::Ready, &startup)
            .unwrap();
        fixture
    }

    /// A Core still in `STARTING`, as `CortexApi::new` leaves it.
    pub(crate) fn starting() -> Self {
        Self::starting_with(&[])
    }

    fn starting_with(directories: &[PathBuf]) -> Self {
        let root = std::env::temp_dir()
            .join("Cortex Fixture")
            .join("my project");
        let log = Arc::new(RecordingLog::default());
        let bus = Arc::new(RecordingEventBus::new());
        let projects = Arc::new(InMemoryProjectRepository::new());
        let clock = Arc::new(FakeClock::new(1_000));
        let ids = Arc::new(SequentialIds::new("id"));
        let agents = Arc::new(AgentManager::new(
            Arc::new(InMemoryAgentRepository::new()),
            bus.clone(),
            clock.clone(),
            ids.clone(),
        ));
        let sessions = Arc::new(SessionRegistry::new(
            bus.clone(),
            clock.clone(),
            ids.clone(),
        ));
        let runtimes = Arc::new(FakeRuntimeRegistry::with([RUNTIME]));
        let api = CortexApi::new(ApiDependencies {
            log: log.clone(),
            ids,
            clock,
            filesystem: Arc::new(FakeFilesystem::with_directories(
                std::iter::once(root.clone()).chain(directories.iter().cloned()),
            )),
            projects: projects.clone(),
            agents: agents.clone(),
            sessions,
            runtimes: runtimes.clone(),
            events: bus.clone(),
        });
        Self {
            api,
            log,
            bus,
            projects,
            agents,
            runtimes,
            root,
        }
    }
}
