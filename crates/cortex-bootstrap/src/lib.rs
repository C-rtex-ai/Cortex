//! Composition root of Cortex (Plan §6.6): the only place that knows every
//! layer. It builds the dependency graph and drives the Core lifecycle
//! `startup → ready → drain → stop`. Every surface (desktop app, future CLI)
//! starts the Core through [`start`] or [`start_with`]; there is no second
//! bootstrap path.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cortex_application::{
    ACCOUNT_TICK, AccountDriver, AccountsDeps, ApiDependencies, CortexApi, McpAccess,
    OrchestrationConfig,
};
use cortex_application::{GitHubDeps, GitHubService, IdentityDeps, IdentityService, UsageMonitor};
use cortex_domain::agent_manager::AgentManager;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::github::GitHubTokenStore;
use cortex_domain::identity::SessionStore;
use cortex_domain::ids::{CorrelationId, ProjectId, RuntimeId};
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::permission::BasicPermissions;
use cortex_domain::ports::{
    ClockPort, EventBusPort, FilesystemPort, IdPort, LogLevel, LogPort, LogRecord, ModelRouterPort,
    NoRouter, ProcessPort, RuntimeRegistryPort, VerificationCommandPort,
};
use cortex_domain::resource::ProcessSlots;
use cortex_domain::runtime::{AgentRuntime, RUNTIME_CONTRACT_VERSION};
use cortex_domain::scheduler::ParallelLimits;
use cortex_domain::session::SessionRegistry;
use cortex_domain::setup::{CommandPort, ExecutableLocator};
use cortex_domain::usage::UsageSource;
use cortex_infrastructure::accounts::{
    AccountMachine, ClaudeAccounts, CodexAccounts, ConsoleWindow, FileAccountRepository,
    HttpsAccounts,
};
use cortex_infrastructure::artifacts::FsOutputSealer;
use cortex_infrastructure::browser::SystemBrowser;
use cortex_infrastructure::clock::SystemClock;
use cortex_infrastructure::collaboration::CollaborationFiles;
use cortex_infrastructure::commands::SystemCommands;
use cortex_infrastructure::config::LoggingConfig;
use cortex_infrastructure::config::{self, CONFIG_RECORD, CortexConfig, McpConfig};
use cortex_infrastructure::dirs::{CortexDirs, DATA_DIR_ENV, DataDirSource};
use cortex_infrastructure::event_bus::InMemoryEventBus;
use cortex_infrastructure::filesystem::{LocalFilesystem, PartialWrites, remove_partial_writes};
use cortex_infrastructure::github_api::GitHubHttp;
use cortex_infrastructure::github_store::{FileGitHubTokenStore, MemoryGitHubTokenStore};
use cortex_infrastructure::identity_store::{FileSessionStore, MemorySessionStore};
use cortex_infrastructure::ids::UuidV7Ids;
use cortex_infrastructure::instance_lock::InstanceLock;
use cortex_infrastructure::jitter::SystemJitter;
use cortex_infrastructure::locator::SystemLocator;
use cortex_infrastructure::logger::FileLogger;
use cortex_infrastructure::loopback::LoopbackListener;
use cortex_infrastructure::oauth_store::FileOAuthStore;
pub use cortex_infrastructure::onboarding::{
    Change as OnboardingChange, OnboardingStore, OnboardingView,
};
use cortex_infrastructure::planner::{PLAN_TIMEOUT, RuntimePlanner};
use cortex_infrastructure::policies;
pub use cortex_infrastructure::preferences::{AppPreferences, PreferencesStore};
pub use cortex_infrastructure::beta_access::{
    BetaAccessStore, verify_with_service as verify_beta_access_token,
};
pub use cortex_infrastructure::speech;
use cortex_infrastructure::processes::{self, LocalProcesses};
use cortex_infrastructure::project_scan::FsProjectScanner;
use cortex_infrastructure::repositories::{
    self, FileAgentRepository, FileMessageRepository, FileObjectiveRepository, FileProjectContext,
    FileProjectRepository, FileProposalRepository, FileSettings, FileSetupRecord,
    FileSkillApprovals, ObjectivesMigration,
};
use cortex_infrastructure::router::KevRouter;
use cortex_infrastructure::runtimes::StaticRuntimeRegistry;
use cortex_infrastructure::secrets::{self, FileUserTokenStore, MCP_RECORD, RandomSecrets};
use cortex_infrastructure::skills::FileSkillSource;
use cortex_infrastructure::snapshots::FileSnapshots;
pub use cortex_infrastructure::startup::LaunchAtSignIn;
use cortex_infrastructure::storage::FileStorage;
use cortex_infrastructure::avatar::HttpAvatars;
use cortex_infrastructure::supabase_auth::SupabaseAuth;
use cortex_infrastructure::transcripts::FileTranscripts;
use cortex_infrastructure::usage::{
    AntigravityUsage, Attachment, ClaudeCodeUsage, CodexUsage, CursorUsage, PROBE_CANCELLED,
    ProbeOutcome, ProbeSessions, StatusLineProbe,
};
use cortex_infrastructure::verification::SystemVerificationCommands;
use cortex_infrastructure::workspaces;
pub use cortex_infrastructure::workspaces::WorkspaceHistory;
use cortex_infrastructure::worktrees::GitWorkspaces;
use cortex_mcp::{McpListener, McpServer};
use cortex_runtime_antigravity::AntigravityRuntime;
use cortex_runtime_claude_code::ClaudeCodeRuntime;
use cortex_runtime_codex::CodexRuntime;
use cortex_runtime_cursor::CursorRuntime;
use cortex_runtime_kilo::{KiloRuntime, KiloUsage};
use cortex_runtime_opencode::{OpenCodeRuntime, OpenCodeUsage};

const MODULE: &str = "bootstrap";
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How long the shutdown waits for the MCP threads to end. They only finish
/// writing into sockets that are already closed, so this is generous.
const MCP_JOIN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
pub struct BootOptions {
    /// Data directory to use instead of `CORTEX_DATA_DIR` or the default.
    pub data_dir: Option<PathBuf>,
}

/// What runtime adapters are built from.
pub struct RuntimeContext<'a> {
    pub processes: Arc<dyn ProcessPort>,
    pub config: &'a CortexConfig,
    /// Finds the CLIs in the `PATH` the user has now, not only the one Cortex
    /// started with (ADR 0015).
    pub locator: Arc<dyn ExecutableLocator>,
}

/// Starts the Core with the production runtimes: Claude Code (ADR 0003),
/// Codex and OpenCode (ADR 0009).
pub fn start(options: BootOptions) -> Result<RunningCore, CortexError> {
    boot(options, production_runtimes, user_home())
}

/// `start` without the user's home: the production runtimes, but no skills read
/// from `~/.claude/skills` and the like. For hosts that must not depend on the
/// machine they run on, such as the desktop's own tests.
pub fn start_isolated(options: BootOptions) -> Result<RunningCore, CortexError> {
    boot(options, production_runtimes, None)
}

/// The user's home folder, where other tools keep their skills (ADR 0043).
fn user_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

/// Moves the `config.json` of the data directory `options` names aside, as
/// `config.json.invalid` (over an older one), so the next start recreates it
/// with default values and the user keeps what they wrote (QA-010). Returns
/// where it went.
pub fn set_aside_config(options: &BootOptions) -> Result<PathBuf, CortexError> {
    let correlation_id = CorrelationId::generate(&UuidV7Ids);
    let dirs = CortexDirs::discover(options.data_dir.clone(), &correlation_id)?;
    let file = dirs.data_dir().join(format!("{CONFIG_RECORD}.json"));
    let aside = dirs
        .data_dir()
        .join(format!("{CONFIG_RECORD}.json.invalid"));
    fs::rename(&file, &aside).map_err(|error| {
        CortexError::new(
            "config.reset_failed",
            ErrorCategory::Integration,
            format!(
                "{} could not be renamed to {}",
                file.display(),
                aside.display()
            ),
            &correlation_id,
        )
        .with_remediation("Close any program that has the file open, or rename it yourself.")
        .with_cause(error)
    })?;
    Ok(aside)
}

