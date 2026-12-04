//! A `CortexApi` over the Domain fakes. The test keeps handles to the fakes
//! and to the shared `AgentManager`, so it can inspect what the use cases did
//! and drive an Agent into states the use cases cannot reach yet.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use cortex_domain::accounts::{
    AccountBook, AccountDriver, AccountProbe, AccountRepository, AuthState, QuotaFailure,
    QuotaFailureKind,
};
use cortex_domain::agent::{Agent, InteractionMode};
use cortex_domain::agent_manager::AgentManager;
use cortex_domain::behavior::BehaviorCatalog;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::hook::HookCatalog;
use cortex_domain::ids::{AgentId, CorrelationId, ProcessId};
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::permission::BasicPermissions;
use cortex_domain::ports::{
    LogPort, LogRecord, ModelRouterPort, NoRouter, PlannerOrigin, PlannerPort, PreparedCommand,
    ProcessHandle, ProcessObserver, ProcessPort, SecretPort, TranscriptStore, UserToken,
    UserTokenStore, VerificationCommandPort,
};
use cortex_domain::process::{
    OrphanReconciliation, OutputStream, ProcessExit, ProcessSnapshot, ProcessSpec,
};
use cortex_domain::resource::ProcessSlots;
use cortex_domain::scheduler::ParallelLimits;
use cortex_domain::secret::Secret;
use cortex_domain::session::SessionRegistry;
use cortex_domain::terminal::TerminalSize;
use cortex_domain::testing::{
    FakeClock, FakeCollaborationAssets, FakeCommands, FakeFilesystem, FakeLocalRepository,
    FakeProcessPort, FakeProjectScanner, FakeRouter, FakeRuntime, FakeRuntimeRegistry,
    FakeSkillSource, FakeSnapshots, FakeVerificationCommands, FakeWorkspaces, FixedJitter,
    InMemoryAgentRepository, InMemoryCollaborationRepository, InMemoryConversationRepository,
    InMemoryGitHubLinks, InMemoryMessageRepository, InMemoryOAuthStore,
    InMemoryObjectiveRepository, InMemoryProjectContext, InMemoryProjectRepository,
    InMemoryProposalRepository, InMemorySettings, InMemorySetupRecord, InMemorySkillApprovals,
    RecordingEventBus, ScriptedSealer, SequentialIds,
};
use cortex_domain::time::Timestamp;
use cortex_domain::usage::UsageReading;
use cortex_domain::verification::VerificationSpec;

use serde_json::Value;

use crate::{
    ApiDependencies, CortexApi, CreateAgentRequest, McpAccess, OrchestrationConfig, Project,
    UsageMonitor,
};

/// The structured-only runtime registered in the fixture.
pub(crate) const RUNTIME: &str = "test-runtime";
/// A second runtime, which supports the interactive terminal.
pub(crate) const TERMINAL_RUNTIME: &str = "terminal-runtime";
/// A third runtime, which reports turn ends and can interrupt them.
pub(crate) const TURN_RUNTIME: &str = "turn-runtime";
/// A fourth one, like the third but with one process per turn.
pub(crate) const PER_TURN_RUNTIME: &str = "per-turn-runtime";
/// A fifth one, which can host an Orchestrator (ADR 0035); only the fixtures
/// of [`Fixture::orchestrating`] register it, so the others list the runtimes
/// they always did.
pub(crate) const ORCHESTRATOR_RUNTIME: &str = "orchestrator-runtime";
/// `max_active_processes` of a fixture that does not say otherwise.
pub(crate) const PROCESS_LIMIT: usize = 6;
/// `max_parallel_tasks` of a fixture that does not say otherwise.
pub(crate) const PARALLEL_TASKS: usize = 2;
const DEFAULT_LIMITS: ParallelLimits = ParallelLimits::tasks(PARALLEL_TASKS);
/// The MCP endpoint and user token of a fixture built `with_mcp`.
pub(crate) const MCP_ENDPOINT: &str = "http://127.0.0.1:47999/mcp";
pub(crate) const USER_TOKEN: &str = "user-token";
/// The public URL of a fixture built `with_public_mcp`.
pub(crate) const PUBLIC_URL: &str = "https://cortex.example.dev";

/// The runtime whose accounts the fixture can manage; with none added it
/// runs as before.
pub(crate) const ACCOUNT_RUNTIME: &str = TURN_RUNTIME;

