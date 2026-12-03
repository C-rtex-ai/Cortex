//! Cortex Application layer (Plan §6.2): the Cortex API, single entry point of
//! every surface (desktop UI, CLI, MCP). It depends only on the Domain.

use std::collections::HashMap;
use std::error::Error as _;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cortex_domain::agent_manager::AgentManager;
use cortex_domain::behavior::BehaviorCatalog;
use cortex_domain::event::event_types;
use cortex_domain::github::GitHubLinkRepository;
use cortex_domain::handoff::OutputSealer;
use cortex_domain::hook::HookCatalog;
use cortex_domain::ids::{CorrelationId, EventId};
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::local_repository::LocalRepositoryPort;
use cortex_domain::oauth::OAuthStore;
use cortex_domain::orchestrator::Orchestrator;
use cortex_domain::permission::{Action, ActionClass, Decision, PermissionCheck};
use cortex_domain::ports::{
    ClockPort, CollaborationAssets, CollaborationRepository, ConversationRepository, EventBusPort,
    FilesystemPort, IdPort, JitterPort, LogLevel, LogPort, LogRecord, MessageRepository,
    ModelRouterPort, ObjectiveRepository, PlannerPort, ProcessPort, ProjectContextRepository,
    ProjectRepository, ProjectScannerPort, ProposalRepository, RuntimeRegistryPort, SecretPort,
    SettingsRepository, SetupRecordRepository, SkillApprovalRepository, SkillSourcePort,
    TranscriptStore, VerificationCommandPort,
};
use cortex_domain::redaction::Redactor;
use cortex_domain::session::SessionRegistry;
use cortex_domain::setup::CommandPort;
use cortex_domain::snapshot::SnapshotPort;
use cortex_domain::verification::VerificationSpec;
use cortex_domain::workspace::WorkspacePort;
use serde_json::{Value, json};

use crate::approvals::{Approvals, ApprovalsDeps};
use crate::collaboration::Collaborators;
use crate::credentials::{LogThrottle, SessionCredentials};
use crate::events::AgentEventFeed;
use crate::feed::DelegationFeed;
use crate::hooks::Hooks;
use crate::idle::IdleMonitor;
use crate::messages::InboxNotifier;
use crate::model_routing::ModelRouting;
use crate::oauth::OAuthState;
use crate::orchestration::{Dispatcher, Orchestration, Signal, TaskFacts};
use crate::runtimes::RuntimeHealthBoard;
use crate::settings::SettingsBoard;
use crate::setup::RuntimeSetupBoard;
use crate::supervisor::Supervisor;
use crate::threads::{Spawn, os_thread};
use crate::verification::Verifications;

mod accounts;
mod agent;
mod approvals;
mod behaviors;
mod browser;
mod code_graph;
mod collaboration;
mod context;
mod conversations;
mod credentials;
mod events;
mod feed;
#[cfg(test)]
mod fixture;
mod flow;
mod github;
mod group;
mod references;
mod hooks;
mod identity;
mod idle;
mod messages;
mod model_routing;
mod oauth;
mod orchestration;
mod ponytail;
mod project;
mod project_context;
mod proposals;
mod recovery;
mod repository_view;
mod runtime;
mod runtime_errors;
mod runtimes;
mod settings;
mod setup;
mod skills;
mod snapshots;
mod supervisor;
mod terminal;
mod threads;
mod usage;
mod verification;