/// Moves aside, as `<name>.json.corrupt` (over an older one), every record of
/// the data directory `options` names that is not a JSON object, so the next
/// start goes on without what it held and the user keeps the file (QA B-06).
/// `config.json` has its own reset ([`set_aside_config`]). Returns where they
/// went; finding none is an error, so the start would fail the same way.
pub fn set_aside_corrupt_records(options: &BootOptions) -> Result<Vec<PathBuf>, CortexError> {
    let correlation_id = CorrelationId::generate(&UuidV7Ids);
    let dirs = CortexDirs::discover(options.data_dir.clone(), &correlation_id)?;
    let failed = |path: &Path, error: std::io::Error| {
        CortexError::new(
            "storage.set_aside_failed",
            ErrorCategory::Integration,
            format!("{} could not be moved aside", path.display()),
            &correlation_id,
        )
        .with_remediation("Close any program that has the file open, or rename it yourself.")
        .with_cause(error)
    };
    let config = format!("{CONFIG_RECORD}.json");
    let mut moved = Vec::new();
    let entries = fs::read_dir(dirs.data_dir()).map_err(|error| failed(dirs.data_dir(), error))?;
    for path in entries.flatten().map(|entry| entry.path()) {
        let is_record = path.is_file()
            && path.extension().is_some_and(|extension| extension == "json")
            && path.file_name().is_some_and(|name| *name != *config);
        if !is_record {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if cortex_infrastructure::storage::is_json_object(&bytes) {
            continue;
        }
        let aside = path.with_extension("json.corrupt");
        fs::rename(&path, &aside).map_err(|error| failed(&path, error))?;
        moved.push(aside);
    }
    if moved.is_empty() {
        return Err(CortexError::new(
            "storage.nothing_to_set_aside",
            ErrorCategory::Internal,
            format!("No damaged record was found in {}", dirs.data_dir().display()),
            &correlation_id,
        )
        .with_remediation("Fix the record named in the error by hand, or restore it from a backup."));
    }
    Ok(moved)
}

/// The adapters production registers. A runtime that is not installed is
/// still registered: its health says so and an Agent's start fails, never the
/// Core (I-L5). Each takes `runtimes.<id>.executable` from the configuration.
pub fn production_runtimes(context: &RuntimeContext<'_>) -> Vec<Arc<dyn AgentRuntime>> {
    let executable = |runtime_id: &str| {
        context
            .config
            .runtime_executable(runtime_id)
            .map(Path::to_path_buf)
    };
    let processes = || Arc::clone(&context.processes);
    let locator = || Arc::clone(&context.locator);
    vec![
        Arc::new(
            ClaudeCodeRuntime::new(
                processes(),
                executable(cortex_runtime_claude_code::RUNTIME_ID),
            )
            .with_locator(locator()),
        ),
        Arc::new(
            CodexRuntime::new(processes(), executable(cortex_runtime_codex::RUNTIME_ID))
                .with_locator(locator()),
        ),
        Arc::new(
            OpenCodeRuntime::new(processes(), executable(cortex_runtime_opencode::RUNTIME_ID))
                .with_locator(locator()),
        ),
        Arc::new(
            KiloRuntime::new(processes(), executable(cortex_runtime_kilo::RUNTIME_ID))
                .with_locator(locator()),
        ),
        Arc::new(
            CursorRuntime::new(processes(), executable(cortex_runtime_cursor::RUNTIME_ID))
                .with_locator(locator()),
        ),
        Arc::new(
            AntigravityRuntime::new(
                processes(),
                executable(cortex_runtime_antigravity::RUNTIME_ID),
            )
            .with_locator(locator()),
        ),
    ]
}

/// Reports the configured verifications that cannot apply as they are (ADR
/// 0020): a project that does not exist (removed, or a typo in its id), or a
/// command not found now. Neither stops the start: a tool may be installed
/// later, and the command is resolved again each time it runs.
fn warn_about_verifications(
    api: &CortexApi,
    config: &CortexConfig,
    commands: &dyn VerificationCommandPort,
    log: &dyn LogPort,
    correlation_id: &CorrelationId,
) {
    if config.verification.projects.is_empty() {
        return;
    }
    let projects = api.list_projects().unwrap_or_default();
    for (project_id, entry) in &config.verification.projects {
        let Some(project) = projects
            .iter()
            .find(|project| project.project_id().as_str() == project_id)
        else {
            log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "config.verification_unknown_project",
                    correlation_id,
                )
                .field("project_id", project_id.as_str()),
            );
            continue;
        };
        if let Err(error) = commands.prepare(&entry.spec(), project.root_path(), correlation_id) {
            log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "config.verification_unresolved",
                    correlation_id,
                )
                .field("project_id", project_id.as_str())
                .field("reason", error.message()),
            );
        }
    }
}

