//! A `CortexApi` over the Domain fakes. The test keeps handles to the fakes
//! and to the shared `AgentManager`, so it can inspect what the use cases did
//! and drive an Agent into states the use cases cannot reach yet.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::agent::{Agent, InteractionMode};
use cortex_domain::agent_manager::AgentManager;
use cortex_domain::behavior::BehaviorCatalog;
use cortex_domain::hook::HookCatalog;
use cortex_domain::ids::CorrelationId;
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::permission::BasicPermissions;
use cortex_domain::ports::{LogPort, LogRecord, SecretPort};
use cortex_domain::resource::ProcessSlots;
use cortex_domain::secret::Secret;
use cortex_domain::session::SessionRegistry;
use cortex_domain::testing::{
    FakeClock, FakeCommands, FakeFilesystem, FakeProcessPort, FakeRuntime, FakeRuntimeRegistry,
    FakeSkillSource, InMemoryAgentRepository, InMemoryOAuthStore, InMemoryObjectiveRepository,
    InMemoryProjectRepository, InMemorySetupRecord, InMemorySkillApprovals, RecordingEventBus,
    SequentialIds,
};

use serde_json::Value;

use crate::{
    ApiDependencies, CortexApi, CreateAgentRequest, McpAccess, OrchestrationConfig, Project,
};

/// The structured-only runtime registered in the fixture.
pub(crate) const RUNTIME: &str = "test-runtime";
/// A second runtime, which supports the interactive terminal.
pub(crate) const TERMINAL_RUNTIME: &str = "terminal-runtime";
/// A third runtime, which reports turn ends and can interrupt them.
pub(crate) const TURN_RUNTIME: &str = "turn-runtime";
/// A fourth one, like the third but with one process per turn.
pub(crate) const PER_TURN_RUNTIME: &str = "per-turn-runtime";
/// `max_active_processes` of a fixture that does not say otherwise.
pub(crate) const PROCESS_LIMIT: usize = 6;
/// `max_parallel_tasks` of every fixture.
pub(crate) const PARALLEL_TASKS: usize = 2;
/// The MCP endpoint and user token of a fixture built `with_mcp`.
pub(crate) const MCP_ENDPOINT: &str = "http://127.0.0.1:47999/mcp";
pub(crate) const USER_TOKEN: &str = "user-token";
/// The public URL of a fixture built `with_public_mcp`.
pub(crate) const PUBLIC_URL: &str = "https://cortex.example.dev";

/// How the MCP server of a fixture is set up.
#[derive(Clone, Copy)]
enum Mcp {
    Off,
    Local,
    Public,
}

/// `secret-1`, `secret-2`, ... in order.
#[derive(Default)]
pub(crate) struct SequentialSecrets(AtomicUsize);

impl SecretPort for SequentialSecrets {
    fn new_secret(&self) -> Secret {
        Secret::new(format!(
            "secret-{}",
            self.0.fetch_add(1, Ordering::SeqCst) + 1
        ))
    }
}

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
    pub(crate) api: Arc<CortexApi>,
    pub(crate) log: Arc<RecordingLog>,
    pub(crate) bus: Arc<RecordingEventBus>,
    pub(crate) projects: Arc<InMemoryProjectRepository>,
    pub(crate) agents: Arc<AgentManager>,
    pub(crate) runtimes: Arc<FakeRuntimeRegistry>,
    pub(crate) processes: Arc<FakeProcessPort>,
    pub(crate) slots: Arc<ProcessSlots>,
    pub(crate) clock: Arc<FakeClock>,
    pub(crate) oauth: Arc<InMemoryOAuthStore>,
    pub(crate) objectives: Arc<InMemoryObjectiveRepository>,
    pub(crate) sessions: Arc<SessionRegistry>,
    /// An existing directory whose path contains spaces.
    pub(crate) root: PathBuf,
    pub(crate) skill_source: Arc<FakeSkillSource>,
    pub(crate) commands: Arc<FakeCommands>,
    pub(crate) setup_record: Arc<InMemorySetupRecord>,
}