pub use accounts::{ACCOUNT_TICK, AccountsDeps, CliAccountView, CliAccountsView};
pub use agent::{CreateAgentRequest, UpdateAgentRequest};
pub use approvals::{ApprovalState, ApprovalView, DecidedBy};
pub use behaviors::{AgentBehaviors, BehaviorsView, LiveBehaviors};
pub use code_graph::CodeGraphView;
pub use cortex_domain::accounts::{
    Account, AccountDriver, AccountProbe, AccountRepository, AccountSettings, AuthState, Strategy,
};
pub use collaboration::{
    CollaborationView, DelegateRequest, DelegationView, Participant, Peers, Standing,
};
pub use context::{CallContext, Caller, Origin};
pub use conversations::AgentPair;
pub use cortex_domain::agent::{Agent, AgentConfig, AgentFailure, AgentRole, InteractionMode};
pub use cortex_domain::approval::Risk as ApprovalRisk;
pub use cortex_domain::behavior::{
    BehaviorConflict, BehaviorDefinition, EffectiveBehaviors, IdleRelease, IgnoredPermissions,
    InvalidEntry, Level, RetryRule, ReviewRule, Scope as PolicyScope, Sourced,
};
pub use cortex_domain::code_graph::{
    DEFAULT_QUERY_BUDGET, GraphQuestion, GraphState, GraphStatus, MAX_QUERY_BUDGET,
    MAX_QUESTION_CHARS,
};
pub use cortex_domain::collaboration::{
    Delegation, MAX_DELEGATION_DEPTH, MAX_INSTRUCTION_BYTES as MAX_DELEGATION_INSTRUCTION_BYTES,
    MAX_TITLE_CHARS as MAX_DELEGATION_TITLE_CHARS, SKILL_NAME as COLLABORATION_SKILL_NAME,
};
pub use cortex_domain::conversation::Conversation;
pub use cortex_domain::error::{CortexError, ErrorCategory};
pub use cortex_domain::event::{Event, EventSubscriber, Subscription};
pub use cortex_domain::execution::{Execution, ExecutionState};
pub use cortex_domain::flow::{Flow, FlowState, PausePolicy, Reassignment, SHUTDOWN_GRACE_SECS};
pub use cortex_domain::github::{
    GitHubLink, HeadComparison, REVOKE_URL, RemoteBranch, RemoteRepository,
};
pub use cortex_domain::handoff::MAX_OUTPUTS_PER_TASK;
pub use cortex_domain::hook::{HookAction, HookDefinition, HookFilter};
pub use cortex_domain::ids::{
    AgentId, DelegationId, ExecutionId, MessageId, ObjectiveId, ProcessId, ProjectId, ProposalId,
    SessionId, TaskId,
};
pub use cortex_domain::lifecycle::AgentState;
pub use cortex_domain::local_repository::{
    ChangeKind, ChangedFile, CommitSummary, FileDiff, RepositoryChanges,
};
pub use cortex_domain::message::{
    Channel as MessageChannel, DEFAULT_TTL_SECONDS as DEFAULT_MESSAGE_TTL_SECONDS, Inbox,
    MAX_BODY_BYTES as MAX_MESSAGE_BODY_BYTES, MAX_DEDUPE_KEY_CHARS,
    MAX_TTL_SECONDS as MAX_MESSAGE_TTL_SECONDS, Message, MessageKind, MessageState, Posted,
    Recipient as MessageRecipient, Sender as MessageSender, Topic as MessageTopic,
};
pub use cortex_domain::model_routing::{MAX_MODEL_CHARS, ModelDecision, ModelSource};
pub use cortex_domain::oauth::ClientAuthMethod;
pub use cortex_domain::output::{OutputLine, OutputSlice};
pub use cortex_domain::percent::{percent_decode, percent_encode};
pub use cortex_domain::ports::RouterStatus;
pub use cortex_domain::process::{OutputStream, ProcessOwner, ProcessSnapshot, ProcessState};
pub use cortex_domain::project::Project;
pub use cortex_domain::project_context::{
    Confidence, InstructionFile, InstructionFormat, InstructionProblem, InstructionState,
    MAX_DELIVERED_INSTRUCTIONS, MAX_INSTRUCTION_BYTES, MAX_INSTRUCTION_FILES,
    MAX_INSTRUCTION_TOTAL_BYTES, MAX_SCAN_DEPTH, MAX_SCAN_FOLDERS, Repository, RepositoryState,
    RootAccess, SkipReason, Skipped, StackFinding, StackKind, WorkingTree, display_path,
};
pub use cortex_domain::planning::{
    ContextPackage, FileConflict, ObjectiveReport, OpenWork, TaskGraph, TaskReport, Verdict,
};
pub use cortex_domain::proposal::{
    Estimate, MAX_NOTES, MAX_PLAN_BYTES, MAX_PLAN_NOTE_CHARS, MAX_REASON_CHARS, MAX_STRATEGY_CHARS,
    Plan, PlanInput, Proposal, ProposalState, ProposedTask, Resolution, Source as ProposalSource,
    SpecInput, TaskInput, TaskSpec,
};
pub use cortex_domain::routing::{
    Exclusion as RoutingExclusion, ExclusionCode, FallbackChains, RouteChoice, RoutingDecision,
    RoutingMode, RoutingRule, SelectionCode,
};
pub use cortex_domain::runtime::TerminalPrompt;
pub use cortex_domain::secret::Secret;
pub use cortex_domain::settings::CoreSettings;
pub use cortex_domain::skill::{
    ConflictKind, EffectiveSkill, EffectiveSkills, EffectiveStatus, InvalidSkill, SkillConflict,
    SkillDefinition, SkillId, SkillScope, SkillSource, SkillState,
};
pub use cortex_domain::supervision::TIMEOUT_SECS_RANGE;
pub use cortex_domain::task::{
    AttemptOutcome, Cause, FailureClass, KNOWN_REQUIREMENTS, MAX_RETRIES, MAX_TASKS_PER_OBJECTIVE,
    Objective, ObjectiveDraft, ObjectiveStatus, RetryOn, RetryPolicy, Task, TaskPriority,
    TaskResult, TaskState, TaskType,
};
pub use cortex_domain::terminal::{TerminalInfo, TerminalSize, TerminalSlice};
pub use cortex_domain::time::Timestamp;
pub use cortex_domain::verification::{
    Approver, DecisionKind, Evidence, HumanDecision, MAX_NOTE_CHARS, VerificationRecord,
    VerificationStatus, with_rfc3339_timestamps,
};
pub use cortex_domain::work::{AgentWork, StepProgress, WorkPhase, WorkSnapshot, WorkTurn};
pub use cortex_domain::workspace::MAX_PATHS_PER_TASK;
pub use credentials::{LocalTokenStatus, MCP_TOKEN_ENV, MCP_URL_ENV, McpAccess};
pub use events::{AgentChange, AgentEvent, AgentEventSlice};
pub use github::{
    BranchList, ConnectPrompt, GitHubDeps, GitHubPage, GitHubService, GitHubState, GitHubView,
    ProjectGitHub, RemoteCheck, RepositoryList,
};
pub use cortex_domain::identity::{LinkedIdentity, Profile, Provider};
pub use hooks::{HookOutcome, HookRun, HooksView};
pub use identity::{AccountState, AccountView, IdentityDeps, IdentityService};
pub use group::{GroupEntry, GroupRead};
pub use references::{FileMatch, ReferenceEntry};
pub use cortex_domain::group::Reference;
pub use cortex_domain::group::Author as GroupAuthor;
pub use cortex_domain::voice::VoiceClip;
pub use messages::{PostMessageRequest, ReadMessagesRequest};
pub use oauth::{
    AuthorizationDecision, AuthorizationOutcome, AuthorizationRequest, AuthorizationStart,
    ClientAuth, ClientRedirect, ClientRegistration, CodeExchange, ConnectedClient, IssuedTokens,
    PendingAuthorization, RedirectOutcome, RefreshExchange, RegisteredClient, WaitingAuthorization,
};
pub use orchestration::{
    CreateObjectiveRequest, CreateTaskRequest, ObjectiveView, OrchestrationConfig, TaskView,
    Waiting,
};
pub use project_context::{InstructionChoice, InstructionView, ProjectInsights, RuntimeContext};
pub use proposals::{ApprovedProposal, ProposalFilter};
pub use recovery::RecoveryReport;
pub use repository_view::INVALID_LINK;
pub use runtimes::{HealthState, RuntimeHealth, RuntimeView};
pub use settings::SettingsView;
pub use browser::{BrowserInstallTask, BrowserView, IDLE_MINUTES as BROWSER_IDLE_MINUTES};
pub use cortex_domain::browser::{BROWSER_ACTIONS, BrowserSession, MAX_URL_CHARS as MAX_BROWSER_URL_CHARS};
pub use ponytail::{PonytailRuntime, PonytailState, PonytailTask, PonytailView};
pub use setup::{
    InstallOffer, InstallState, InstallTaskView, RuntimeSetupItem, RuntimeSetupView, SetupStatus,
};
pub use skills::{AgentSkills, SkillDecision, SkillView, SkillsView};
pub use snapshots::{RestoredProject, SnapshotView};
pub use cortex_domain::usage::{
    UsageAmount, UsageConsumption, UsageReading, UsageSource, UsageUnavailable, UsageWindow,
};
pub use usage::{AgentsUsage, RuntimeUsage, UsageMonitor, UsageSnapshot, UsageState};

const LIFECYCLE_MODULE: &str = "application.lifecycle";
const API_MODULE: &str = "application.api";
/// Source of the `core.*` events published by the lifecycle.
const CORE_SOURCE: &str = "Core";
/// How long the shutdown waits for a cancelled install job to end.
const SETUP_SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Whether a use case changes persisted state; only those wait for `READY`.
#[derive(Clone, Copy)]
enum Access {
    Read,
    Write,
}