/// Starts the Core: resolves the data directory, takes the single-instance
/// lock, loads and validates the configuration, opens the log, wires the
/// Agent management stack with the adapters `runtimes` builds (only those that
/// implement the runtime contract version of this Core; the others are logged
/// as `runtime.contract_unsupported` and skipped), runs the boot recovery
/// (Plan §31.2) and moves the lifecycle to `READY`. Anything acquired before a
/// failure is released before the error is returned. With the MCP server
/// enabled (ADR 0008), its socket is bound and the token of the user read
/// before the Core is wired, and it starts serving once the Core is `READY`;
/// if any of that fails, the failure is logged and the Core runs without MCP
/// (I-L5).
pub fn start_with(
    options: BootOptions,
    runtimes: impl FnOnce(&RuntimeContext<'_>) -> Vec<Arc<dyn AgentRuntime>>,
) -> Result<RunningCore, CortexError> {
    boot(options, runtimes, None)
}

/// `start_with`, and the home folder whose skills folders are read too: only
/// the real start has one, so a test never reads the machine's skills.
fn boot(
    options: BootOptions,
    runtimes: impl FnOnce(&RuntimeContext<'_>) -> Vec<Arc<dyn AgentRuntime>>,
    user_home: Option<PathBuf>,
) -> Result<RunningCore, CortexError> {
    let clock: Arc<dyn ClockPort> = Arc::new(SystemClock);
    let ids: Arc<dyn IdPort> = Arc::new(UuidV7Ids);
    let filesystem: Arc<dyn FilesystemPort> = Arc::new(LocalFilesystem);
    let correlation_id = CorrelationId::generate(ids.as_ref());

    let dirs = CortexDirs::discover(options.data_dir, &correlation_id)?;
    filesystem.create_dir_all(dirs.data_dir(), &correlation_id)?;
    let instance_lock = InstanceLock::acquire(dirs.data_dir(), &correlation_id)?;

    let storage = Arc::new(FileStorage::new(
        dirs.data_dir().to_path_buf(),
        filesystem.clone(),
    ));
    let loaded = config::load_or_create(
        storage.as_ref(),
        &storage.record_path(CONFIG_RECORD),
        &correlation_id,
    )?;

    filesystem.create_dir_all(&dirs.logs_dir(), &correlation_id)?;
    let log: Arc<dyn LogPort> = Arc::new(FileLogger::open(
        &dirs.logs_dir(),
        &loaded.config.logging,
        clock.clone(),
        &correlation_id,
    )?);
    log.log(
        LogRecord::new(LogLevel::Info, MODULE, "core.starting", &correlation_id)
            .field("version", VERSION)
            .field("pid", std::process::id())
            .field("data_dir", dirs.data_dir().display().to_string())
            .field("data_dir_source", dirs.source().as_str()),
    );
    // Before any process is created (none is, up to here): see
    // `contain_this_process`.
    if let Err(reason) = processes::contain_this_process() {
        log.log(
            LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "process.containment_unavailable",
                &correlation_id,
            )
            .field("reason", reason),
        );
    }
    // The lock is held and no record of this run is being written: what writes
    // cut short by a killed Cortex left in the directory is stale (I11). The
    // workspace history is written to the default directory, which another
    // instance may own, so its files are not touched.
    let history_file = format!("{}.json", workspaces::WORKSPACES_RECORD);
    log_partial_writes(
        log.as_ref(),
        &correlation_id,
        remove_partial_writes(dirs.data_dir(), &[history_file.as_str()]),
    );
    if let Some(reason) = dirs.remembered_skipped() {
        log.log(
            LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "workspace.remembered_skipped",
                &correlation_id,
            )
            .field("reason", reason),
        );
    }
    log.log(
        LogRecord::new(LogLevel::Info, MODULE, "config.loaded", &correlation_id)
            .field("source", loaded.source.as_str()),
    );
    // Before anything reads the Objectives (ADR 0020, sprint S06): v1 or v2
    // becomes v3, with a copy of the old file kept.
    if let ObjectivesMigration::Migrated { from, backup } =
        repositories::migrate_objectives(storage.as_ref(), filesystem.as_ref(), &correlation_id)?
    {
        log.log(
            LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "storage.objectives_migrated",
                &correlation_id,
            )
            .field("from_schema_version", from)
            .field("to_schema_version", repositories::OBJECTIVES_SCHEMA_VERSION)
            .field("backup", backup.display().to_string()),
        );
    }

    let secrets = Arc::new(RandomSecrets);
    let (mcp, mut mcp_notice) = prepare_mcp(
        &loaded.config.mcp,
        &storage,
        secrets.as_ref(),
        log.as_ref(),
        &correlation_id,
    );
    let (mcp_listener, mcp_access) = match mcp {
        Some((listener, access)) => (Some(listener), Some(access)),
        None => (None, None),
    };
    let mcp_public_url = mcp_access
        .as_ref()
        .and_then(|access| access.public_url.clone());

    let events: Arc<dyn EventBusPort> = Arc::new(InMemoryEventBus::new(log.clone()));
    let agents = Arc::new(AgentManager::new(
        Arc::new(FileAgentRepository::new(storage.clone())),
        events.clone(),
        clock.clone(),
        ids.clone(),
    ));
    let sessions = Arc::new(SessionRegistry::new(
        events.clone(),
        clock.clone(),
        ids.clone(),
        ProcessSlots::new(loaded.config.resources.max_active_processes as usize),
    ));
    let processes: Arc<dyn ProcessPort> = Arc::new(LocalProcesses::new(
        events.clone(),
        ids.clone(),
        clock.clone(),
        log.clone(),
        storage.clone(),
    ));
    let locator: Arc<dyn ExecutableLocator> = Arc::new(SystemLocator);
    let verification_commands: Arc<dyn VerificationCommandPort> =
        Arc::new(SystemVerificationCommands::new(Arc::clone(&locator)));
    let adapters = runtimes(&RuntimeContext {
        processes: Arc::clone(&processes),
        config: &loaded.config,
        locator: Arc::clone(&locator),
    })
    .into_iter()
    .filter(|runtime| {
        let supported = runtime.contract_version() == RUNTIME_CONTRACT_VERSION;
        if !supported {
            log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "runtime.contract_unsupported",
                    &correlation_id,
                )
                .field("runtime_id", runtime.runtime_id().as_str())
                .field("contract_version", runtime.contract_version())
                .field("expected_version", RUNTIME_CONTRACT_VERSION),
            );
        }
        supported
    })
    .collect::<Vec<_>>();
    let usage_runtimes = adapters.clone();
    let runtimes: Arc<dyn RuntimeRegistryPort> = Arc::new(StaticRuntimeRegistry::new(adapters));
    // Claude Code is the reference runtime (Plan D-01).
    let planner = RuntimePlanner::new(
        Arc::clone(&runtimes),
        RuntimeId::try_from(cortex_runtime_claude_code::RUNTIME_ID.to_owned())
            .expect("the runtime id is a valid slug"),
        ids.clone(),
        PLAN_TIMEOUT,
    );
    // Read once at boot; a bad file never stops the Core (I-L5).
    let hooks = policies::load_hooks(storage.as_ref(), &correlation_id);
    let behaviors = policies::load_behaviors(storage.as_ref(), &correlation_id);
    let orchestrator = &loaded.config.orchestrator;
    let projects = Arc::new(FileProjectRepository::new(storage.clone()));
    let commands: Arc<dyn CommandPort> = Arc::new(SystemCommands::new(Arc::clone(&locator)));
    // Graphify, through the same runner (WIT-58, ADR 0057).
    let code_graph = Arc::new(cortex_infrastructure::code_graph::GraphifyCli::new(
        Arc::clone(&commands),
        Arc::clone(&locator),
        Arc::clone(&filesystem),
    ));
    // Ponytail's files and the Obscura browser (WIT-59, ADR 0058). Obscura
    // lives in the user's data directory, like Whisper, whatever workspace
    // is open: one install, not one per workspace.
    let ponytail = Arc::new(cortex_infrastructure::ponytail::PonytailFiles::new(Arc::clone(&locator)));
    let tools_dir = CortexDirs::default_data_dir(&correlation_id)
        .unwrap_or_else(|_| dirs.data_dir().to_path_buf())
        .join("tools");
    let browser = Arc::new(cortex_infrastructure::obscura::ObscuraBrowser::new(
        tools_dir.join("obscura"),
        Arc::clone(&processes),
        Arc::clone(&commands),
        Arc::clone(&clock),
        Arc::clone(&ids),
    ));
    // The worktrees of isolated Tasks (ADR 0027), under the data directory.
    let worktrees = GitWorkspaces::new(
        dirs.worktrees_dir(),
        Arc::clone(&commands),
        Arc::clone(&locator),
    );
    // The read-only look at a project's folder (session 04, ADR 0039): its
    // Git runs through the same runner, hooks off.
    let project_scanner = Arc::new(FsProjectScanner::new(
        Arc::clone(&commands),
        locator,
        &dirs.worktrees_dir(),
    ));
    // KEV-4B when `router` is configured (S13.1, ADR 0030); it starts loading
    // only once Automatic Decisions is on.
    let router: Arc<dyn ModelRouterPort> = match &loaded.config.router {
        Some(router) => Arc::new(KevRouter::new(
            router.clone(),
            dirs.logs_dir().join("kev-serve.log"),
        )),
        None => Arc::new(NoRouter),
    };
    let collaboration_files =
        CollaborationFiles::new(Arc::clone(&filesystem), dirs.data_dir(), command_dir());
    // Accounts of Claude Code and Codex (WIT-60, ADR 0059): the person's own,
    // one set for every workspace, unless the data directory was pinned.
    // shortcut: two Cortex on two workspaces write the same record, the last
    // change winning; a lock of its own when people run that way.
    let accounts_dir = match dirs.source() {
        DataDirSource::Explicit | DataDirSource::Environment => dirs.data_dir().to_path_buf(),
        DataDirSource::Remembered | DataDirSource::Default => {
            CortexDirs::default_data_dir(&correlation_id)
                .unwrap_or_else(|_| dirs.data_dir().to_path_buf())
        }
    };
    let accounts = account_deps(
        accounts_dir,
        user_home.as_deref(),
        &usage_runtimes,
        &commands,
        &filesystem,
    );
    // The Usage Monitor (ADR 0042) is no use case of the Core: it reads the
    // CLIs of the registered runtimes and knows no Agent or Session. The Core
    // hands it what each turn used (ADR 0047).
    let probes = Arc::new(ProbeSessions::default());
    let usage = usage_monitor(
        &usage_runtimes,
        &commands,
        &filesystem,
        usage_dir(&dirs, user_home.as_deref()),
        user_home.as_deref(),
        &probes,
        accounts
            .drivers
            .iter()
            .find(|driver| driver.runtime_id() == cortex_runtime_claude_code::RUNTIME_ID)
            .cloned(),
        (&clock, &ids, &log),
    );
    let api = CortexApi::new(ApiDependencies {
        accounts,
        log: log.clone(),
        ids: ids.clone(),
        clock,
        filesystem,
        oauth: Arc::new(FileOAuthStore::new(Arc::clone(&storage))),
        objectives: Arc::new(FileObjectiveRepository::new(storage.clone())),
        conversations: Arc::new(repositories::FileConversationRepository::new(storage.clone())),
        orchestration: OrchestrationConfig {
            limits: ParallelLimits {
                tasks: orchestrator.max_parallel_tasks as usize,
                per_project: orchestrator
                    .max_parallel_tasks_per_project
                    .map(|n| n as usize),
                per_runtime: orchestrator
                    .max_parallel_tasks_per_runtime
                    .map(|n| n as usize),
            },
        },
        skill_source: Arc::new(FileSkillSource::new(dirs.skills_dir()).with_user_home(user_home.clone())),
        skill_approvals: Arc::new(FileSkillApprovals::new(storage.clone())),
        commands,
        setup_record: Arc::new(FileSetupRecord::new(storage.clone())),
        messages: Arc::new(FileMessageRepository::new(storage.clone())),
        proposals: Arc::new(FileProposalRepository::new(storage.clone())),
        sealer: Arc::new(
            FsOutputSealer::new(projects.clone(), ids.clone()).with_worktrees(dirs.worktrees_dir()),
        ),
        workspaces: Arc::new(worktrees),
        jitter: Arc::new(SystemJitter),
        settings: Arc::new(FileSettings::new(storage.clone())),
        router: Arc::clone(&router),
        collaboration: Arc::new(repositories::FileCollaborationRepository::new(
            storage.clone(),
        )),
        collaboration_assets: Arc::new(collaboration_files),
        snapshots: Arc::new(FileSnapshots::new(dirs.snapshots_dir())),
        project_scanner: project_scanner.clone(),
        // The same runner reads the working tree, the history and the remotes (session 06, ADR 0041).
        local_repository: project_scanner,
        github_links: Arc::new(repositories::FileGitHubLinks::new(storage.clone())),
        usage: Arc::clone(&usage),
        code_graph,
        ponytail,
        browser,
        project_context: Arc::new(FileProjectContext::new(
            storage.clone(),
            dirs.data_dir().join("project-context"),
        )),
        transcripts: Arc::new(FileTranscripts::new(
            dirs.data_dir().join("transcripts"),
            log.clone(),
            ids.clone(),
        )),
        projects,
        agents,
        sessions,
        runtimes,
        processes,
        events,
        secrets,
        permissions: Arc::new(BasicPermissions),
        mcp: mcp_access,
        hooks,
        behaviors,
        policy_storage: storage.clone(),
        verification: loaded
            .config
            .verification
            .projects
            .iter()
            .map(|(id, entry)| (ProjectId::from_string(id.clone()), entry.spec()))
            .collect(),
        verification_commands: Arc::clone(&verification_commands),
        planner: Arc::new(planner),
    });
    warn_about_verifications(
        &api,
        &loaded.config,
        verification_commands.as_ref(),
        log.as_ref(),
        &correlation_id,
    );
    // Before recovery reads the Objectives: those written before conversations get one.
    api.adopt_unassigned_objectives(&correlation_id)?;
    api.recover(&correlation_id)?;
    // Collaboration is always on: its skill is verified and set up for every
    // project, here at each start, which a switch of workspace also does.
    api.keep_collaboration_on_all(&correlation_id);
    api.advance_lifecycle(CorePhase::Ready, &correlation_id)?;
    // In the background: a missing or slow runtime never delays the boot.
    api.refresh_runtime_health();
    api.warm_router();
    // The Core is READY: it can answer what the clients ask.
    let mcp = mcp_listener.and_then(|listener| {
        let port = listener.port();
        match McpServer::start(listener, Arc::clone(&api), mcp_public_url.clone()) {
            Ok(server) => {
                log.log(
                    LogRecord::new(LogLevel::Info, MODULE, "mcp.started", &correlation_id)
                        .field("endpoint", server.endpoint()),
                );
                Some(server)
            }
            Err(error) => {
                let cause = error.to_string();
                log_mcp_start_failed(
                    log.as_ref(),
                    &correlation_id,
                    port,
                    "mcp.accept_thread_failed",
                    &cause,
                    None,
                );
                mcp_notice = Some(McpNotice {
                    code: "mcp.accept_thread_failed",
                    message: format!("The MCP server could not start serving on port {port}: {cause}"),
                    remediation: Some("Restart Cortex.".to_owned()),
                });
                None
            }
        }
    });
    Ok(RunningCore {
        api,
        ids,
        data_dir: dirs.data_dir().to_path_buf(),
        instance_lock: Mutex::new(Some(instance_lock)),
        mcp,
        log,
        router,
        usage,
        probes,
        user_home,
        mcp_notice,
    })
}