impl Fixture {
    /// A Core in `READY`, the only phase that accepts commands.
    pub(crate) fn new() -> Self {
        Self::with_directories(&[])
    }

    /// Like `new`, with `limit` process slots.
    pub(crate) fn with_limit(limit: usize) -> Self {
        Self::ready(&[], limit)
    }

    /// Like `new`; `directories` exist in addition to `root`.
    pub(crate) fn with_directories(directories: &[PathBuf]) -> Self {
        Self::ready(directories, PROCESS_LIMIT)
    }

    /// Like `new`, with the MCP server on: `MCP_ENDPOINT`, `USER_TOKEN`, and
    /// the Sessions get `secret-1`, `secret-2`, ... as credentials.
    pub(crate) fn with_mcp() -> Self {
        Self::ready_with(&[], PROCESS_LIMIT, Mcp::Local, Arc::default())
    }

    /// Like `with_mcp`, with `PUBLIC_URL` as the public URL.
    pub(crate) fn with_public_mcp() -> Self {
        Self::ready_with(&[], PROCESS_LIMIT, Mcp::Public, Arc::default())
    }

    /// Like `with_mcp`, over the OAuth records of an earlier fixture: the
    /// Core after a restart.
    pub(crate) fn restarted(oauth: Arc<InMemoryOAuthStore>) -> Self {
        Self::ready_with(&[], PROCESS_LIMIT, Mcp::Local, oauth)
    }

    fn ready(directories: &[PathBuf], limit: usize) -> Self {
        Self::ready_with(directories, limit, Mcp::Off, Arc::default())
    }

    fn ready_with(
        directories: &[PathBuf],
        limit: usize,
        mcp: Mcp,
        oauth: Arc<InMemoryOAuthStore>,
    ) -> Self {
        Self::ready_over(Self::build(directories, limit, mcp, oauth))
    }

    /// Like `new`, over `runtimes` instead of the standard ones.
    pub(crate) fn with_runtimes(runtimes: FakeRuntimeRegistry) -> Self {
        Self::ready_over(Self::build_over(
            &[],
            PROCESS_LIMIT,
            Mcp::Off,
            Arc::default(),
            runtimes,
            Policies::default(),
        ))
    }

    /// Like `new`, with the fields of `hooks.json` and `behaviors.json` (each
    /// `{"hooks": [...]}` / `{"behaviors": [...]}`) and `limit` process slots.
    pub(crate) fn with_policies(hooks: &Value, behaviors: &Value, limit: usize) -> Self {
        Self::ready_over(Self::build_over(
            &[],
            limit,
            Mcp::Off,
            Arc::default(),
            standard_runtimes(),
            Policies {
                hooks: HookCatalog::parse(hooks),
                behaviors: BehaviorCatalog::parse(behaviors),
            },
        ))
    }

    fn ready_over(fixture: Self) -> Self {
        let startup = CorrelationId::generate(&SequentialIds::new("startup"));
        fixture
            .api
            .advance_lifecycle(CorePhase::Ready, &startup)
            .unwrap();
        // The first rounds of the dispatcher and of the idle monitor take an
        // id: once they are over, the ids follow from what the test does.
        fixture.api.dispatcher.wait_quiet();
        fixture.api.idle_monitor.wait_quiet();
        // The tests count the events of the use cases, not `core.ready`.
        fixture.bus.clear();
        fixture
    }

    /// The fixture's Project, created on first use with a verification that
    /// passes (the fake process exits 0), so its Tasks complete on evidence
    /// (ADR 0020).
    pub(crate) fn project(&self) -> Project {
        if let Some(project) = self.api.list_projects().unwrap().into_iter().next() {
            return project;
        }
        let project = self.api.create_project("Cortex", &self.root).unwrap();
        self.api.verifications.set_spec(
            project.project_id().clone(),
            Some(cortex_domain::verification::VerificationSpec {
                command: vec!["check".to_owned(), "all".to_owned()],
                expected_exit_code: 0,
                timeout_secs: 60,
                env_allow: Vec::new(),
            }),
        );
        project
    }