/// What the Cortex API is built over; the composition root provides it.
pub struct ApiDependencies {
    pub log: Arc<dyn LogPort>,
    pub ids: Arc<dyn IdPort>,
    pub clock: Arc<dyn ClockPort>,
    pub filesystem: Arc<dyn FilesystemPort>,
    pub projects: Arc<dyn ProjectRepository>,
    pub agents: Arc<AgentManager>,
    pub sessions: Arc<SessionRegistry>,
    pub runtimes: Arc<dyn RuntimeRegistryPort>,
    /// The Process Manager the runtime adapters launch through.
    pub processes: Arc<dyn ProcessPort>,
    pub events: Arc<dyn EventBusPort>,
    /// Source of the Sessions' credentials.
    pub secrets: Arc<dyn SecretPort>,
    /// What each kind of caller may do (ADR 0008).
    pub permissions: Arc<dyn PermissionCheck>,
    /// The Cortex MCP server; `None` when it is off or did not start, and then
    /// no Session gets a credential.
    pub mcp: Option<McpAccess>,
    /// Durable store of the OAuth clients and refresh tokens of the MCP
    /// endpoint (ADR 0010).
    pub oauth: Arc<dyn OAuthStore>,
    /// Objectives and their Tasks (ADR 0011).
    pub objectives: Arc<dyn ObjectiveRepository>,
    /// The conversations with the orchestrator, the chats of its history.
    pub conversations: Arc<dyn ConversationRepository>,
    pub orchestration: OrchestrationConfig,
    /// The skill folders (ADR 0014).
    pub skill_source: Arc<dyn SkillSourcePort>,
    /// The user's decisions about skills.
    pub skill_approvals: Arc<dyn SkillApprovalRepository>,
    /// Runs the version, sign-in and install commands of runtime setup
    /// (ADR 0015).
    pub commands: Arc<dyn CommandPort>,
    /// Whether the first-run setup was finished.
    pub setup_record: Arc<dyn SetupRecordRepository>,
    /// The hooks of `hooks.json` (TODO 11.1, ADR 0016), valid or not.
    pub hooks: HookCatalog,
    /// The behaviors of `behaviors.json` (TODO 11.3), valid or not.
    pub behaviors: BehaviorCatalog,
    /// Where `behaviors.json` is kept: the Behaviours screen writes it, and
    /// what it writes applies at once.
    pub policy_storage: Arc<dyn cortex_domain::ports::StoragePort>,
    /// Each project's verification, from `config.json` (ADR 0020); a project
    /// without one has its Tasks wait for a person's approval.
    pub verification: HashMap<ProjectId, VerificationSpec>,
    /// Resolves and prepares those commands.
    pub verification_commands: Arc<dyn VerificationCommandPort>,
    /// Turns a goal into a draft of Tasks (F14, ADR 0021).
    pub planner: Arc<dyn PlannerPort>,
    /// The Message Bus's log (ADR 0025).
    pub messages: Arc<dyn MessageRepository>,
    /// The plan proposals (S14, ADR 0031).
    pub proposals: Arc<dyn ProposalRepository>,
    /// Seals the outputs of approved Tasks and checks them for the Tasks that
    /// depend on them (S10, ADR 0026).
    pub sealer: Arc<dyn OutputSealer>,
    /// The worktrees of isolated Tasks and their integration (S11, ADR 0027).
    pub workspaces: Arc<dyn WorkspacePort>,
    /// Spreads the backoff of a retry (S12, ADR 0028).
    pub jitter: Arc<dyn JitterPort>,
    /// The `settings` record: Automatic Decisions and the Default Model
    /// (S13.1, ADR 0030).
    pub settings: Arc<dyn SettingsRepository>,
    /// The local model router; [`cortex_domain::ports::NoRouter`] when none is
    /// configured.
    pub router: Arc<dyn ModelRouterPort>,
    /// Each Agent's console output kept between runs (QA-002);
    /// [`cortex_domain::ports::NoTranscripts`] keeps none.
    pub transcripts: Arc<dyn TranscriptStore>,
    /// Which projects collaborate and the delegations between their Agents
    /// (WIT-22, ADR 0037).
    pub collaboration: Arc<dyn CollaborationRepository>,
    /// The skill of collaboration on disk and the `cortex` command.
    pub collaboration_assets: Arc<dyn CollaborationAssets>,
    /// The compressed copies of a project's folder taken before its sessions
    /// (ADR 0043).
    pub snapshots: Arc<dyn SnapshotPort>,
    /// Looks at a project's folder, read-only (session 04, ADR 0039).
    pub project_scanner: Arc<dyn ProjectScannerPort>,
    /// The user's decisions about the instruction files of each project.
    pub project_context: Arc<dyn ProjectContextRepository>,
    /// The project folder's own Git repository, read-only (session 06, ADR 0041).
    pub local_repository: Arc<dyn LocalRepositoryPort>,
    /// The GitHub repository and branch each project follows.
    pub github_links: Arc<dyn GitHubLinkRepository>,
    /// Sums what the turns of the Agents used, per runtime (ADR 0047).
    pub usage: Arc<UsageMonitor>,
    /// Graphify: the code graph of each project (WIT-58, ADR 0057).
    pub code_graph: Arc<dyn cortex_domain::code_graph::CodeGraphPort>,
    /// Ponytail's state on this machine (WIT-59, ADR 0058).
    pub ponytail: Arc<dyn cortex_domain::ponytail::PonytailPort>,
    /// The Obscura browser and its sessions (WIT-59, ADR 0058).
    pub browser: Arc<dyn cortex_domain::browser::BrowserPort>,
    /// The accounts of Claude Code and Codex (WIT-60, ADR 0059).
    pub accounts: AccountsDeps,
}

/// Façade of the Core: owns the Core lifecycle phase and the Project, Agent
/// and runtime use cases. Every use case runs under its own correlation id.
pub struct CortexApi {
    admission: Mutex<Admission>,
    /// Notified when the last use case in flight finishes.
    idle: Condvar,
    log: Arc<dyn LogPort>,
    ids: Arc<dyn IdPort>,
    clock: Arc<dyn ClockPort>,
    filesystem: Arc<dyn FilesystemPort>,
    projects: Arc<dyn ProjectRepository>,
    agents: Arc<AgentManager>,
    sessions: Arc<SessionRegistry>,
    runtimes: Arc<dyn RuntimeRegistryPort>,
    processes: Arc<dyn ProcessPort>,
    events: Arc<dyn EventBusPort>,
    secrets: Arc<dyn SecretPort>,
    permissions: Arc<dyn PermissionCheck>,
    mcp: Option<McpAccess>,
    oauth_store: Arc<dyn OAuthStore>,
    oauth: OAuthState,
    credentials: SessionCredentials,
    refused_credentials: LogThrottle,
    /// Throttles the records of anonymous OAuth registrations.
    registrations_logged: LogThrottle,
    agent_events: Arc<AgentEventFeed>,
    /// Keeps `agent_events` fed for the life of the API.
    _agent_events_feed: Subscription,
    /// Keeps the delegations in the Agents' console feed (WIT-30).
    _delegation_feed: Subscription,
    runtime_health: Arc<RuntimeHealthBoard>,
    /// Starts the threads of the shutdown's runtime stops; tests replace it
    /// with one the OS refuses.
    stop_spawn: Mutex<Spawn>,
    /// How long a stop waits for the owner of a session to finish it; tests
    /// shorten it.
    stop_wait: Mutex<Duration>,
    /// Owner of the Task Lifecycle (ADR 0011) and of the ceilings of running
    /// Tasks (ADR 0024).
    orchestrator: Arc<Orchestrator>,
    conversations: Arc<dyn ConversationRepository>,
    /// Serializes the writes that start a conversation, so two calls do not
    /// both create the current one.
    conversation_writer: Mutex<()>,
    /// Hands `READY` Tasks to `READY` Agents while the Core is `READY`.
    dispatcher: Dispatcher,
    /// Keeps the facts that end attempts reaching the Orchestrator.
    _task_facts: Subscription,
    skill_source: Arc<dyn SkillSourcePort>,
    skill_approvals: Arc<dyn SkillApprovalRepository>,
    /// Owner of the runtime setup checks and install job (ADR 0015).
    runtime_setup: Arc<RuntimeSetupBoard>,
    setup_record: Arc<dyn SetupRecordRepository>,
    /// The policies of `behaviors.json`, read by the use cases they affect.
    behaviors: Arc<LiveBehaviors>,
    policy_storage: Arc<dyn cortex_domain::ports::StoragePort>,
    /// Keeps the hooks fed with events for the life of the API.
    _hook_trigger: Subscription,
    /// Runs the hooks while the Core is `READY` (ADR 0016).
    hooks: Hooks,
    /// Keeps the idle monitor woken when an Agent becomes `READY`.
    _idle_wake: Subscription,
    /// Releases idle `READY` Agents while the Core is `READY` (TODO 11.5).
    idle_monitor: IdleMonitor,
    /// The verifications of attempts (ADR 0020), shared with the facts.
    verifications: Arc<Verifications>,
    verification_commands: Arc<dyn VerificationCommandPort>,
    planner: Arc<dyn PlannerPort>,
    /// The Message Bus's log (ADR 0025) and the lock of its writes.
    messages: Arc<dyn MessageRepository>,
    message_writer: Mutex<()>,
    /// The plan proposals and the lock of their writes (ADR 0031).
    proposals: Arc<dyn ProposalRepository>,
    proposal_writer: Mutex<()>,
    /// Tells an Agent of its waiting messages in the turns it is given.
    notifier: Arc<InboxNotifier>,
    workspaces: Arc<dyn WorkspacePort>,
    /// Keeps the Supervisor woken when a Task starts.
    _supervisor_wake: Subscription,
    /// Ends Executions past their deadline or without their heartbeat while
    /// the Core is `READY` (S12, ADR 0028).
    supervisor: Supervisor,
    /// The settings in effect (S13.1, ADR 0030).
    settings: Arc<SettingsBoard>,
    router: Arc<dyn ModelRouterPort>,
    /// The tool permission requests of the running turns.
    pub(crate) approvals: Arc<Approvals>,
    transcripts: Arc<dyn TranscriptStore>,
    /// Which projects collaborate and the delegations, and the lock of their
    /// writes (WIT-22, ADR 0037).
    collaboration: Arc<dyn CollaborationRepository>,
    collaboration_writer: Mutex<()>,
    collaboration_assets: Arc<dyn CollaborationAssets>,
    snapshots: Arc<dyn SnapshotPort>,
    project_scanner: Arc<dyn ProjectScannerPort>,
    project_context: Arc<dyn ProjectContextRepository>,
    local_repository: Arc<dyn LocalRepositoryPort>,
    github_links: Arc<dyn GitHubLinkRepository>,
    /// Sums what the turns of the Agents used (ADR 0047).
    usage: Arc<UsageMonitor>,
    /// Keeps the collaboration engine woken by what it reacts to.
    _collaboration_wake: Subscription,
    /// Delivers the outcomes of delegations and wakes idle Agents while the
    /// Core is `READY`.
    collaborators: Collaborators,
    /// Updates the code graphs in the background, one project at a time.
    code_graphs: Arc<code_graph::CodeGraphs>,
    /// Asks for a graph update when an Objective ends or a Session closes.
    _graph_trigger: Subscription,
    /// Ponytail's page and installs (WIT-59).
    ponytails: ponytail::Ponytails,
    /// Obscura's install and sessions (WIT-59).
    browsers: browser::Browsers,
    /// The accounts and which one each session runs on (WIT-60).
    accounts: Arc<accounts::Accounts>,
    /// Keeps the account thread woken when an Agent becomes `READY`.
    _account_wake: Subscription,
    /// Reads quotas and moves idle Agents while the Core is `READY`.
    account_monitor: accounts::AccountMonitor,
}