/// Where the Claude Code bridge and its snapshot live, under the data
/// directory.
const USAGE_DIR: &str = "usage";

/// Where the status-line bridges and their snapshots live. The CLIs' settings
/// name one bridge path for the whole user, so it must not follow the workspace
/// the Core opened (its `.cortex` folder, remembered or chosen in Settings):
/// the per-user data directory keeps it. A Core without the user's home (a
/// test) or pinned by `CORTEX_DATA_DIR` shares nothing: it keeps its own, and
/// leaves the CLIs' settings to the bridge already there (QA B-01).
fn usage_dir(dirs: &CortexDirs, user_home: Option<&Path>) -> PathBuf {
    let shared = user_home.is_some() && dirs.source() != DataDirSource::Environment;
    let per_user = || {
        let correlation_id = CorrelationId::generate(&UuidV7Ids);
        CortexDirs::default_data_dir(&correlation_id).ok()
    };
    shared
        .then(per_user)
        .flatten()
        .unwrap_or_else(|| dirs.data_dir().to_path_buf())
        .join(USAGE_DIR)
}

/// Whether the status line of a CLI now runs this Core's bridge; why not
/// reaches the log.
fn status_line_attached(
    attached: Result<Attachment, CortexError>,
    log: &Arc<dyn LogPort>,
    correlation_id: &CorrelationId,
) -> bool {
    let record = match attached {
        Ok(Attachment::Attached) => return true,
        Ok(Attachment::Elsewhere(script)) => LogRecord::new(
            LogLevel::Warn,
            MODULE,
            "usage.bridge_owned_elsewhere",
            correlation_id,
        )
        .field("bridge", script),
        Err(error) => LogRecord::new(
            LogLevel::Warn,
            MODULE,
            "usage.bridge_settings_not_written",
            correlation_id,
        )
        .field("message", error.message()),
    };
    log.log(record);
    false
}

/// Gives Claude Code and Antigravity back the status lines they had before
/// Cortex attached its bridges: the uninstaller runs this (QA B-01). A status
/// line that runs anything else is left as it is.
pub fn release_status_lines() -> Result<(), CortexError> {
    let correlation_id = CorrelationId::generate(&UuidV7Ids);
    let Some(home) = user_home() else {
        return Ok(());
    };
    let dir = CortexDirs::default_data_dir(&correlation_id)?.join(USAGE_DIR);
    let filesystem: Arc<dyn FilesystemPort> = Arc::new(LocalFilesystem);
    ClaudeCodeUsage::new(
        cortex_runtime_claude_code::RUNTIME_ID,
        Arc::clone(&filesystem),
        dir.clone(),
    )
    .release_status_line(&home.join(".claude/settings.json"), &correlation_id)?;
    AntigravityUsage::new(cortex_runtime_antigravity::RUNTIME_ID, filesystem, dir)
        .release_status_line(
            &home.join(".gemini/antigravity-cli/settings.json"),
            &correlation_id,
        )?;
    Ok(())
}

/// The accounts kept in `dir`, over the CLIs registered in `runtimes` that
/// have them. Like the skills and the Usage Monitor, only the real start (with
/// a `user_home`) reaches the logins of the machine.
fn account_deps(
    dir: PathBuf,
    user_home: Option<&Path>,
    runtimes: &[Arc<dyn AgentRuntime>],
    commands: &Arc<dyn CommandPort>,
    filesystem: &Arc<dyn FilesystemPort>,
) -> AccountsDeps {
    let root = dir.join("accounts");
    let mut drivers: Vec<Arc<dyn AccountDriver>> = Vec::new();
    if let Some(user_home) = user_home {
        let machine = AccountMachine {
            root: root.clone(),
            user_home: user_home.to_path_buf(),
            variables: Arc::new(|name: &str| std::env::var(name).ok()),
            filesystem: Arc::clone(filesystem),
            window: Arc::new(ConsoleWindow),
        };
        for runtime in runtimes {
            match runtime.runtime_id().as_str() {
                cortex_runtime_claude_code::RUNTIME_ID => {
                    drivers.push(Arc::new(ClaudeAccounts::new(
                        Arc::clone(runtime),
                        machine.clone(),
                        Arc::new(HttpsAccounts::default()),
                    )));
                }
                cortex_runtime_codex::RUNTIME_ID => {
                    drivers.push(Arc::new(CodexAccounts::new(
                        Arc::clone(runtime),
                        Arc::clone(commands),
                        machine.clone(),
                    )));
                }
                _ => {}
            }
        }
    }
    AccountsDeps {
        repository: Arc::new(FileAccountRepository::new(dir, Arc::clone(filesystem))),
        tick: (!drivers.is_empty()).then_some(ACCOUNT_TICK),
        drivers,
        root,
    }
}