    /// A new structured Agent of `runtime_id`, in the fixture's Project.
    pub(crate) fn agent_on(&self, runtime_id: &str) -> Agent {
        let project = self.project();
        self.api
            .create_agent(CreateAgentRequest {
                display_name: format!("Agent on {runtime_id}"),
                project_id: project.project_id().clone(),
                runtime_id: runtime_id.to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Structured,
            })
            .unwrap()
    }

    /// A Core still in `STARTING`, as `CortexApi::new` leaves it.
    pub(crate) fn starting() -> Self {
        Self::build(&[], PROCESS_LIMIT, Mcp::Off, Arc::default())
    }

    fn build(
        directories: &[PathBuf],
        limit: usize,
        mcp: Mcp,
        oauth: Arc<InMemoryOAuthStore>,
    ) -> Self {
        Self::build_over(
            directories,
            limit,
            mcp,
            oauth,
            standard_runtimes(),
            Policies::default(),
        )
    }

    fn build_over(
        directories: &[PathBuf],
        limit: usize,
        mcp: Mcp,
        oauth: Arc<InMemoryOAuthStore>,
        runtimes: FakeRuntimeRegistry,
        policies: Policies,
    ) -> Self {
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
        let slots = ProcessSlots::new(limit);
        let sessions = Arc::new(SessionRegistry::new(
            bus.clone(),
            clock.clone(),
            ids.clone(),
            slots.clone(),
        ));
        let runtimes = Arc::new(runtimes);
        let processes = Arc::new(FakeProcessPort::new());
        let objectives = Arc::new(InMemoryObjectiveRepository::new());
        let skill_source = Arc::new(FakeSkillSource::default());
        let commands = Arc::new(FakeCommands::default());
        let setup_record = Arc::new(InMemorySetupRecord::default());
        let api = CortexApi::new(ApiDependencies {
            log: log.clone(),
            ids,
            clock: clock.clone(),
            filesystem: Arc::new(FakeFilesystem::with_directories(
                std::iter::once(root.clone()).chain(directories.iter().cloned()),
            )),
            projects: projects.clone(),
            agents: agents.clone(),
            sessions: sessions.clone(),
            runtimes: runtimes.clone(),
            processes: processes.clone(),
            events: bus.clone(),
            secrets: Arc::new(SequentialSecrets::default()),
            permissions: Arc::new(BasicPermissions),
            mcp: match mcp {
                Mcp::Off => None,
                Mcp::Local | Mcp::Public => Some(McpAccess {
                    endpoint: MCP_ENDPOINT.to_owned(),
                    user_credential: Secret::new(USER_TOKEN),
                    public_url: matches!(mcp, Mcp::Public).then(|| PUBLIC_URL.to_owned()),
                }),
            },
            oauth: oauth.clone(),
            objectives: objectives.clone(),
            orchestration: OrchestrationConfig {
                max_parallel_tasks: PARALLEL_TASKS,
            },
            skill_source: skill_source.clone(),
            skill_approvals: Arc::new(InMemorySkillApprovals::default()),
            commands: commands.clone(),
            setup_record: setup_record.clone(),
            hooks: policies.hooks,
            behaviors: policies.behaviors,
            verification: std::collections::HashMap::new(),
            verification_commands: Arc::new(
                cortex_domain::testing::FakeVerificationCommands::default(),
            ),
        });
        Self {
            api,
            log,
            bus,
            projects,
            agents,
            runtimes,
            processes,
            slots,
            clock,
            oauth,
            objectives,
            sessions,
            root,
            skill_source,
            commands,
            setup_record,
        }
    }
}

/// The hooks and behaviors of a fixture; none unless it says otherwise.
#[derive(Default)]
struct Policies {
    hooks: HookCatalog,
    behaviors: BehaviorCatalog,
}

fn standard_runtimes() -> FakeRuntimeRegistry {
    FakeRuntimeRegistry::with([RUNTIME])
        .with_terminal(TERMINAL_RUNTIME)
        .with_runtime(FakeRuntime::with_turns(TURN_RUNTIME))
        .with_runtime(FakeRuntime::per_turn(PER_TURN_RUNTIME))
}