impl CortexApi {
    /// Creates the API in `STARTING`; the composition root advances it. The
    /// API is shared: the hooks and the idle monitor run use cases on it from
    /// their own threads.
    pub fn new(deps: ApiDependencies) -> Arc<Self> {
        Arc::new_cyclic(|me| Self::build(deps, me))
    }

    fn build(deps: ApiDependencies, me: &Weak<Self>) -> Self {
        report_policies(
            deps.log.as_ref(),
            &CorrelationId::generate(deps.ids.as_ref()),
            &deps.hooks,
            &deps.behaviors,
        );
        let behaviors = Arc::new(LiveBehaviors::new(deps.behaviors));
        let agent_events = Arc::new(AgentEventFeed::starting_at(deps.clock.now()));
        let feed = deps.events.subscribe(agent_events.clone());
        let delegation_feed = deps.events.subscribe(Arc::new(DelegationFeed {
            agents: Arc::clone(&deps.agents),
            sessions: Arc::clone(&deps.sessions),
            transcripts: Arc::clone(&deps.transcripts),
        }));
        let runtime_health = Arc::new(RuntimeHealthBoard::new(
            deps.events.clone(),
            deps.clock.clone(),
            deps.ids.clone(),
            deps.log.clone(),
        ));
        let orchestrator = Arc::new(
            Orchestrator::new(
                deps.objectives,
                deps.events.clone(),
                deps.clock.clone(),
                deps.ids.clone(),
            )
            .with_limits(deps.orchestration.limits)
            .with_sealer(Arc::clone(&deps.sealer))
            .with_jitter(Arc::clone(&deps.jitter)),
        );
        let settings = Arc::new(SettingsBoard::load(
            deps.settings,
            deps.log.as_ref(),
            &CorrelationId::generate(deps.ids.as_ref()),
        ));
        let models = Arc::new(ModelRouting {
            router: Arc::clone(&deps.router),
            settings: Arc::clone(&settings),
            clock: Arc::clone(&deps.clock),
            log: Arc::clone(&deps.log),
            api: me.clone(),
        });
        let approvals = Approvals::new(ApprovalsDeps {
            agents: Arc::clone(&deps.agents),
            projects: Arc::clone(&deps.projects),
            sessions: Arc::clone(&deps.sessions),
            events: Arc::clone(&deps.events),
            ids: Arc::clone(&deps.ids),
            clock: Arc::clone(&deps.clock),
            log: Arc::clone(&deps.log),
            api: me.clone(),
        });
        let verifications = Arc::new(Verifications::new(deps.verification, me.clone(), os_thread));
        let notifier = Arc::new(InboxNotifier::new(
            deps.mcp.as_ref().map(|_| Arc::clone(&deps.messages)),
            deps.clock.clone(),
            deps.log.clone(),
        ));
        let accounts = Arc::new(accounts::Accounts::new(
            deps.accounts.repository,
            deps.accounts.drivers,
            deps.accounts.root,
        ));
        let account_monitor =
            accounts::AccountMonitor::start(deps.accounts.tick, me.clone(), deps.log.clone());
        let account_wake = deps.events.subscribe(Arc::new(account_monitor.waker()));
        let orchestration = Arc::new(Orchestration {
            accounts: Arc::clone(&accounts),
            orchestrator: Arc::clone(&orchestrator),
            agents: Arc::clone(&deps.agents),
            sessions: Arc::clone(&deps.sessions),
            runtimes: Arc::clone(&deps.runtimes),
            clock: Arc::clone(&deps.clock),
            ids: Arc::clone(&deps.ids),
            log: Arc::clone(&deps.log),
            claiming: Mutex::new(()),
            signal: Arc::new(Signal::new()),
            behaviors: Arc::clone(&behaviors),
            health: Arc::clone(&runtime_health),
            verifications: Arc::clone(&verifications),
            notifier: Arc::clone(&notifier),
            sealer: Arc::clone(&deps.sealer),
            projects: Arc::clone(&deps.projects),
            workspaces: Arc::clone(&deps.workspaces),
            models,
            transcripts: Arc::clone(&deps.transcripts),
            api: me.clone(),
        });
        let task_facts = deps
            .events
            .subscribe(Arc::new(TaskFacts(Arc::clone(&orchestration))));
        let dispatcher = Dispatcher::start(orchestration);
        let runtime_setup = Arc::new(RuntimeSetupBoard::new(
            deps.commands,
            Arc::clone(&deps.runtimes),
            deps.clock.clone(),
            deps.ids.clone(),
            deps.log.clone(),
        ));
        let hooks = Hooks::start(
            deps.hooks,
            me.clone(),
            deps.events.clone(),
            deps.log.clone(),
            deps.ids.clone(),
            deps.clock.clone(),
        );
        let hook_trigger = deps.events.subscribe(Arc::new(hooks.trigger()));
        // shortcut: an idle behavior added later on the Behaviours screen needs a restart to start the monitor.
        let idle_enabled = behaviors
            .current()
            .behaviors()
            .iter()
            .any(|behavior| behavior.enabled() && behavior.idle().is_some());
        let idle_monitor =
            IdleMonitor::start(idle_enabled, me.clone(), deps.log.clone(), deps.ids.clone());
        let idle_wake = deps.events.subscribe(Arc::new(idle_monitor.waker()));
        let supervisor = Supervisor::start(me.clone(), deps.log.clone(), deps.ids.clone());
        let supervisor_wake = deps.events.subscribe(Arc::new(supervisor.waker()));
        let collaborators = Collaborators::start(me.clone(), deps.log.clone(), deps.ids.clone());
        let collaboration_wake = deps.events.subscribe(Arc::new(collaborators.waker()));
        let code_graphs = code_graph::CodeGraphs::start(Arc::clone(&deps.code_graph), me.clone());
        let graph_trigger = deps
            .events
            .subscribe(Arc::new(code_graph::GraphTrigger(me.clone())));
        Self {
            admission: Mutex::new(Admission {
                phase: CorePhase::Starting,
                in_flight: 0,
            }),
            idle: Condvar::new(),
            log: deps.log,
            ids: deps.ids,
            clock: deps.clock,
            filesystem: deps.filesystem,
            projects: deps.projects,
            agents: deps.agents,
            sessions: deps.sessions,
            runtimes: deps.runtimes,
            processes: deps.processes,
            events: deps.events,
            secrets: deps.secrets,
            permissions: deps.permissions,
            mcp: deps.mcp,
            oauth_store: deps.oauth,
            oauth: OAuthState::default(),
            credentials: SessionCredentials::default(),
            refused_credentials: LogThrottle::default(),
            registrations_logged: LogThrottle::default(),
            agent_events,
            _agent_events_feed: feed,
            _delegation_feed: delegation_feed,
            runtime_health,
            stop_spawn: Mutex::new(os_thread),
            stop_wait: Mutex::new(runtime::SESSIONS_END_TIMEOUT),
            orchestrator,
            conversations: deps.conversations,
            conversation_writer: Mutex::new(()),
            dispatcher,
            _task_facts: task_facts,
            skill_source: deps.skill_source,
            skill_approvals: deps.skill_approvals,
            runtime_setup,
            setup_record: deps.setup_record,
            behaviors,
            policy_storage: deps.policy_storage,
            _hook_trigger: hook_trigger,
            hooks,
            _idle_wake: idle_wake,
            idle_monitor,
            verifications,
            verification_commands: deps.verification_commands,
            planner: deps.planner,
            messages: deps.messages,
            message_writer: Mutex::new(()),
            proposals: deps.proposals,
            proposal_writer: Mutex::new(()),
            notifier,
            workspaces: deps.workspaces,
            _supervisor_wake: supervisor_wake,
            supervisor,
            settings,
            router: deps.router,
            approvals,
            transcripts: deps.transcripts,
            collaboration: deps.collaboration,
            collaboration_writer: Mutex::new(()),
            collaboration_assets: deps.collaboration_assets,
            snapshots: deps.snapshots,
            project_scanner: deps.project_scanner,
            project_context: deps.project_context,
            local_repository: deps.local_repository,
            github_links: deps.github_links,
            usage: deps.usage,
            _collaboration_wake: collaboration_wake,
            collaborators,
            code_graphs,
            _graph_trigger: graph_trigger,
            ponytails: ponytail::Ponytails::new(deps.ponytail),
            browsers: browser::Browsers::new(deps.browser),
            accounts,
            _account_wake: account_wake,
            account_monitor,
        }
    }