/// The Usage Monitor over the CLIs registered in `runtimes`. A runtime that
/// is not registered has no entry. Status-line bridges are installed here;
/// when one fails, that CLI reports why its snapshot is unavailable.
fn usage_monitor(
    runtimes: &[Arc<dyn AgentRuntime>],
    commands: &Arc<dyn CommandPort>,
    filesystem: &Arc<dyn FilesystemPort>,
    dir: PathBuf,
    user_home: Option<&Path>,
    probes: &Arc<ProbeSessions>,
    claude_login: Option<Arc<dyn AccountDriver>>,
    (clock, ids, log): (&Arc<dyn ClockPort>, &Arc<dyn IdPort>, &Arc<dyn LogPort>),
) -> Arc<UsageMonitor> {
    let runtime = |runtime_id: &str| {
        runtimes
            .iter()
            .find(|runtime| runtime.runtime_id().as_str() == runtime_id)
            .cloned()
    };
    let mut sources: Vec<Arc<dyn UsageSource>> = Vec::new();
    let claude_id = cortex_runtime_claude_code::RUNTIME_ID;
    if let Some(claude_runtime) = runtime(claude_id) {
        let claude = ClaudeCodeUsage::new(claude_id, Arc::clone(filesystem), dir.clone());
        let correlation_id = CorrelationId::generate(ids.as_ref());
        if let Err(error) = claude.install_bridge(&correlation_id) {
            log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "usage.bridge_not_written",
                    &correlation_id,
                )
                .field("message", error.message()),
            );
        }
        if let Some(home) = user_home
            && status_line_attached(
                claude.configure_status_line(&home.join(".claude/settings.json"), &correlation_id),
                log,
                &correlation_id,
            )
        {
            probe_status_line(
                StatusLineProbe {
                    runtime: claude_runtime,
                    snapshot: dir.join("claude-statusline.json"),
                    work_dir: dir.join("probe"),
                    model: Some("haiku"),
                    message: "Reply with the single word ok.",
                    trust_keys: &[&[0x1b, b'[', b'B'], b"\r"],
                    fresh_for: claude.fresh_for(),
                    sessions: Arc::clone(probes),
                },
                (filesystem, clock, ids, log),
            );
        }
        sources.push(Arc::new(match claude_login {
            Some(login) => claude.with_live(login),
            None => claude,
        }));
    }
    if let Some(codex) = runtime(cortex_runtime_codex::RUNTIME_ID) {
        sources.push(Arc::new(CodexUsage::new(codex, Arc::clone(commands))));
    }
    if let Some(opencode) = runtime(cortex_runtime_opencode::RUNTIME_ID) {
        sources.push(Arc::new(OpenCodeUsage::new(opencode, Arc::clone(commands))));
    }
    if let Some(kilo) = runtime(cortex_runtime_kilo::RUNTIME_ID) {
        sources.push(Arc::new(KiloUsage::new(kilo, Arc::clone(commands))));
    }
    if let Some(antigravity_runtime) = runtime(cortex_runtime_antigravity::RUNTIME_ID) {
        let antigravity = AntigravityUsage::new(
            cortex_runtime_antigravity::RUNTIME_ID,
            Arc::clone(filesystem),
            dir.clone(),
        );
        let correlation_id = CorrelationId::generate(ids.as_ref());
        if let Err(error) = antigravity.install_bridge(&correlation_id) {
            log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "usage.bridge_not_written",
                    &correlation_id,
                )
                .field("message", error.message()),
            );
        }
        if let Some(home) = user_home
            && status_line_attached(
                antigravity.configure_status_line(
                    &home.join(".gemini/antigravity-cli/settings.json"),
                    &correlation_id,
                ),
                log,
                &correlation_id,
            )
        {
            probe_status_line(
                StatusLineProbe {
                    runtime: antigravity_runtime,
                    snapshot: dir.join("antigravity-statusline.json"),
                    work_dir: dir.join("probe"),
                    model: None,
                    message: "Reply with the single word ok.",
                    trust_keys: &[b"\r"],
                    fresh_for: antigravity.fresh_for(),
                    sessions: Arc::clone(probes),
                },
                (filesystem, clock, ids, log),
            );
        }
        sources.push(Arc::new(antigravity));
    }
    if let Some(cursor) = runtime(cortex_runtime_cursor::RUNTIME_ID) {
        sources.push(Arc::new(CursorUsage::new(
            cursor,
            Arc::clone(commands),
            Arc::clone(filesystem),
            user_home,
        )));
    }
    UsageMonitor::new(sources, Arc::clone(clock), Arc::clone(ids), Arc::clone(log))
}

/// Asks the status line of a CLI for a snapshot, on a thread of its own, when
/// the one on disk is old (ADR 0053). The result only reaches the log: the
/// monitor reads the new snapshot like any other.
fn probe_status_line(
    probe: StatusLineProbe,
    (filesystem, clock, ids, log): (
        &Arc<dyn FilesystemPort>,
        &Arc<dyn ClockPort>,
        &Arc<dyn IdPort>,
        &Arc<dyn LogPort>,
    ),
) {
    let (filesystem, clock, ids, log) = (
        Arc::clone(filesystem),
        Arc::clone(clock),
        Arc::clone(ids),
        Arc::clone(log),
    );
    let spawned = std::thread::Builder::new()
        .name("usage-statusline-probe".to_owned())
        .spawn(move || {
            let correlation_id = CorrelationId::generate(ids.as_ref());
            let runtime_id = probe.runtime.runtime_id().as_str().to_owned();
            let record = |level, event| {
                LogRecord::new(level, MODULE, event, &correlation_id)
                    .field("runtime_id", runtime_id.as_str())
            };
            match probe.run(filesystem.as_ref(), clock.as_ref(), ids.as_ref(), &correlation_id) {
                Ok(ProbeOutcome::Fresh) => {}
                Ok(ProbeOutcome::Updated) => {
                    log.log(record(LogLevel::Info, "usage.probe_updated"));
                }
                Err(error) if error.code() == PROBE_CANCELLED => {}
                Err(error) => {
                    log.log(
                        record(LogLevel::Warn, "usage.probe_failed")
                            .field("code", error.code())
                            .field("message", error.message()),
                    )
                }
            }
        });
    // No thread, no probe: the passive bridge still works.
    drop(spawned);
}

/// A new correlation id, for a desktop call that runs no use case (WIT-48).
pub fn new_correlation_id() -> CorrelationId {
    CorrelationId::generate(&UuidV7Ids)
}

/// Where the desktop remembers the workspaces the user opened (ADR 0017):
/// `workspaces.json` in the default data directory. `None` while
/// `CORTEX_DATA_DIR` pins the data directory (a switch then lasts until the
/// app closes) or when there is no default data directory.
pub fn user_workspace_history() -> Option<WorkspaceHistory> {
    if std::env::var_os(DATA_DIR_ENV).is_some() {
        return None;
    }
    let correlation_id = CorrelationId::generate(&UuidV7Ids);
    let default_dir = CortexDirs::default_data_dir(&correlation_id).ok()?;
    Some(workspace_history_in(default_dir))
}

/// A workspace history kept in `dir` instead of the default data directory.
pub fn workspace_history_in(dir: PathBuf) -> WorkspaceHistory {
    WorkspaceHistory::new(dir, Arc::new(LocalFilesystem))
}