/// The accounts record, in memory.
#[derive(Default)]
pub(crate) struct FakeAccountBook(Mutex<AccountBook>);

impl AccountRepository for FakeAccountBook {
    fn load(&self, _correlation_id: &CorrelationId) -> Result<AccountBook, CortexError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn save(&self, book: &AccountBook, _correlation_id: &CorrelationId) -> Result<(), CortexError> {
        *self.0.lock().unwrap() = book.clone();
        Ok(())
    }
}

/// What the fake provider says of one account.
#[derive(Clone)]
pub(crate) struct SimulatedAccount {
    pub(crate) auth: AuthState,
    pub(crate) fingerprint: String,
    pub(crate) quota: Result<UsageReading, QuotaFailure>,
}

impl Default for SimulatedAccount {
    fn default() -> Self {
        Self {
            auth: AuthState::SignedIn,
            fingerprint: "first".to_owned(),
            quota: Err(QuotaFailure::new(QuotaFailureKind::Unavailable, "not told")),
        }
    }
}

/// A CLI's accounts without files, network or windows. An account is known by
/// the name of its home folder, the default login as `default`.
pub(crate) struct FakeAccountDriver {
    runtime_id: String,
    accounts: Mutex<HashMap<String, SimulatedAccount>>,
    /// `(account, may_refresh)` of every quota read.
    pub(crate) reads: Mutex<Vec<(String, bool)>>,
    pub(crate) logins: Mutex<Vec<String>>,
    pub(crate) removed: Mutex<Vec<String>>,
}