    pub fn phase(&self) -> CorePhase {
        self.admission().phase
    }

    /// Moves the Core lifecycle to `next`, logs the transition and publishes
    /// `core.ready` or `core.shutdown_started` for the phases they announce.
    /// An invalid transition is rejected and leaves the phase unchanged.
    ///
    /// `DRAINING → STOPPED` first waits for every use case already admitted,
    /// so none of them runs after the composition root releases the data
    /// directory (I-L3). Calling it from inside a use case or an event
    /// subscriber therefore never returns.
    ///
    /// The dispatcher of Tasks follows the phase: it starts handing Tasks to
    /// Agents at `READY`, stops at `DRAINING` (once its round in progress is
    /// over) and its thread ends before `STOPPED`. So do the hooks (events
    /// published before `READY` or after `DRAINING` trigger none), the idle
    /// monitor and the Supervisor.
    pub fn advance_lifecycle(
        &self,
        next: CorePhase,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if next == CorePhase::Stopped && self.phase() == CorePhase::Draining {
            // The stops of the drain cancelled them; what is left dies with
            // the Job when Cortex exits (ADR 0020).
            self.verifications.wait_empty(SETUP_SHUTDOWN_GRACE);
            // A planning in flight would hold the wait below for minutes.
            self.planner.stop();
            self.dispatcher.stop();
            self.hooks.stop();
            self.idle_monitor.stop();
            self.supervisor.stop();
            self.collaborators.stop();
            self.account_monitor.stop();
            self.code_graphs.stop(self);
        }
        let mut admission = self.admission();
        if admission.phase == CorePhase::Draining && next == CorePhase::Stopped {
            admission = self
                .idle
                .wait_while(admission, |admission| admission.in_flight > 0)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let previous = admission.phase;
        admission.phase = previous
            .transition_to(next)
            .map_err(|transition| transition.into_internal_error(correlation_id))?;
        self.log.log(
            LogRecord::new(
                LogLevel::Info,
                LIFECYCLE_MODULE,
                phase_event(next),
                correlation_id,
            )
            .field("from", previous.as_str())
            .field("to", next.as_str()),
        );
        // Subscribers run on this thread and may call the API, which takes
        // the admission lock.
        drop(admission);
        match next {
            CorePhase::Ready => {
                self.dispatcher.resume();
                self.hooks.resume();
                self.idle_monitor.resume();
                self.supervisor.resume();
                self.collaborators.resume();
                self.account_monitor.resume();
                self.code_graphs.resume();
            }
            CorePhase::Draining => {
                self.verifications.stop_accepting();
                self.dispatcher.pause();
                self.hooks.pause();
                self.idle_monitor.pause();
                self.supervisor.pause();
                self.collaborators.pause();
                self.account_monitor.pause();
                // A Graphify process must not outlive the Core.
                self.code_graphs.pause();
                // An installer must not outlive the Core.
                self.runtime_setup.shut_down(SETUP_SHUTDOWN_GRACE);
                // Nor a browser session (WIT-59).
                self.browsers.port.close_all(correlation_id);
            }
            CorePhase::Starting | CorePhase::Stopped => {}
        }
        let announced = match next {
            CorePhase::Ready => Some(event_types::CORE_READY),
            CorePhase::Draining => Some(event_types::CORE_SHUTDOWN_STARTED),
            CorePhase::Starting | CorePhase::Stopped => None,
        };
        if let Some(event_type) = announced {
            self.publish(
                event_type,
                CORE_SOURCE,
                correlation_id,
                json!({ "from": previous.as_str(), "to": next.as_str() }),
            );
        }
        Ok(())
    }

    /// Surfaces cannot import the Domain, so this is how they listen to
    /// events. Dropping the returned handle stops the delivery of events
    /// published afterwards; one whose delivery already started on another
    /// thread may still reach the subscriber. A subscriber runs inside the
    /// command that published the event: it must not stop the Agent whose
    /// start is publishing (the stop would wait for that start) nor shut the
    /// Core down.
    pub fn subscribe_events(&self, subscriber: Arc<dyn EventSubscriber>) -> Subscription {
        self.events.subscribe(subscriber)
    }

    /// Runs one use case under a fresh correlation id (Plan §18.8) and logs
    /// its failure once, here at the boundary: `Warn` for errors the user can
    /// fix, `Error` for the rest. A `Write` use case is refused with
    /// `core.not_ready` unless the Core is `READY` (Plan §6.6); once it is
    /// `STOPPED` every use case is refused, without logging, because the data
    /// directory may already belong to another instance.
    fn run_use_case<T>(
        &self,
        operation: &'static str,
        access: Access,
        body: impl FnOnce(&CorrelationId) -> Result<T, CortexError>,
    ) -> Result<T, CortexError> {
        self.admit(access, body, |error| {
            self.log_failure(operation, error, Origin::Desktop, None);
        })
    }

    /// Runs the use case `action` for `context` (ADR 0008): admitted like any
    /// use case (`Read` for read actions, `Write` for the others), then
    /// authorized by the `PermissionCheck` port, then run. Every surface
    /// reaches the use cases it shares through here, the desktop included, so
    /// none of them decides what a caller may do.
    fn run_use_case_as<T>(
        &self,
        context: &CallContext,
        action: Action,
        body: impl FnOnce(&CorrelationId) -> Result<T, CortexError>,
    ) -> Result<T, CortexError> {
        let access = match action.class() {
            ActionClass::Read => Access::Read,
            ActionClass::Write | ActionClass::Control => Access::Write,
        };
        self.admit(
            access,
            |correlation_id| {
                self.authorize(context, action, correlation_id)?;
                body(correlation_id)
            },
            |error| {
                self.log_failure(
                    action.as_str(),
                    error,
                    context.origin(),
                    Some(context.caller()),
                );
            },
        )
    }

    /// Admits the use case for `access` and runs it; `log` reports its
    /// failure, unless the Core was `STOPPED` and refused it at the door.
    fn admit<T>(
        &self,
        access: Access,
        body: impl FnOnce(&CorrelationId) -> Result<T, CortexError>,
        log: impl FnOnce(&CortexError),
    ) -> Result<T, CortexError> {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        let (_in_flight, phase) = self.enter(&correlation_id)?;
        let admitted = match (access, phase) {
            (Access::Read, _) | (Access::Write, CorePhase::Ready) => Ok(()),
            (Access::Write, phase) => Err(not_ready(phase, &correlation_id)),
        };
        admitted
            .and_then(|()| body(&correlation_id))
            .inspect_err(log)
    }

    /// A denial is the use case's error (`permission.denied`), logged like any
    /// failure; a write or control action an external surface was allowed is
    /// recorded as `permission.granted`.
    fn authorize(
        &self,
        context: &CallContext,
        action: Action,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let caller = context.caller();
        match self.permissions.check(context.kind(), action) {
            Decision::Deny => Err(permission_denied(context, action, correlation_id)),
            Decision::Allow => {
                if context.origin() != Origin::Desktop && action.class() != ActionClass::Read {
                    self.log.log(
                        LogRecord::new(
                            LogLevel::Info,
                            API_MODULE,
                            "permission.granted",
                            correlation_id,
                        )
                        .field("operation", action.as_str())
                        .field("class", action.class().as_str())
                        .field("origin", context.origin().as_str())
                        .field("caller", caller.describe()),
                    );
                }
                Ok(())
            }
        }
    }

    /// Counts the caller as a use case in flight, which keeps the Core from
    /// reaching `STOPPED` until the returned guard is dropped, and returns the
    /// phase it was admitted in.
    fn enter(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<(InFlight<'_>, CorePhase), CortexError> {
        let mut admission = self.admission();
        if admission.phase == CorePhase::Stopped {
            return Err(not_ready(CorePhase::Stopped, correlation_id));
        }
        admission.in_flight += 1;
        Ok((InFlight(self), admission.phase))
    }

    fn publish(
        &self,
        event_type: &'static str,
        source: &'static str,
        correlation_id: &CorrelationId,
        payload: Value,
    ) {
        self.events.publish(Event {
            event_id: EventId::generate(self.ids.as_ref()),
            event_type,
            timestamp: self.clock.now(),
            source,
            correlation_id: correlation_id.clone(),
            payload,
        });
    }

    /// Redacts every secret value Cortex knows (the verification's, the
    /// Sessions' credentials, the MCP user token) and the token shapes.
    fn redactor(&self) -> Redactor {
        let mut secrets: Vec<String> = self
            .verification_commands
            .secret_values()
            .iter()
            .map(|secret| secret.expose().to_owned())
            .collect();
        secrets.extend(self.credentials.values());
        if let Some(mcp) = &self.mcp {
            secrets.push(mcp.user_token_value());
        }
        Redactor::new(secrets)
    }

    /// A failure from a surface other than the desktop also names the surface
    /// and, once known, the caller; the desktop's records keep their shape.
    fn log_failure(
        &self,
        operation: &'static str,
        error: &CortexError,
        origin: Origin,
        caller: Option<&Caller>,
    ) {
        self.log
            .log(failure_record(operation, error, origin, caller));
    }

    fn admission(&self) -> MutexGuard<'_, Admission> {
        self.admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Records what the boot read of `hooks.json` and `behaviors.json` (ADR
/// 0016): every invalid entry, every ignored permission request (never
/// applied, I-S3), and every required review, declared until S19 applies it.
fn report_policies(
    log: &dyn LogPort,
    correlation_id: &CorrelationId,
    hooks: &HookCatalog,
    behaviors: &BehaviorCatalog,
) {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let nothing = hooks.hooks().is_empty()
        && hooks.invalid().is_empty()
        && behaviors.behaviors().is_empty()
        && behaviors.invalid().is_empty()
        && behaviors.ignored_permissions().is_empty();
    if nothing {
        return;
    }
    log.log(
        LogRecord::new(
            LogLevel::Info,
            LIFECYCLE_MODULE,
            "policies.loaded",
            correlation_id,
        )
        .field("hooks", count(hooks.hooks().len()))
        .field("invalid_hooks", count(hooks.invalid().len()))
        .field("behaviors", count(behaviors.behaviors().len()))
        .field("invalid_behaviors", count(behaviors.invalid().len())),
    );
    for (event, invalid) in [
        ("hook.invalid", hooks.invalid()),
        ("behavior.invalid", behaviors.invalid()),
    ] {
        for entry in invalid {
            let mut record =
                LogRecord::new(LogLevel::Warn, LIFECYCLE_MODULE, event, correlation_id)
                    .field("problem", entry.problem.as_str());
            if let Some(index) = entry.index {
                record = record.field("index", count(index));
            }
            if let Some(name) = &entry.name {
                record = record.field("name", name.as_str());
            }
            log.log(record);
        }
    }
    for ignored in behaviors.ignored_permissions() {
        log.log(
            LogRecord::new(
                LogLevel::Warn,
                LIFECYCLE_MODULE,
                "behavior.permission_ignored",
                correlation_id,
            )
            .field("index", count(ignored.index))
            .field("name", ignored.behavior.clone().unwrap_or_default())
            .field("requested", ignored.requested.join(","))
            .field("critical", ignored.critical.join(","))
            .field(
                "message",
                "A behavior grants no permission; this request was ignored.",
            ),
        );
    }
    for conflict in behaviors.conflicts() {
        log.log(
            LogRecord::new(LogLevel::Warn, LIFECYCLE_MODULE, "behavior.conflict", correlation_id)
                .field("field", conflict.field.as_str())
                .field("level", conflict.level.as_str())
                .field("behaviors", conflict.behaviors.join(","))
                .field(
                    "message",
                    "Behaviors of one scope set different values: neither applies, the level below decides.",
                ),
        );
    }
    for name in behaviors.requiring_review() {
        log.log(
            LogRecord::new(
                LogLevel::Warn,
                LIFECYCLE_MODULE,
                "behavior.review_not_enforced",
                correlation_id,
            )
            .field("name", name)
            .field(
                "message",
                "Review is declared but not applied until tasks can be REVIEWING (TODO S19).",
            ),
        );
    }
}

/// The `api.command_failed` record of a use case.
fn failure_record(
    operation: &str,
    error: &CortexError,
    origin: Origin,
    caller: Option<&Caller>,
) -> LogRecord {
    let level = match error.category() {
        ErrorCategory::User => LogLevel::Warn,
        ErrorCategory::Integration | ErrorCategory::Internal => LogLevel::Error,
    };
    let mut record = LogRecord::new(
        level,
        API_MODULE,
        "api.command_failed",
        error.correlation_id(),
    )
    .field("operation", operation)
    .field("code", error.code())
    .field("message", error.message());
    let mut causes = Vec::new();
    let mut cause = error.source();
    while let Some(current) = cause {
        causes.push(current.to_string());
        cause = current.source();
    }
    if !causes.is_empty() {
        record = record.field("cause", causes.join(": "));
    }
    if origin != Origin::Desktop {
        record = record.field("origin", origin.as_str());
        if let Some(caller) = caller {
            record = record.field("caller", caller.describe());
        }
    }
    record
}

/// The Core phase and how many use cases were admitted and have not finished.
struct Admission {
    phase: CorePhase,
    in_flight: usize,
}

/// A use case in flight; dropping it, also while unwinding, counts it out.
struct InFlight<'a>(&'a CortexApi);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        let mut admission = self.0.admission();
        admission.in_flight -= 1;
        if admission.in_flight == 0 {
            self.0.idle.notify_all();
        }
    }
}

fn not_ready(phase: CorePhase, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "core.not_ready",
        ErrorCategory::User,
        format!(
            "The Core is {} and does not accept commands",
            phase.as_str()
        ),
        correlation_id,
    )
    .with_remediation("The Core is starting or shutting down; retry once it is running.")
}