/// The desktop's per-user preferences, kept beside `history` (S13.1, ADR 0030).
pub fn preferences_beside(history: &WorkspaceHistory) -> PreferencesStore {
    PreferencesStore::new(history.dir().to_path_buf(), Arc::new(LocalFilesystem))
}

/// The progress of the getting-started guide, kept beside `history` (WIT-28).
pub fn onboarding_beside(history: &WorkspaceHistory) -> OnboardingStore {
    OnboardingStore::new(history.dir().to_path_buf(), Arc::new(LocalFilesystem))
}

/// The beta access token of this install, kept beside `history` (the activation code of the beta page).
pub fn beta_access_beside(history: &WorkspaceHistory) -> BetaAccessStore {
    BetaAccessStore::new(history.dir().to_path_buf(), Arc::new(LocalFilesystem))
}

/// The account service of Cortex (Supabase Auth). Public by design: it only names the project.
pub const AUTH_URL: &str = "https://eooxtbkemotkrgvalman.supabase.co";

/// The publishable key of the account service. Public by design: it identifies the project and grants
/// nothing, since the database revokes every privilege of the `anon` and `authenticated` roles.
pub const AUTH_PUBLISHABLE_KEY: &str = "sb_publishable_rM9HzK_TLOaefEIP7OXwqw_AlVaejGY";

/// The person's account (WIT-32), outside the Core so it survives workspace switches. The session is kept
/// sealed beside `history`; without a history it lasts until the app closes. Its log goes to `logs/identity`
/// beside `history`, or under the data directory's `logs` when `CORTEX_DATA_DIR` pins it.
pub fn identity_beside(history: Option<&WorkspaceHistory>) -> IdentityService {
    let clock: Arc<dyn ClockPort> = Arc::new(SystemClock);
    let correlation_id = CorrelationId::generate(&UuidV7Ids);
    let filesystem: Arc<dyn FilesystemPort> = Arc::new(LocalFilesystem);
    let store: Arc<dyn SessionStore> = match history {
        Some(history) => Arc::new(FileSessionStore::new(
            history.dir().to_path_buf(),
            filesystem.clone(),
        )),
        None => Arc::new(MemorySessionStore),
    };
    let log = side_log(history, "identity", &clock, &filesystem, &correlation_id);
    IdentityService::new(IdentityDeps {
        provider: Arc::new(SupabaseAuth::new(AUTH_URL, AUTH_PUBLISHABLE_KEY)),
        store,
        browser: Arc::new(SystemBrowser),
        loopback: Arc::new(LoopbackListener),
        avatars: Arc::new(HttpAvatars::default()),
        secrets: Arc::new(RandomSecrets),
        clock,
        ids: Arc::new(UuidV7Ids),
        log,
    })
}

/// The log of a service that lives outside the Core (the account, GitHub): its own `<folder>` under `logs` beside
/// `history`, or under the data directory's `logs` when `CORTEX_DATA_DIR` pins it. The Core's FileLogger may already
/// write `logs/cortex.log` there, and a log file must have a single writer (each handle keeps its own offset and
/// rotation count). A service that cannot log still works: the log is never a reason to refuse it.
fn side_log(
    history: Option<&WorkspaceHistory>,
    folder: &str,
    clock: &Arc<dyn ClockPort>,
    filesystem: &Arc<dyn FilesystemPort>,
    correlation_id: &CorrelationId,
) -> Arc<dyn LogPort> {
    match history {
        Some(history) => Some(history.dir().join("logs")),
        None => CortexDirs::discover(None, correlation_id)
            .ok()
            .map(|dirs| dirs.logs_dir()),
    }
    .map(|dir| dir.join(folder))
    .filter(|dir| filesystem.create_dir_all(dir, correlation_id).is_ok())
    .and_then(|dir| {
        FileLogger::open(
            &dir,
            &LoggingConfig::default(),
            clock.clone(),
            correlation_id,
        )
        .ok()
    })
    .map_or_else(|| Arc::new(NoLog) as Arc<dyn LogPort>, |log| Arc::new(log))
}

/// The public client id and slug of the Cortex GitHub App (session 06, ADR 0041). Public by design: the device flow
/// and the refresh of its tokens need no client secret, which the desktop never holds. Empty until the App is
/// registered: a build without them answers `github.not_configured` and asks nothing of GitHub.
pub const GITHUB_APP_CLIENT_ID: &str = "";

/// The slug of the same App (`github.com/apps/<slug>`), where the person chooses which repositories it may see.
pub const GITHUB_APP_SLUG: &str = "";

/// The person's GitHub connection (ADR 0041), outside the Core like the account but a separate authorization: its
/// own sealed file `github_integration.json` beside `history` (kept in memory only without a history) and its own
/// log under `logs/github`.
pub fn github_beside(history: Option<&WorkspaceHistory>) -> GitHubService {
    let clock: Arc<dyn ClockPort> = Arc::new(SystemClock);
    let correlation_id = CorrelationId::generate(&UuidV7Ids);
    let filesystem: Arc<dyn FilesystemPort> = Arc::new(LocalFilesystem);
    let store: Arc<dyn GitHubTokenStore> = match history {
        Some(history) => Arc::new(FileGitHubTokenStore::new(
            history.dir().to_path_buf(),
            filesystem.clone(),
        )),
        None => Arc::new(MemoryGitHubTokenStore),
    };
    GitHubService::new(GitHubDeps {
        api: Arc::new(GitHubHttp::new(GITHUB_APP_CLIENT_ID)),
        store,
        browser: Arc::new(SystemBrowser),
        log: side_log(history, "github", &clock, &filesystem, &correlation_id),
        clock,
        ids: Arc::new(UuidV7Ids),
        pause: Arc::new(std::thread::sleep),
        app_slug: GITHUB_APP_SLUG.to_owned(),
    })
}

/// The log of an account whose log file could not be opened.
struct NoLog;

impl LogPort for NoLog {
    fn log(&self, _record: LogRecord) {}
}

/// Whether `path` may be the workspace the app opens at start (S13.1).
pub fn check_default_workspace(path: &Path) -> Result<(), CortexError> {
    cortex_infrastructure::preferences::check_default_workspace(
        path,
        &CorrelationId::generate(&UuidV7Ids),
    )
}

/// The workspaces of `history` other than `current`, most recent first: the
/// ones a switch can go back to.
pub fn recent_workspaces(
    history: &WorkspaceHistory,
    current: &Path,
) -> Result<Vec<PathBuf>, CortexError> {
    let correlation_id = CorrelationId::generate(&UuidV7Ids);
    let mut recent = history.recent(&correlation_id)?;
    recent.retain(|path| !workspaces::same_workspace(path, current));
    Ok(recent)
}

/// The data directory a switch opens. A workspace already in `history` opens
/// where it is, as it did before workspaces had a `.cortex` folder; any other
/// folder gets its `.cortex` folder, so nothing is written into the folder
/// itself.
fn switch_target(
    target: PathBuf,
    history: Option<&WorkspaceHistory>,
    correlation_id: &CorrelationId,
) -> PathBuf {
    let known = history
        .and_then(|history| history.recent(correlation_id).ok())
        .is_some_and(|recent| {
            recent
                .iter()
                .any(|path| workspaces::same_workspace(path, &target))
        });
    if known {
        target
    } else {
        CortexDirs::workspace_data_dir(&target)
    }
}

/// How a workspace switch ended.
pub enum WorkspaceSwitch {
    /// The target was refused before anything stopped: the current Core
    /// still runs.
    Refused(CortexError),
    /// The Core runs in the target workspace.
    Switched(RunningCore),
    /// The target did not start; the previous workspace runs again, with
    /// its Agents stopped.
    Restored {
        core: RunningCore,
        error: CortexError,
    },
    /// The current Core did not shut down cleanly: nothing was started.
    NotStopped(CortexError),
    /// Neither the target nor the previous workspace started: no Core runs.
    Failed {
        error: CortexError,
        restore_error: CortexError,
    },
}