fn account_key(home: Option<&Path>) -> String {
    home.and_then(Path::file_name).map_or_else(
        || "default".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl FakeAccountDriver {
    pub(crate) fn new(runtime_id: &str) -> Self {
        Self {
            runtime_id: runtime_id.to_owned(),
            accounts: Mutex::default(),
            reads: Mutex::default(),
            logins: Mutex::default(),
            removed: Mutex::default(),
        }
    }

    /// Changes what the provider says of `account` (`default` or an account id).
    pub(crate) fn tell(&self, account: &str, change: impl FnOnce(&mut SimulatedAccount)) {
        change(
            self.accounts
                .lock()
                .unwrap()
                .entry(account.to_owned())
                .or_default(),
        );
    }

    fn of(&self, home: Option<&Path>) -> SimulatedAccount {
        self.accounts
            .lock()
            .unwrap()
            .get(&account_key(home))
            .cloned()
            .unwrap_or_default()
    }
}

impl AccountDriver for FakeAccountDriver {
    fn runtime_id(&self) -> &str {
        &self.runtime_id
    }

    fn prepare_home(&self, _home: &Path, _cid: &CorrelationId) -> Result<(), CortexError> {
        Ok(())
    }

    fn launch_environment(&self, home: &Path) -> Vec<(String, String)> {
        vec![("ACCOUNT_HOME".to_owned(), account_key(Some(home)))]
    }

    fn probe(&self, home: Option<&Path>, _now: Timestamp, _cid: &CorrelationId) -> AccountProbe {
        let account = self.of(home);
        AccountProbe {
            fingerprint: Some(account.fingerprint),
            email: Some(format!("{}@example.com", account_key(home))),
            ..AccountProbe::of(account.auth)
        }
    }

    fn quota(
        &self,
        home: Option<&Path>,
        may_refresh: bool,
        _now: Timestamp,
        _cid: &CorrelationId,
    ) -> Result<UsageReading, QuotaFailure> {
        self.reads
            .lock()
            .unwrap()
            .push((account_key(home), may_refresh));
        self.of(home).quota
    }

    fn login(&self, home: &Path, _cid: &CorrelationId) -> Result<(), CortexError> {
        self.logins.lock().unwrap().push(account_key(Some(home)));
        Ok(())
    }

    fn remove_home(&self, home: &Path, _cid: &CorrelationId) -> Result<(), CortexError> {
        self.removed.lock().unwrap().push(account_key(Some(home)));
        Ok(())
    }
}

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

/// What the user token store was asked to keep, in order (SEC-002).
#[derive(Default)]
pub(crate) struct RecordingTokenStore(Mutex<Vec<UserToken>>);

impl RecordingTokenStore {
    pub(crate) fn saved(&self) -> Vec<UserToken> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl UserTokenStore for RecordingTokenStore {
    fn save(&self, token: &UserToken, _correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(token.clone());
        Ok(())
    }
}

/// Console transcripts in memory, by Agent (QA-002).
#[derive(Default)]
pub(crate) struct MemoryTranscripts(Mutex<HashMap<AgentId, Vec<(OutputStream, String)>>>);

impl MemoryTranscripts {
    pub(crate) fn put(&self, agent_id: &AgentId, lines: Vec<(OutputStream, String)>) {
        self.lock().insert(agent_id.clone(), lines);
    }

    pub(crate) fn kept(&self, agent_id: &AgentId) -> Option<Vec<(OutputStream, String)>> {
        self.lock().get(agent_id).cloned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<AgentId, Vec<(OutputStream, String)>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl TranscriptStore for MemoryTranscripts {
    fn append(&self, agent_id: &AgentId, stream: OutputStream, text: &str) {
        self.lock()
            .entry(agent_id.clone())
            .or_default()
            .push((stream, text.to_owned()));
    }

    fn load(&self, agent_id: &AgentId) -> Vec<(OutputStream, String)> {
        self.kept(agent_id).unwrap_or_default()
    }

    fn remove(&self, agent_id: &AgentId) {
        self.lock().remove(agent_id);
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

/// The faults the fixture's Process Manager can be told to have, and what it
/// saw. It wraps the fake one, which cannot refuse a spawn nor fail a `stop`.
#[derive(Default)]
pub(crate) struct ProcessFaults {
    refuse_spawn: AtomicBool,
    fail_stop: AtomicBool,
    stops: AtomicUsize,
}

impl ProcessFaults {
    /// While `true`, `spawn` fails and launches nothing.
    pub(crate) fn refuse_spawn(&self, refuse: bool) {
        self.refuse_spawn.store(refuse, Ordering::SeqCst);
    }

    /// While `true`, `stop` fails and leaves the process running until its
    /// handle is dropped.
    pub(crate) fn fail_stop(&self, fail: bool) {
        self.fail_stop.store(fail, Ordering::SeqCst);
    }

    /// How many times `stop` was called on a launched process.
    pub(crate) fn stops(&self) -> usize {
        self.stops.load(Ordering::SeqCst)
    }
}

struct FaultyProcessPort {
    inner: Arc<FakeProcessPort>,
    faults: Arc<ProcessFaults>,
}

impl ProcessPort for FaultyProcessPort {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        if self.faults.refuse_spawn.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "process.spawn_failed",
                ErrorCategory::Integration,
                "Injected spawn failure",
                correlation_id,
            ));
        }
        let inner = self.inner.spawn(spec, observer, correlation_id)?;
        Ok(Box::new(FaultyHandle {
            inner,
            faults: Arc::clone(&self.faults),
        }))
    }

    fn processes(&self) -> Vec<ProcessSnapshot> {
        self.inner.processes()
    }

    fn reconcile_orphans(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<OrphanReconciliation, CortexError> {
        self.inner.reconcile_orphans(correlation_id)
    }
}

struct FaultyHandle {
    inner: Box<dyn ProcessHandle>,
    faults: Arc<ProcessFaults>,
}

impl ProcessHandle for FaultyHandle {
    fn process_id(&self) -> &ProcessId {
        self.inner.process_id()
    }

    fn write_stdin(&self, data: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.inner.write_stdin(data, correlation_id)
    }

    fn close_stdin(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.inner.close_stdin(correlation_id)
    }

    fn resize_terminal(
        &self,
        size: TerminalSize,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.inner.resize_terminal(size, correlation_id)
    }

    fn stop(
        &self,
        grace: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<ProcessExit, CortexError> {
        self.faults.stops.fetch_add(1, Ordering::SeqCst);
        if self.faults.fail_stop.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "process.kill_failed",
                ErrorCategory::Integration,
                "Injected stop failure",
                correlation_id,
            ));
        }
        self.inner.stop(grace, correlation_id)
    }
}

/// The fixture's planner: it answers what the test set, or fails with the
/// code the test set (`planner.unavailable` until then), and records what
/// it was asked.
#[derive(Default)]
pub(crate) struct FakePlanner {
    outcome: Mutex<Option<Result<String, &'static str>>>,
    goals: Mutex<Vec<String>>,
    contexts: Mutex<Vec<String>>,
    stopped: AtomicBool,
}

impl FakePlanner {
    pub(crate) fn answer(&self, outcome: Result<&str, &'static str>) {
        *self.outcome.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(outcome.map(str::to_owned));
    }

    /// The goals `propose` got, oldest first.
    pub(crate) fn goals(&self) -> Vec<String> {
        self.goals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// The contexts `propose_in_context` got with each goal, oldest first.
    pub(crate) fn contexts(&self) -> Vec<String> {
        self.contexts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl PlannerPort for FakePlanner {
    fn propose_in_context(
        &self,
        goal: &str,
        context: &str,
        _project: &Project,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        self.goals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(goal.to_owned());
        self.contexts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(context.to_owned());
        let outcome = self
            .outcome
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or(Err("planner.unavailable"));
        outcome.map_err(|code| {
            CortexError::new(
                code,
                ErrorCategory::Integration,
                "The fake planner failed",
                correlation_id,
            )
        })
    }

    fn origin(&self) -> PlannerOrigin {
        PlannerOrigin {
            runtime: Some("fake-runtime".to_owned()),
            model: Some("fake-model".to_owned()),
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

/// The fixture's verification commands: the fake ones, which wait inside
/// `prepare` while the gate is closed. A Verifier held there has marked its
/// verification `RUNNING` and not yet checked for a cancellation.
#[derive(Default)]
pub(crate) struct VerificationGate {
    inner: FakeVerificationCommands,
    closed: Mutex<bool>,
    changed: Condvar,
    held: AtomicUsize,
}

/// A held `prepare` gives up after this, so a failed test leaves no thread
/// waiting for ever.
const GATE_PATIENCE: Duration = Duration::from_secs(10);

impl VerificationGate {
    pub(crate) fn close(&self) {
        *self.closed.lock().unwrap_or_else(PoisonError::into_inner) = true;
    }

    pub(crate) fn open(&self) {
        *self.closed.lock().unwrap_or_else(PoisonError::into_inner) = false;
        self.changed.notify_all();
    }

    /// How many `prepare` calls reached the closed gate so far.
    pub(crate) fn held(&self) -> usize {
        self.held.load(Ordering::SeqCst)
    }
}

impl VerificationCommandPort for VerificationGate {
    fn prepare(
        &self,
        spec: &VerificationSpec,
        working_dir: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<PreparedCommand, CortexError> {
        let closed = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
        if *closed {
            self.held.fetch_add(1, Ordering::SeqCst);
            drop(
                self.changed
                    .wait_timeout_while(closed, GATE_PATIENCE, |closed| *closed)
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }
        self.inner.prepare(spec, working_dir, correlation_id)
    }

    fn secret_values(&self) -> Vec<Secret> {
        self.inner.secret_values()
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
    /// Faults for the Core's view of `processes`, and the `stop`s it saw.
    pub(crate) process_faults: Arc<ProcessFaults>,
    pub(crate) verification_gate: Arc<VerificationGate>,
    pub(crate) planner: Arc<FakePlanner>,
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
    pub(crate) messages: Arc<InMemoryMessageRepository>,
    pub(crate) proposals: Arc<InMemoryProposalRepository>,
    /// What the approved Tasks seal and their dependents find (S10).
    pub(crate) sealer: Arc<ScriptedSealer>,
    /// The worktrees of isolated Tasks, without Git (S11).
    pub(crate) workspaces: Arc<FakeWorkspaces>,
    /// The jitter of every backoff: none until a test sets it (S12).
    pub(crate) jitter: Arc<FixedJitter>,
    /// Where the user token's changes went (SEC-002).
    pub(crate) token_store: Arc<RecordingTokenStore>,
    /// The console transcripts kept between runs (QA-002).
    pub(crate) transcripts: Arc<MemoryTranscripts>,
    /// Which projects collaborate and the delegations (WIT-22).
    pub(crate) collaboration: Arc<InMemoryCollaborationRepository>,
    /// The skill and the `cortex` command of collaboration, without a disk.
    pub(crate) collaboration_assets: Arc<FakeCollaborationAssets>,
    pub(crate) snapshots: Arc<FakeSnapshots>,
    /// What the scan of each project's folder finds, and what the user
    /// decided about its instruction files (session 04).
    pub(crate) project_scanner: Arc<FakeProjectScanner>,
    /// The files the Core wrote (the copies of approved instruction files).
    pub(crate) filesystem: Arc<FakeFilesystem>,
    pub(crate) project_context: Arc<InMemoryProjectContext>,
    /// The project folders' Git repositories and the GitHub links (session 06).
    pub(crate) local_repository: Arc<FakeLocalRepository>,
    pub(crate) github_links: Arc<InMemoryGitHubLinks>,
    /// The Usage Monitor, with no CLI to read: it only sums the turns.
    pub(crate) usage: Arc<UsageMonitor>,
    /// Graphify without a process (WIT-58).
    pub(crate) code_graph: Arc<cortex_domain::testing::FakeCodeGraph>,
    /// Ponytail and Obscura without files or processes (WIT-59).
    pub(crate) ponytail: Arc<FakePonytail>,
    pub(crate) browser: Arc<FakeBrowser>,
    /// The accounts, simulated (WIT-60).
    pub(crate) account_book: Arc<FakeAccountBook>,
    pub(crate) account_driver: Arc<FakeAccountDriver>,
}

/// The settings and the router of a fixture (S13.1): no router means
/// `NoRouter`.
pub(crate) struct Routing {
    pub(crate) settings: Arc<InMemorySettings>,
    pub(crate) router: Option<Arc<FakeRouter>>,
}

impl Default for Routing {
    fn default() -> Self {
        Self {
            settings: Arc::default(),
            router: Some(Arc::new(FakeRouter::answering("Sonnet"))),
        }
    }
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

    /// Like `new`, with `ORCHESTRATOR_RUNTIME` registered besides the standard
    /// runtimes and the MCP server on or off, as `mcp` says.
    pub(crate) fn orchestrating(mcp: bool) -> Self {
        Self::ready_over(Self::build_over(
            &[],
            PROCESS_LIMIT,
            if mcp { Mcp::Local } else { Mcp::Off },
            Arc::default(),
            standard_runtimes().with_runtime(FakeRuntime::orchestrating(ORCHESTRATOR_RUNTIME)),
            Policies::default(),
            DEFAULT_LIMITS,
            Routing::default(),
        ))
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
            DEFAULT_LIMITS,
            Routing::default(),
        ))
    }

    /// Like `with_runtimes`, with the MCP server on: collaboration needs it
    /// (WIT-22).
    pub(crate) fn with_mcp_runtimes(runtimes: FakeRuntimeRegistry) -> Self {
        Self::with_mcp_routing(runtimes, Routing::default())
    }

    /// Like `with_mcp_runtimes`, with these ceilings of running Tasks.
    pub(crate) fn with_mcp_limits(runtimes: FakeRuntimeRegistry, limits: ParallelLimits) -> Self {
        Self::ready_over(Self::build_over(
            &[],
            PROCESS_LIMIT,
            Mcp::Local,
            Arc::default(),
            runtimes,
            Policies::default(),
            limits,
            Routing::default(),
        ))
    }

    /// Like `with_mcp_runtimes`, with these settings and router.
    pub(crate) fn with_mcp_routing(runtimes: FakeRuntimeRegistry, routing: Routing) -> Self {
        Self::ready_over(Self::build_over(
            &[],
            PROCESS_LIMIT,
            Mcp::Local,
            Arc::default(),
            runtimes,
            Policies::default(),
            DEFAULT_LIMITS,
            routing,
        ))
    }

    /// Like `new`, over `runtimes`, with these settings and router (S13.1).
    pub(crate) fn with_routing(runtimes: FakeRuntimeRegistry, routing: Routing) -> Self {
        Self::ready_over(Self::build_over(
            &[],
            PROCESS_LIMIT,
            Mcp::Off,
            Arc::default(),
            runtimes,
            Policies::default(),
            DEFAULT_LIMITS,
            routing,
        ))
    }

    /// Like `new`, with these ceilings of running Tasks (ADR 0024).
    pub(crate) fn with_parallel_limits(limits: ParallelLimits) -> Self {
        Self::ready_over(Self::build_over(
            &[],
            PROCESS_LIMIT,
            Mcp::Off,
            Arc::default(),
            standard_runtimes(),
            Policies::default(),
            limits,
            Routing::default(),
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
                behavior_fields: Some(behaviors.clone()),
            },
            DEFAULT_LIMITS,
            Routing::default(),
        ))
    }

    fn ready_over(fixture: Self) -> Self {
        let startup = CorrelationId::generate(&SequentialIds::new("startup"));
        fixture
            .api
            .advance_lifecycle(CorePhase::Ready, &startup)
            .unwrap();
        // The first rounds of the dispatcher, of the idle monitor and of the
        // Supervisor take an id: once they are over, the ids follow from what
        // the test does.
        fixture.api.dispatcher.wait_quiet();
        fixture.api.idle_monitor.wait_quiet();
        fixture.api.supervisor.wait_quiet();
        fixture.api.collaborators.wait_quiet();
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
                role: Default::default(),
            })
            .unwrap()
    }

    /// A new structured Orchestrator in the fixture's Project, created as the
    /// user does.
    pub(crate) fn orchestrator(&self) -> Agent {
        let project = self.project();
        self.api
            .create_agent(CreateAgentRequest {
                display_name: "Orchestrator".to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: ORCHESTRATOR_RUNTIME.to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Structured,
                role: cortex_domain::agent::AgentRole::Orchestrator,
            })
            .unwrap()
    }

    /// Starts `agent` and authenticates the credential its runtime was given,
    /// as the MCP server does with each request: the context of that Agent,
    /// with the role the Core reads for it. The fixture needs the MCP server.
    pub(crate) fn caller_of(&self, agent: &Agent) -> crate::CallContext {
        let started = self.api.start_agent(agent.agent_id()).unwrap();
        assert_eq!(started.state(), cortex_domain::lifecycle::AgentState::Ready);
        let token = self
            .runtimes
            .fake(agent.runtime_id().as_str())
            .environments()
            .into_iter()
            .last()
            .and_then(|environment| {
                environment
                    .into_iter()
                    .find(|(name, _)| name == crate::credentials::MCP_TOKEN_ENV)
            })
            .map(|(_, value)| value)
            .expect("the runtime got a session credential");
        self.api
            .authenticate(crate::Origin::Mcp, Some(&token))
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
            DEFAULT_LIMITS,
            Routing::default(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_over(
        directories: &[PathBuf],
        limit: usize,
        mcp: Mcp,
        oauth: Arc<InMemoryOAuthStore>,
        runtimes: FakeRuntimeRegistry,
        policies: Policies,
        limits: ParallelLimits,
        routing: Routing,
    ) -> Self {
        let root = std::env::temp_dir()
            .join("Cortex Fixture")
            .join("my project");
        let log = Arc::new(RecordingLog::default());
        let bus = Arc::new(RecordingEventBus::new());
        let projects = Arc::new(InMemoryProjectRepository::new());
        let clock = Arc::new(FakeClock::new(1_000));
        let policy_storage = Arc::new(cortex_domain::testing::InMemoryStorage::default());
        if let Some(fields) = &policies.behavior_fields {
            cortex_domain::ports::StoragePort::write_record(
                policy_storage.as_ref(),
                "behaviors",
                cortex_domain::behavior::SCHEMA_VERSION,
                fields,
                &CorrelationId::generate(&SequentialIds::new("policies")),
            )
            .expect("an in-memory record is always written");
        }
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
        let process_faults = Arc::new(ProcessFaults::default());
        let verification_gate = Arc::new(VerificationGate::default());
        let planner = Arc::new(FakePlanner::default());
        let objectives = Arc::new(InMemoryObjectiveRepository::new());
        let skill_source = Arc::new(FakeSkillSource::default());
        let commands = Arc::new(FakeCommands::default());
        let setup_record = Arc::new(InMemorySetupRecord::default());
        let messages = Arc::new(InMemoryMessageRepository::default());
        let proposals = Arc::new(InMemoryProposalRepository::default());
        let sealer = Arc::new(ScriptedSealer::new());
        let workspaces = Arc::new(FakeWorkspaces::new(
            std::env::temp_dir()
                .join("Cortex Fixture")
                .join("worktrees"),
        ));
        let jitter = Arc::new(FixedJitter::new(0));
        let token_store = Arc::new(RecordingTokenStore::default());
        let transcripts = Arc::new(MemoryTranscripts::default());
        let collaboration = Arc::new(InMemoryCollaborationRepository::default());
        let collaboration_assets = Arc::new(FakeCollaborationAssets::default());
        let snapshots = Arc::new(FakeSnapshots::default());
        let filesystem = Arc::new(FakeFilesystem::with_directories(
            std::iter::once(root.clone()).chain(directories.iter().cloned()),
        ));
        let project_scanner = Arc::new(FakeProjectScanner::default());
        let project_context = Arc::new(InMemoryProjectContext::default());
        let local_repository = Arc::new(FakeLocalRepository::default());
        let github_links = Arc::new(InMemoryGitHubLinks::default());
        let usage = UsageMonitor::new(Vec::new(), clock.clone(), ids.clone(), log.clone());
        let code_graph = Arc::new(cortex_domain::testing::FakeCodeGraph::default());
        let ponytail = Arc::new(FakePonytail::default());
        let browser = Arc::new(FakeBrowser::default());
        let account_book = Arc::new(FakeAccountBook::default());
        let account_driver = Arc::new(FakeAccountDriver::new(ACCOUNT_RUNTIME));
        let api = CortexApi::new(ApiDependencies {
            log: log.clone(),
            ids,
            clock: clock.clone(),
            filesystem: filesystem.clone(),
            projects: projects.clone(),
            agents: agents.clone(),
            sessions: sessions.clone(),
            runtimes: runtimes.clone(),
            processes: Arc::new(FaultyProcessPort {
                inner: processes.clone(),
                faults: process_faults.clone(),
            }),
            events: bus.clone(),
            secrets: Arc::new(SequentialSecrets::default()),
            permissions: Arc::new(BasicPermissions),
            mcp: match mcp {
                Mcp::Off => None,
                // On, as a user who turned it on in the MCP screen.
                Mcp::Local | Mcp::Public => Some(McpAccess::new(
                    MCP_ENDPOINT.to_owned(),
                    UserToken {
                        token: Secret::new(USER_TOKEN),
                        enabled: true,
                    },
                    token_store.clone(),
                    matches!(mcp, Mcp::Public).then(|| PUBLIC_URL.to_owned()),
                )),
            },
            oauth: oauth.clone(),
            objectives: objectives.clone(),
            conversations: Arc::new(InMemoryConversationRepository::new()),
            orchestration: OrchestrationConfig { limits },
            skill_source: skill_source.clone(),
            skill_approvals: Arc::new(InMemorySkillApprovals::default()),
            commands: commands.clone(),
            setup_record: setup_record.clone(),
            hooks: policies.hooks,
            behaviors: policies.behaviors,
            policy_storage,
            verification: std::collections::HashMap::new(),
            verification_commands: verification_gate.clone(),
            planner: planner.clone(),
            messages: messages.clone(),
            proposals: proposals.clone(),
            sealer: sealer.clone(),
            workspaces: workspaces.clone(),
            jitter: jitter.clone(),
            settings: routing.settings,
            router: match routing.router {
                Some(router) => router,
                None => Arc::new(NoRouter) as Arc<dyn ModelRouterPort>,
            },
            transcripts: transcripts.clone(),
            collaboration: collaboration.clone(),
            collaboration_assets: collaboration_assets.clone(),
            snapshots: snapshots.clone(),
            project_scanner: project_scanner.clone(),
            project_context: project_context.clone(),
            local_repository: local_repository.clone(),
            github_links: github_links.clone(),
            usage: usage.clone(),
            code_graph: code_graph.clone(),
            ponytail: ponytail.clone(),
            browser: browser.clone(),
            accounts: crate::AccountsDeps {
                repository: account_book.clone(),
                drivers: vec![account_driver.clone()],
                root: PathBuf::from("accounts"),
                tick: None,
            },
        });
        Self {
            api,
            log,
            bus,
            projects,
            agents,
            runtimes,
            processes,
            process_faults,
            verification_gate,
            planner,
            slots,
            clock,
            oauth,
            objectives,
            sessions,
            root,
            skill_source,
            commands,
            setup_record,
            messages,
            proposals,
            sealer,
            workspaces,
            jitter,
            token_store,
            transcripts,
            collaboration,
            collaboration_assets,
            snapshots,
            project_scanner,
            project_context,
            local_repository,
            github_links,
            filesystem,
            usage,
            code_graph,
            ponytail,
            browser,
            account_book,
            account_driver,
        }
    }
}

/// The hooks and behaviors of a fixture; none unless it says otherwise.
#[derive(Default)]
struct Policies {
    hooks: HookCatalog,
    behaviors: BehaviorCatalog,
    /// What `behaviors.json` holds, for the screen that edits it.
    behavior_fields: Option<Value>,
}

fn standard_runtimes() -> FakeRuntimeRegistry {
    FakeRuntimeRegistry::with([RUNTIME])
        .with_terminal(TERMINAL_RUNTIME)
        .with_runtime(FakeRuntime::with_turns(TURN_RUNTIME))
        .with_runtime(FakeRuntime::per_turn(PER_TURN_RUNTIME))
}

/// Ponytail's state as a test sets it, and the install commands it names
/// per runtime (none unless set).
#[derive(Default)]
pub(crate) struct FakePonytail {
    pub(crate) report: Mutex<Option<cortex_domain::ponytail::PonytailReport>>,
    pub(crate) commands: Mutex<HashMap<String, Vec<cortex_domain::setup::CommandSpec>>>,
}

impl cortex_domain::ponytail::PonytailPort for FakePonytail {
    fn report(&self) -> cortex_domain::ponytail::PonytailReport {
        self.report.lock().unwrap().clone().unwrap_or_else(|| cortex_domain::ponytail::PonytailReport {
            integrations: Vec::new(),
            active_mode: None,
            default_mode: "full".to_owned(),
            ledger: Default::default(),
        })
    }

    fn install_commands(&self, runtime_id: &str, executable: &Path) -> Vec<cortex_domain::setup::CommandSpec> {
        let mut commands = self.commands.lock().unwrap().get(runtime_id).cloned().unwrap_or_default();
        for command in &mut commands {
            command.executable = executable.to_path_buf();
        }
        commands
    }
}

/// Obscura without a process: sessions live in memory, a call answers
/// `<action> <arguments>`, and a fetch answers `# <url>`.
#[derive(Default)]
pub(crate) struct FakeBrowser {
    pub(crate) installed: AtomicBool,
    pub(crate) sessions: Mutex<Vec<cortex_domain::browser::BrowserSession>>,
    pub(crate) calls: Mutex<Vec<(String, String, serde_json::Value)>>,
    pub(crate) closed_all: AtomicBool,
    opened: AtomicUsize,
}

impl cortex_domain::browser::BrowserPort for FakeBrowser {
    fn installation(&self) -> cortex_domain::browser::BrowserInstall {
        let installed = self.installed.load(Ordering::SeqCst);
        cortex_domain::browser::BrowserInstall {
            installed,
            version: cortex_domain::browser::OBSCURA_VERSION,
            sha256: cortex_domain::browser::OBSCURA_ARCHIVE_SHA256,
            dir: PathBuf::from("tools/obscura/0.2.8"),
            executable: installed.then(|| PathBuf::from("tools/obscura/0.2.8/obscura.exe")),
        }
    }

    fn install(&self, progress: &dyn Fn(u64, u64), cancel: &AtomicBool, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if cancel.load(Ordering::SeqCst) {
            return Err(CortexError::new("browser.install_cancelled", ErrorCategory::User, "cancelled", correlation_id));
        }
        progress(10, 10);
        self.installed.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn open(&self, owner: cortex_domain::process::ProcessOwner, correlation_id: &CorrelationId) -> Result<cortex_domain::browser::BrowserSession, CortexError> {
        if !self.installed.load(Ordering::SeqCst) {
            return Err(CortexError::new("browser.not_installed", ErrorCategory::User, "not installed", correlation_id));
        }
        let number = self.opened.fetch_add(1, Ordering::SeqCst) + 1;
        let session = cortex_domain::browser::BrowserSession {
            session_id: format!("browser-{number}"),
            agent_id: owner.agent_id.as_str().to_owned(),
            owner,
            pid: 100 + number as u32,
            started_at: cortex_domain::time::Timestamp::from_unix_millis(0),
            last_used_at: cortex_domain::time::Timestamp::from_unix_millis(0),
            url: None,
            calls: 0,
        };
        self.sessions.lock().unwrap().push(session.clone());
        Ok(session)
    }

    fn call(&self, session_id: &str, action: &str, arguments: serde_json::Value, _: &CorrelationId) -> Result<String, CortexError> {
        self.calls.lock().unwrap().push((session_id.to_owned(), action.to_owned(), arguments.clone()));
        Ok(format!("{action} {arguments}"))
    }

    fn close(&self, session_id: &str, _: &CorrelationId) {
        self.sessions.lock().unwrap().retain(|session| session.session_id != session_id);
    }

    fn sessions(&self) -> Vec<cortex_domain::browser::BrowserSession> {
        self.sessions.lock().unwrap().clone()
    }

    fn fetch(&self, url: &str, _: &CorrelationId) -> Result<String, CortexError> {
        Ok(format!("# {url}"))
    }

    fn close_all(&self, _: &CorrelationId) {
        self.closed_all.store(true, Ordering::SeqCst);
        self.sessions.lock().unwrap().clear();
    }
}