fn permission_denied(
    context: &CallContext,
    action: Action,
    correlation_id: &CorrelationId,
) -> CortexError {
    let caller = context.caller();
    // An Agent is told to ask the user, never where a stronger credential is.
    let (who, remediation) = match caller {
        Caller::User => (
            "The user".to_owned(),
            "The permission policy denies this action to every caller.",
        ),
        Caller::Agent { agent_id, .. } if context.is_orchestrator() => (
            format!("Orchestrator {agent_id}"),
            "An orchestrator only reads, creates, configures and starts worker agents and \
             exchanges messages. Ask a worker agent, or the user, to do this.",
        ),
        Caller::Agent { agent_id, .. } => (
            format!("Agent {agent_id}"),
            "Only the user may do this: ask them to do it in Cortex.",
        ),
        Caller::Client { client_id } => (
            format!("Client {client_id}"),
            "The permission policy denies this action to this client.",
        ),
        Caller::Hook { .. } => (
            format!("Hook {}", caller.describe().trim_start_matches("hook:")),
            "A hook may only read, send a message or create a task (TODO 11.4).",
        ),
    };
    CortexError::new(
        "permission.denied",
        ErrorCategory::User,
        format!(
            "{who} may not {} (a {} action)",
            action.as_str(),
            action.class().as_str()
        ),
        correlation_id,
    )
    .with_remediation(remediation)
}