/// [`switch_workspace_with`] with the production runtimes.
pub fn switch_workspace(
    current: &RunningCore,
    target: PathBuf,
    history: Option<&WorkspaceHistory>,
) -> WorkspaceSwitch {
    switch_workspace_with(current, target, history, production_runtimes)
}

/// Moves the Core to the workspace `target` (ADR 0017, see `switch_target`).
/// The target is checked
/// while `current` still runs; then `current` shuts down as it does on exit
/// (its running Agents stop, its lock is released, I-L2) and a Core starts in
/// `target`. If that start fails, the previous workspace starts again. Each
/// workspace keeps its own records, so nothing is copied or moved. Only a
/// switch that reached the target is remembered in `history`, the workspace it
/// left first, so the history always offers the way back; a failure to write
/// it is logged and the switch stands. Unless the switch is `Refused`,
/// `current` is shut down and only good for dropping.
pub fn switch_workspace_with(
    current: &RunningCore,
    target: PathBuf,
    history: Option<&WorkspaceHistory>,
    runtimes: impl Fn(&RuntimeContext<'_>) -> Vec<Arc<dyn AgentRuntime>>,
) -> WorkspaceSwitch {
    let correlation_id = CorrelationId::generate(current.ids.as_ref());
    let target = switch_target(target, history, &correlation_id);
    let previous = current.data_dir().to_path_buf();
    if let Err(error) = workspaces::check_switch_target(&previous, &target, &correlation_id) {
        current.log.log(
            LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "workspace.switch_refused",
                &correlation_id,
            )
            .field("target", target.display().to_string())
            .field("code", error.code()),
        );
        return WorkspaceSwitch::Refused(error);
    }
    current.log.log(
        LogRecord::new(
            LogLevel::Info,
            MODULE,
            "workspace.switching",
            &correlation_id,
        )
        .field("target", target.display().to_string()),
    );
    if let Err(error) = current.shutdown() {
        return WorkspaceSwitch::NotStopped(error);
    }
    let boot = |data_dir: &Path| {
        crate::boot(
            BootOptions {
                data_dir: Some(data_dir.to_path_buf()),
            },
            &runtimes,
            current.user_home.clone(),
        )
    };
    let error = match boot(&target) {
        Ok(core) => {
            core.log.log(
                LogRecord::new(
                    LogLevel::Info,
                    MODULE,
                    "workspace.switched",
                    &correlation_id,
                )
                .field("previous", previous.display().to_string()),
            );
            if let Some(history) = history {
                let remembered = history
                    .remember(&previous, &correlation_id)
                    .and_then(|()| history.remember(&target, &correlation_id));
                if let Err(error) = remembered {
                    core.log.log(
                        LogRecord::new(
                            LogLevel::Warn,
                            MODULE,
                            "workspace.remember_failed",
                            &correlation_id,
                        )
                        .field("code", error.code())
                        .field("cause", error.message()),
                    );
                }
            }
            return WorkspaceSwitch::Switched(core);
        }
        Err(error) => error,
    };
    match boot(&previous) {
        Ok(core) => {
            let mut record = LogRecord::new(
                LogLevel::Error,
                MODULE,
                "workspace.switch_failed",
                &correlation_id,
            )
            .field("target", target.display().to_string())
            .field("code", error.code())
            .field("cause", error.message());
            if let Some(remediation) = error.remediation() {
                record = record.field("remediation", remediation);
            }
            core.log.log(record);
            WorkspaceSwitch::Restored { core, error }
        }
        Err(restore_error) => WorkspaceSwitch::Failed {
            error,
            restore_error,
        },
    }
}

/// Binds the socket of the MCP server and reads the token of the user, or
/// says why it cannot: either failure is logged and the Core goes on without
/// MCP (I-L5). Whatever was acquired before a failure is dropped here, so a
/// port is never left bound by a server that will not run.
fn prepare_mcp(
    config: &McpConfig,
    storage: &Arc<FileStorage>,
    secrets: &RandomSecrets,
    log: &dyn LogPort,
    correlation_id: &CorrelationId,
) -> (Option<(McpListener, McpAccess)>, Option<McpNotice>) {
    if !config.enabled {
        return (None, None);
    }
    let (listener, notice) = match bind_mcp(config.port) {
        Ok((listener, None)) => (listener, None),
        Ok((listener, Some(taken))) => {
            log.log(
                LogRecord::new(LogLevel::Warn, MODULE, "mcp.port_fallback", correlation_id)
                    .field("configured_port", u32::from(config.port))
                    .field("port", u32::from(listener.port()))
                    .field("cause", taken.to_string()),
            );
            let notice = McpNotice {
                code: "mcp.port_fallback",
                message: format!(
                    "Port {} is in use by another program, so the MCP server runs on port {}",
                    config.port,
                    listener.port()
                ),
                remediation: Some(format!(
                    "Agents started by Cortex get the new address. Point other MCP clients at it, \
                     or free port {} and restart Cortex.",
                    config.port
                )),
            };
            (listener, Some(notice))
        }
        Err(error) => {
            let cause = error.to_string();
            let remediation = "Free the port or choose another one in `mcp.port` of config.json, then restart Cortex.";
            log_mcp_start_failed(
                log,
                correlation_id,
                config.port,
                "mcp.bind_failed",
                &cause,
                Some(remediation),
            );
            let notice = McpNotice {
                code: "mcp.bind_failed",
                message: format!(
                    "The MCP server could not listen on port {} or the {MCP_PORT_FALLBACKS} after it: {cause}",
                    config.port
                ),
                remediation: Some(remediation.to_owned()),
            };
            return (None, Some(notice));
        }
    };
    let user_token = match secrets::load_or_create_user_token(
        storage.as_ref(),
        &storage.record_path(MCP_RECORD),
        secrets,
        correlation_id,
    ) {
        Ok(token) => token,
        Err(error) => {
            log_mcp_start_failed(
                log,
                correlation_id,
                config.port,
                error.code(),
                error.message(),
                error.remediation(),
            );
            let notice = McpNotice {
                code: "mcp.token_unavailable",
                message: format!("The MCP server did not start: {}", error.message()),
                remediation: error.remediation().map(str::to_owned),
            };
            return (None, Some(notice));
        }
    };
    let access = McpAccess::new(
        listener.endpoint(),
        user_token,
        Arc::new(FileUserTokenStore::new(Arc::clone(storage))),
        config.public_url.clone(),
    );
    (Some((listener, access)), notice)
}

/// How many ports after `mcp.port` the server may take when that one is held
/// by another program (QA B-04: one held 47821, and MCP silently stopped).
/// Agents get the address in `CORTEX_MCP_URL`, so they follow it.
const MCP_PORT_FALLBACKS: u16 = 9;

/// Binds `port`, or the first free one of the next `MCP_PORT_FALLBACKS`, with
/// why `port` itself could not be taken when another one was.
fn bind_mcp(port: u16) -> std::io::Result<(McpListener, Option<std::io::Error>)> {
    use std::io::ErrorKind;
    let taken = match McpListener::bind(port) {
        Ok(listener) => return Ok((listener, None)),
        // In use, or in a range Windows reserves (Hyper-V, WSL): os error 10013.
        Err(error)
            if port != 0
                && matches!(error.kind(), ErrorKind::AddrInUse | ErrorKind::PermissionDenied) =>
        {
            error
        }
        Err(error) => return Err(error),
    };
    let last = port.saturating_add(MCP_PORT_FALLBACKS);
    for next in (port.saturating_add(1)..=last).filter(|next| *next != port) {
        if let Ok(listener) = McpListener::bind(next) {
            return Ok((listener, Some(taken)));
        }
    }
    Err(taken)
}

/// Why the MCP server of an enabled configuration runs elsewhere or not at
/// all, for the MCP page (QA B-04).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpNotice {
    pub code: &'static str,
    pub message: String,
    pub remediation: Option<String>,
}

/// What the removal of the partial writes of an earlier run did. A failure
/// never stops the start: a leftover file is litter, not state.
fn log_partial_writes(
    log: &dyn LogPort,
    correlation_id: &CorrelationId,
    outcome: std::io::Result<PartialWrites>,
) {
    let record =
        |level: LogLevel, event: &'static str| LogRecord::new(level, MODULE, event, correlation_id);
    match outcome {
        Ok(outcome) => {
            for file in outcome.removed {
                log.log(
                    record(LogLevel::Warn, "storage.partial_write_removed").field("file", file),
                );
            }
            for (file, error) in outcome.failed {
                log.log(
                    record(LogLevel::Warn, "storage.partial_write_not_removed")
                        .field("file", file)
                        .field("reason", error.to_string()),
                );
            }
            if let Some(error) = outcome.interrupted {
                log.log(
                    record(LogLevel::Warn, "storage.partial_write_scan_failed")
                        .field("reason", error.to_string()),
                );
            }
        }
        Err(error) => log.log(
            record(LogLevel::Warn, "storage.partial_write_scan_failed")
                .field("reason", error.to_string()),
        ),
    }
}

/// `mcp.start_failed`: the operator's only sign that the MCP server is not
/// running. It carries a code and a cause, never the token.
fn log_mcp_start_failed(
    log: &dyn LogPort,
    correlation_id: &CorrelationId,
    port: u16,
    code: &str,
    cause: &str,
    remediation: Option<&str>,
) {
    let mut record = LogRecord::new(LogLevel::Error, MODULE, "mcp.start_failed", correlation_id)
        .field("port", u32::from(port))
        .field("code", code)
        .field("cause", cause);
    if let Some(remediation) = remediation {
        record = record.field("remediation", remediation);
    }
    log.log(record);
}

/// A step of the way out the host's runtime takes when its window is closed:
/// the window was asked to close, it was destroyed, the runtime asked the app
/// to exit. The app exits (and the Core drains) only when the last one comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowStep {
    CloseRequested,
    Destroyed,
    ExitRequested,
}

impl WindowStep {
    fn event(self) -> &'static str {
        match self {
            Self::CloseRequested => "window.close_requested",
            Self::Destroyed => "window.destroyed",
            Self::ExitRequested => "window.exit_requested",
        }
    }
}

/// A Core that reached `READY`. It owns the data directory until
/// [`RunningCore::shutdown`].
pub struct RunningCore {
    api: Arc<CortexApi>,
    ids: Arc<dyn IdPort>,
    data_dir: PathBuf,
    instance_lock: Mutex<Option<InstanceLock>>,
    /// The MCP server, when it is enabled and started.
    mcp: Option<McpServer>,
    log: Arc<dyn LogPort>,
    /// The model router, which may run a server of its own (S13.1).
    router: Arc<dyn ModelRouterPort>,
    /// What each CLI reports about its plan limits (ADR 0042).
    usage: Arc<UsageMonitor>,
    /// The start-up status-line probes still running (ADR 0053).
    probes: Arc<ProbeSessions>,
    /// The home folder this Core was started with: a workspace switch keeps
    /// it, so the next Core reads the same skills and status lines.
    user_home: Option<PathBuf>,
    /// Why the enabled MCP server runs on another port or not at all.
    mcp_notice: Option<McpNotice>,
}

impl RunningCore {
    pub fn api(&self) -> &CortexApi {
        &self.api
    }

    /// The Usage Monitor: not a use case, so it answers in any phase of the
    /// Core and never waits for an Agent.
    pub fn usage(&self) -> &Arc<UsageMonitor> {
        &self.usage
    }

    /// The data directory this Core resolved and owns (explicit option,
    /// `CORTEX_DATA_DIR` or the per-user default).
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// `http://127.0.0.1:<port>/mcp`, with the port actually bound, or `None`
    /// when the MCP server is off or did not start.
    pub fn mcp_endpoint(&self) -> Option<&str> {
        self.mcp.as_ref().map(McpServer::endpoint)
    }

    /// Why the MCP server runs on another port than `mcp.port`, or does not
    /// run although it is enabled; `None` when it runs as configured or is off.
    pub fn mcp_notice(&self) -> Option<&McpNotice> {
        self.mcp_notice.as_ref()
    }

    /// The public HTTPS origin of the MCP server (`mcp.public_url`, ADR 0010),
    /// or `None` when it is reachable only locally or not running.
    pub fn mcp_public_url(&self) -> Option<&str> {
        self.mcp.as_ref().and_then(McpServer::public_url)
    }

    /// The host could not open its window and is leaving (`window.unavailable`).
    /// An installed build has no console, so this record is the only trace of
    /// why Cortex closed by itself.
    pub fn record_window_unavailable(&self) {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        self.log.log(
            LogRecord::new(
                LogLevel::Error,
                MODULE,
                "window.unavailable",
                &correlation_id,
            )
            .field(
                "remediation",
                "Check that the WebView2 Runtime is installed and not in use by an app with other WebView2 settings.",
            ),
        );
    }

    /// One step of the window's way out (`window.close_requested`,
    /// `window.destroyed`, `window.exit_requested`), with the window's label
    /// when it has one. A Cortex whose window closed and that did not exit
    /// (QA F-02) shows in this log the last step it took.
    pub fn record_window_step(&self, step: WindowStep, window: Option<&str>) {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        let mut record = LogRecord::new(LogLevel::Info, MODULE, step.event(), &correlation_id);
        if let Some(window) = window {
            record = record.field("window", window);
        }
        self.log.log(record);
    }

    /// The window was asked to close and the app did not exit within
    /// `waited_secs`: the host leaves through the shutdown instead of staying
    /// alive with no window (`window.close_stalled`).
    pub fn record_window_close_stalled(&self, waited_secs: u32) {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        self.log.log(
            LogRecord::new(
                LogLevel::Error,
                MODULE,
                "window.close_stalled",
                &correlation_id,
            )
            .field("waited_secs", waited_secs),
        );
    }

    /// Drains and stops the Core, then releases the data directory. The MCP
    /// server stops accepting first and closes its connections. From the
    /// drain on, new commands are refused and every running Agent is stopped,
    /// so no runtime process outlives the Core (I-L2); use cases already
    /// admitted finish (those of the MCP clients included); once stopped,
    /// every call is refused. The MCP threads are awaited last: they only
    /// have sockets already closed left to write to. Never call it
    /// from an event subscriber: it would wait for the use case delivering
    /// the event. Idempotent: calls after the first one return `Ok` without
    /// effects.
    pub fn shutdown(&self) -> Result<(), CortexError> {
        let mut instance_lock = self
            .instance_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(lock) = instance_lock.take() else {
            return Ok(());
        };
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        if let Some(mcp) = &self.mcp {
            mcp.stop_accepting();
        }
        self.api
            .advance_lifecycle(CorePhase::Draining, &correlation_id)?;
        self.api.stop_running_agents(&correlation_id);
        // No CLI of a probe outlives the Core either (QA B-02).
        self.probes.stop_all(&correlation_id);
        self.router.stop();
        self.api
            .advance_lifecycle(CorePhase::Stopped, &correlation_id)?;
        if let Some(mcp) = &self.mcp {
            let (level, event) = if mcp.join(MCP_JOIN_TIMEOUT) {
                (LogLevel::Info, "mcp.stopped")
            } else {
                (LogLevel::Warn, "mcp.shutdown_incomplete")
            };
            self.log
                .log(LogRecord::new(level, MODULE, event, &correlation_id));
        }
        drop(lock);
        Ok(())
    }
}

/// The folder the `cortex` command is installed in (WIT-22): beside the app.
/// A test binary of cargo sits in `deps`, one folder below the build output.
fn command_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let in_deps = dir.file_name().is_some_and(|name| name == "deps");
    Some(if in_deps {
        dir.parent()?.to_path_buf()
    } else {
        dir.to_path_buf()
    })
}

#[cfg(test)]
mod identity_log_tests {
    use super::*;

    #[test]
    fn identity_logs_in_its_own_folder_not_the_core_log() {
        let dir = tempfile::tempdir().unwrap();
        let history = WorkspaceHistory::new(dir.path().to_path_buf(), Arc::new(LocalFilesystem));
        let _identity = identity_beside(Some(&history));
        let logs = dir.path().join("logs");
        assert!(logs.join("identity").join("cortex.log").is_file());
        assert!(!logs.join("cortex.log").exists(), "the Core's log must keep a single writer");
    }
}