fn phase_event(phase: CorePhase) -> &'static str {
    match phase {
        CorePhase::Starting => "core.starting",
        CorePhase::Ready => event_types::CORE_READY,
        CorePhase::Draining => "core.draining",
        CorePhase::Stopped => "core.stopped",
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cortex_domain::agent::AgentDraft;
    use cortex_domain::error::InvalidStateTransition;
    use cortex_domain::ids::RuntimeId;
    use cortex_domain::name::DisplayName;
    use cortex_domain::ports::LogValue;
    use cortex_domain::testing::SequentialIds;
    use cortex_domain::time::Timestamp;

    use super::fixture::{Fixture, RUNTIME};
    use super::*;

    struct FixedId(&'static str);

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            self.0.to_owned()
        }
    }

    #[test]
    fn walks_the_lifecycle_and_logs_each_transition_with_its_correlation_id() {
        let Fixture { api, log, .. } = Fixture::starting();
        let startup = CorrelationId::generate(&FixedId("startup"));
        let shutdown = CorrelationId::generate(&FixedId("shutdown"));

        assert_eq!(api.phase(), CorePhase::Starting);
        api.advance_lifecycle(CorePhase::Ready, &startup).unwrap();
        api.advance_lifecycle(CorePhase::Draining, &shutdown)
            .unwrap();
        api.advance_lifecycle(CorePhase::Stopped, &shutdown)
            .unwrap();
        assert_eq!(api.phase(), CorePhase::Stopped);

        let records = log.records();
        let logged: Vec<_> = records
            .iter()
            .map(|record| (record.event, record.correlation_id.as_str()))
            .collect();
        assert_eq!(
            logged,
            [
                ("core.ready", "startup"),
                ("core.draining", "shutdown"),
                ("core.stopped", "shutdown"),
            ]
        );
        assert_eq!(
            records[0].fields,
            [
                ("from", LogValue::from("STARTING")),
                ("to", LogValue::from("READY")),
            ]
        );
    }

    /// A subscriber of these events may call the API, so they are published
    /// outside the admission lock, after the phase changed.
    #[test]
    fn announces_ready_and_the_start_of_the_shutdown_on_the_event_bus() {
        let Fixture { api, bus, .. } = Fixture::starting();
        let startup = CorrelationId::generate(&FixedId("startup"));
        let shutdown = CorrelationId::generate(&FixedId("shutdown"));

        api.advance_lifecycle(CorePhase::Ready, &startup).unwrap();
        api.advance_lifecycle(CorePhase::Draining, &shutdown)
            .unwrap();
        api.advance_lifecycle(CorePhase::Stopped, &shutdown)
            .unwrap();

        let events = bus.published();
        let announced: Vec<_> = events
            .iter()
            .map(|event| {
                (
                    event.event_type,
                    event.source,
                    event.correlation_id.as_str().to_owned(),
                    event.payload.clone(),
                )
            })
            .collect();
        assert_eq!(
            announced,
            [
                (
                    "core.ready",
                    "Core",
                    "startup".to_owned(),
                    json!({"from": "STARTING", "to": "READY"})
                ),
                (
                    "core.shutdown_started",
                    "Core",
                    "shutdown".to_owned(),
                    json!({"from": "READY", "to": "DRAINING"})
                ),
            ],
            "the catalog has no event for STOPPED"
        );
    }

    #[test]
    fn rejects_an_invalid_transition_without_changing_the_phase() {
        let Fixture { api, log, .. } = Fixture::starting();
        let correlation_id = CorrelationId::generate(&FixedId("startup"));

        let error = api
            .advance_lifecycle(CorePhase::Stopped, &correlation_id)
            .unwrap_err();

        assert_eq!(error.code(), InvalidStateTransition::CODE);
        assert_eq!(error.correlation_id(), &correlation_id);
        assert_eq!(api.phase(), CorePhase::Starting);
        assert!(log.records().is_empty());
    }

    #[test]
    fn logs_a_user_failure_once_at_warn_with_operation_code_and_correlation_id() {
        let fixture = Fixture::new();

        let error = fixture
            .api
            .get_agent(&AgentId::from_string("missing"))
            .unwrap_err();

        let records = fixture.log.failures();
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.level, LogLevel::Warn);
        assert_eq!(record.module, "application.api");
        assert_eq!(record.event, "api.command_failed");
        assert_eq!(&record.correlation_id, error.correlation_id());
        assert_eq!(
            record.fields,
            [
                ("operation", LogValue::from("get_agent")),
                ("code", LogValue::from("agent.not_found")),
                ("message", LogValue::from(error.message())),
            ]
        );
    }

    /// The log is the only place an operator finds what an integration
    /// failure was, so the cause chain goes with it.
    #[test]
    fn logs_a_failure_the_user_cannot_fix_at_error_with_its_cause() {
        let fixture = Fixture::new();
        fixture.projects.fail_writes(true);

        let error = fixture
            .api
            .create_project("Cortex", &fixture.root)
            .unwrap_err();

        assert_eq!(error.category(), ErrorCategory::Integration);
        let records = fixture.log.failures();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].level, LogLevel::Error);
        assert_eq!(
            records[0].fields,
            [
                ("operation", LogValue::from("create_project")),
                ("code", LogValue::from(error.code())),
                ("message", LogValue::from(error.message())),
                ("cause", LogValue::from("disk full")),
            ]
        );
    }

    /// Phases only move forward, so a Core outside `READY` is seeded through
    /// the managers, which do not check the phase.
    fn seeded_fixture_in(phase: CorePhase) -> (Fixture, Project, Agent) {
        let fixture = Fixture::starting();
        let correlation_id = CorrelationId::generate(&SequentialIds::new("seed"));
        let project = Project::new(
            ProjectId::from_string("seed-project"),
            DisplayName::parse("Seed", "name", &correlation_id).unwrap(),
            fixture.root.clone(),
            Timestamp::from_unix_millis(1_000),
        );
        fixture.projects.insert(&project, &correlation_id).unwrap();
        let agent = fixture
            .agents
            .create(
                AgentDraft {
                    display_name: DisplayName::parse("Seed", "display_name", &correlation_id)
                        .unwrap(),
                    project_id: project.project_id().clone(),
                    runtime_id: RuntimeId::parse(RUNTIME, &correlation_id).unwrap(),
                    config: AgentConfig::default(),
                    interaction: InteractionMode::Structured,
                    role: Default::default(),
                },
                &correlation_id,
            )
            .unwrap();
        for next in [CorePhase::Ready, CorePhase::Draining, CorePhase::Stopped] {
            if fixture.api.phase() == phase {
                break;
            }
            fixture
                .api
                .advance_lifecycle(next, &correlation_id)
                .unwrap();
        }
        assert_eq!(fixture.api.phase(), phase);
        (fixture, project, agent)
    }

    #[test]
    fn commands_are_refused_unless_the_core_is_ready_and_reads_keep_working() {
        for phase in [CorePhase::Starting, CorePhase::Draining] {
            let (fixture, project, agent) = seeded_fixture_in(phase);
            let published = fixture.bus.published().len();

            let refused = [
                (
                    "create_project",
                    fixture.api.create_project("Other", &fixture.root).map(drop),
                ),
                (
                    "create_agent",
                    fixture
                        .api
                        .create_agent(CreateAgentRequest {
                            display_name: "Other".to_owned(),
                            project_id: project.project_id().clone(),
                            runtime_id: RUNTIME.to_owned(),
                            config: BTreeMap::new(),
                            interaction: InteractionMode::Structured,
                            role: Default::default(),
                        })
                        .map(drop),
                ),
                (
                    "update_agent_config",
                    fixture
                        .api
                        .update_agent_config(
                            agent.agent_id(),
                            UpdateAgentRequest {
                                display_name: Some("Renamed".to_owned()),
                                config: None,
                                interaction: None,
                                role: None,
                            },
                        )
                        .map(drop),
                ),
                ("remove_agent", fixture.api.remove_agent(agent.agent_id())),
            ];

            let failures = fixture.log.failures();
            assert_eq!(failures.len(), refused.len(), "{phase:?}");
            for ((operation, result), record) in refused.into_iter().zip(&failures) {
                let error = result.unwrap_err();
                assert_eq!(error.code(), "core.not_ready", "{operation} in {phase:?}");
                assert_eq!(error.category(), ErrorCategory::User);
                assert!(error.message().contains(phase.as_str()));
                assert_eq!(
                    error.remediation(),
                    Some("The Core is starting or shutting down; retry once it is running.")
                );
                assert_eq!(record.level, LogLevel::Warn);
                assert_eq!(&record.correlation_id, error.correlation_id());
                assert_eq!(
                    record.fields,
                    [
                        ("operation", LogValue::from(operation)),
                        ("code", LogValue::from("core.not_ready")),
                        ("message", LogValue::from(error.message())),
                    ]
                );
            }
            assert_eq!(fixture.api.list_projects().unwrap(), [project]);
            assert_eq!(
                fixture.api.list_agents().unwrap(),
                std::slice::from_ref(&agent)
            );
            assert_eq!(fixture.api.get_agent(agent.agent_id()).unwrap(), agent);
            assert_eq!(
                fixture.bus.published().len(),
                published,
                "a refused command publishes nothing"
            );
        }
    }

    /// A stopped Core may no longer own its data directory or its log file.
    #[test]
    fn a_stopped_core_refuses_reads_too_without_logging() {
        let (fixture, project, agent) = seeded_fixture_in(CorePhase::Stopped);
        let logged = fixture.log.records().len();

        let refused = [
            fixture.api.list_projects().map(drop).unwrap_err(),
            fixture.api.list_agents().map(drop).unwrap_err(),
            fixture
                .api
                .get_agent(agent.agent_id())
                .map(drop)
                .unwrap_err(),
            fixture
                .api
                .create_project("Other", &fixture.root)
                .map(drop)
                .unwrap_err(),
            fixture.api.remove_agent(agent.agent_id()).unwrap_err(),
        ];

        for error in refused {
            assert_eq!(error.code(), "core.not_ready");
            assert!(error.message().contains("STOPPED"));
        }
        assert_eq!(fixture.log.records().len(), logged);
        let check = CorrelationId::generate(&SequentialIds::new("check"));
        assert_eq!(fixture.projects.list(&check).unwrap(), [project]);
    }
}
