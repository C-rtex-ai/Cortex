//! IPC types of ADR 0004 §"Contrato IPC". They are built from the public
//! accessors of the Application types, never from the Domain's persistence
//! serialization, so the wire format does not follow `agents.json`.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use cortex_application::{AccountSettings, CliAccountView, CliAccountsView};
use cortex_application::{AccountState, AccountView};
use cortex_application::{
    FileMatch, GroupAuthor, GroupEntry, GroupRead, Reference, ReferenceEntry, VoiceClip,
};
use cortex_application::{RestoredProject, SnapshotView};
use cortex_application::{
    Agent, AgentFailure, AgentSkills, AgentWork, ApprovedProposal, AttemptOutcome, Cause,
    ConnectedClient, CortexError, EffectiveSkill, ErrorCategory, Estimate, Event, Execution,
    FailureClass, InteractionMode, InvalidSkill, ObjectiveView, OutputLine, OutputSlice,
    PendingAuthorization, ProcessSnapshot, Project, Proposal, ProposalSource, RuntimeSetupItem,
    RuntimeSetupView, RuntimeView, SkillConflict, SkillId, SkillScope, SkillSource, SkillState,
    SkillView, SkillsView, TaskResult, TaskView, TerminalInfo, TerminalSlice, Waiting,
    with_rfc3339_timestamps,
};
use cortex_application::{
    AgentBehaviors, BehaviorConflict, BehaviorDefinition, BehaviorsView, EffectiveBehaviors,
    FallbackChains, HookAction, HookDefinition, HookOutcome, HookRun, HooksView, IdleRelease,
    IgnoredPermissions, InvalidEntry, PolicyScope, RetryOn, RouteChoice, RoutingDecision,
    RoutingExclusion, RoutingRule, Sourced, TaskType,
};
use cortex_application::{
    AgentsUsage, RuntimeUsage, Timestamp, UsageAmount, UsageConsumption, UsageSnapshot, UsageState,
    UsageWindow,
};
use cortex_application::{
    ApprovalView, CollaborationView, Conversation, DecidedBy, DelegationView, LocalTokenStatus,
    Message, MessageSender, Participant, SettingsView, TerminalPrompt,
};
use cortex_application::{
    BranchList, ChangeKind, CommitSummary, ConnectPrompt, FileDiff, GitHubLink, GitHubState,
    GitHubView, HeadComparison, ProjectGitHub, RemoteCheck, RepositoryChanges, RepositoryList,
};
use cortex_application::{
    InstructionView, MAX_DELIVERED_INSTRUCTIONS, MAX_INSTRUCTION_BYTES, MAX_INSTRUCTION_FILES,
    MAX_SCAN_DEPTH, MAX_SCAN_FOLDERS, ProjectInsights, Repository, RootAccess, Skipped,
    StackFinding, display_path,
};
use serde::Serialize;
use serde_json::Value;

/// A type instead of a string so `ErrorDto` stays under Clippy's limit for an
/// `Err` variant (every command returns it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ErrorCategoryDto {
    User,
    Integration,
    Internal,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorDto {
    pub code: &'static str,
    pub category: ErrorCategoryDto,
    pub message: String,
    pub remediation: Option<String>,
    /// The `source` chain of the error, outermost cause first.
    pub causes: Vec<String>,
    pub correlation_id: String,
}

impl ErrorDto {
    /// A blocking task that did not finish (it panicked, or the async runtime
    /// was shutting down). The failure happened before the Core could hand
    /// back an error, so there is no correlation id to report.
    pub fn task_failed(error: &tauri::Error) -> Self {
        Self {
            code: "ipc.task_failed",
            category: ErrorCategoryDto::Internal,
            message: format!("The command did not finish: {error}"),
            remediation: None,
            causes: Vec::new(),
            correlation_id: String::new(),
        }
    }

    /// An operation of the desktop itself on the OS (the sign-in entry, the
    /// logs folder) that failed; no Core use case ran, so no correlation id.
    pub fn system(code: &'static str, message: String, remediation: &str) -> Self {
        Self {
            code,
            category: ErrorCategoryDto::Integration,
            message,
            remediation: Some(remediation.to_owned()),
            causes: Vec::new(),
            correlation_id: String::new(),
        }
    }

    /// A workspace switch that arrives after the app shut the Core down.
    pub fn closing() -> Self {
        Self {
            code: "workspace.closing",
            category: ErrorCategoryDto::Internal,
            message: "Cortex is closing: the workspace can no longer change".to_owned(),
            remediation: None,
            causes: Vec::new(),
            correlation_id: String::new(),
        }
    }
}

impl From<&CortexError> for ErrorDto {
    fn from(error: &CortexError) -> Self {
        let mut causes = Vec::new();
        let mut cause = error.source();
        while let Some(current) = cause {
            causes.push(current.to_string());
            cause = current.source();
        }
        Self {
            code: error.code(),
            category: match error.category() {
                ErrorCategory::User => ErrorCategoryDto::User,
                ErrorCategory::Integration => ErrorCategoryDto::Integration,
                ErrorCategory::Internal => ErrorCategoryDto::Internal,
            },
            message: error.message().to_owned(),
            remediation: error.remediation().map(str::to_owned),
            causes,
            correlation_id: error.correlation_id().to_string(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct CoreStatusDto {
    pub version: &'static str,
    /// `None` when the Core did not start.
    pub phase: Option<&'static str>,
    pub startup_error: Option<ErrorDto>,
    /// The Core's data directory (the WORKSPACE of the sidebar); `None` when
    /// the Core did not start.
    pub data_dir: Option<String>,
    /// `data_dir` with the user's home directory written as `~`, for display.
    pub data_dir_display: Option<String>,
    /// The MCP server (ADR 0008/0009); `None` when it is off or the Core did
    /// not start.
    pub mcp: Option<McpStatusDto>,
    /// Why the enabled MCP server runs on another port than `mcp.port`, or
    /// not at all (QA B-04); `None` when it runs as configured or is off.
    pub mcp_notice: Option<McpNoticeDto>,
}

#[derive(Debug, Serialize)]
pub struct McpNoticeDto {
    pub code: &'static str,
    pub message: String,
    pub remediation: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct McpStatusDto {
    /// The local endpoint, `http://127.0.0.1:<port>/mcp`.
    pub endpoint: String,
    /// The HTTPS origin configured as `mcp.public_url`; `None` when the server
    /// is reachable only locally.
    pub public_url: Option<String>,
}

/// The workspaces a switch can go back to (ADR 0017).
#[derive(Debug, Serialize)]
pub struct WorkspacesDto {
    /// Most recent first, without the current workspace.
    pub recent: Vec<WorkspaceDto>,
    /// Whether the next start opens the workspace switched to: `false` while
    /// `CORTEX_DATA_DIR` pins the workspace.
    pub remembered: bool,
}

#[derive(Debug, Serialize)]
pub struct WorkspaceDto {
    pub path: String,
    /// `path` with the user's home directory written as `~`.
    pub path_display: String,
}

/// A switch that changed the Core: every view reloads from `status`.
#[derive(Debug, Serialize)]
pub struct WorkspaceSwitchDto {
    pub status: CoreStatusDto,
    /// Why the target does not run: the previous workspace runs again, or no
    /// Core does (`status.startup_error` says why). `None` once switched.
    pub error: Option<ErrorDto>,
}

/// An OAuth authorization request waiting for the user's decision (ADR 0010).
/// `request_id` is the secret that names the request: the window needs it to
/// decide, and nothing may print it, so `Debug` leaves it out. It carries no
/// code to approve with: that one is shown only on the browser page that
/// started the request, and the user types it here.
#[derive(Serialize)]
pub struct PendingAuthorizationDto {
    pub request_id: String,
    pub client_id: String,
    pub client_name: String,
    /// `host[:port]` where the browser returns after the decision.
    pub redirect_host: String,
    pub requested_at: String,
    pub expires_at: String,
}

impl From<&PendingAuthorization> for PendingAuthorizationDto {
    fn from(pending: &PendingAuthorization) -> Self {
        Self {
            request_id: pending.request_id.expose().to_owned(),
            client_id: pending.client_id.clone(),
            client_name: pending.client_name.clone(),
            redirect_host: pending.redirect_host.clone(),
            requested_at: pending.requested_at.to_rfc3339(),
            expires_at: pending.expires_at.to_rfc3339(),
        }
    }
}

impl fmt::Debug for PendingAuthorizationDto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingAuthorizationDto")
            .field("request_id", &"<redacted>")
            .field("client_id", &self.client_id)
            .field("client_name", &self.client_name)
            .field("redirect_host", &self.redirect_host)
            .field("requested_at", &self.requested_at)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Whether local MCP clients may use the user token (SEC-002); never its value.
#[derive(Debug, Serialize)]
pub struct LocalTokenDto {
    pub enabled: bool,
}

impl From<LocalTokenStatus> for LocalTokenDto {
    fn from(status: LocalTokenStatus) -> Self {
        Self {
            enabled: status.enabled,
        }
    }
}

/// A remote MCP client the user approved (ADR 0010).
#[derive(Debug, Serialize)]
pub struct ConnectedClientDto {
    pub client_id: String,
    pub client_name: String,
    /// `host[:port]` of each registered return address.
    pub redirect_hosts: Vec<String>,
    pub authorized_at: String,
}

impl From<&ConnectedClient> for ConnectedClientDto {
    fn from(client: &ConnectedClient) -> Self {
        Self {
            client_id: client.client_id.clone(),
            client_name: client.client_name.clone(),
            redirect_hosts: client.redirect_hosts.clone(),
            authorized_at: client.authorized_at.to_rfc3339(),
        }
    }
}

/// Two Agents that wrote to each other (WIT-58), the latest first.
#[derive(Debug, Serialize)]
pub struct AgentPairDto {
    pub agent_ids: [String; 2],
    pub messages: usize,
    pub last_at: String,
}

impl From<&cortex_application::AgentPair> for AgentPairDto {
    fn from(pair: &cortex_application::AgentPair) -> Self {
        Self {
            agent_ids: [pair.agents.0.to_string(), pair.agents.1.to_string()],
            messages: pair.messages,
            last_at: pair.last_at.to_rfc3339(),
        }
    }
}

/// One message one Agent wrote to another, whole (WIT-58): the DM view.
#[derive(Debug, Serialize)]
pub struct AgentMessageDto {
    pub message_id: String,
    pub sequence: u64,
    pub from_agent_id: String,
    pub to_agent_id: String,
    pub kind: &'static str,
    pub topic: &'static str,
    pub task_id: Option<String>,
    /// `PENDING`, `ACKED` or `EXPIRED`.
    pub state: &'static str,
    pub body: String,
    pub sent_at: String,
}

impl From<&Message> for AgentMessageDto {
    fn from(message: &Message) -> Self {
        let from_agent_id = match message.sender() {
            MessageSender::Agent { agent_id, .. } => agent_id.as_str().to_owned(),
            MessageSender::User | MessageSender::Core => String::new(),
        };
        Self {
            message_id: message.message_id().as_str().to_owned(),
            sequence: message.sequence(),
            from_agent_id,
            to_agent_id: message.reader().as_str().to_owned(),
            kind: message.kind().as_str(),
            topic: message.topic().as_str(),
            task_id: message.task_id().map(|task_id| task_id.as_str().to_owned()),
            state: message.state().as_str(),
            body: message.body().to_owned(),
            sent_at: message.sent_at().to_rfc3339(),
        }
    }
}

/// A project's code graph (WIT-58, ADR 0057), as the Projects page shows it.
#[derive(Debug, Serialize)]
pub struct CodeGraphDto {
    pub project_id: String,
    /// `missing`, `queued`, `running`, `ready`, `failed` or `tool_missing`.
    pub state: &'static str,
    pub reason: Option<String>,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub duration_ms: Option<u64>,
    pub nodes: Option<u64>,
    pub edges: Option<u64>,
    /// What reading the whole project costs in tokens, and one question to the graph on average.
    pub corpus_tokens: Option<u64>,
    pub query_tokens: Option<u64>,
    pub error_code: Option<String>,
    pub error: Option<String>,
}

impl From<&cortex_application::CodeGraphView> for CodeGraphDto {
    fn from(view: &cortex_application::CodeGraphView) -> Self {
        let status = &view.status;
        Self {
            project_id: view.project_id.to_string(),
            state: status.state.as_str(),
            reason: status.reason.clone(),
            updated_at: status.updated_at.map(|at| at.to_rfc3339()),
            started_at: status.started_at.map(|at| at.to_rfc3339()),
            duration_ms: status.duration_ms,
            nodes: status.nodes,
            edges: status.edges,
            corpus_tokens: status.corpus_tokens,
            query_tokens: status.query_tokens,
            error_code: status.error_code.clone(),
            error: status.error.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ProjectDto {
    pub project_id: String,
    pub name: String,
    pub root_path: String,
    pub created_at: String,
}

impl From<&Project> for ProjectDto {
    fn from(project: &Project) -> Self {
        Self {
            project_id: project.project_id().to_string(),
            name: project.name().to_string(),
            root_path: project.root_path().to_string_lossy().into_owned(),
            created_at: project.created_at().to_rfc3339(),
        }
    }
}

/// What the Projects screen shows about one project (session 04, ADR 0039):
/// the folder's access, the repository, the stack with its evidence, the
/// instruction files with the user's decisions, and what the bounded look did
/// not cover.
#[derive(Debug, Serialize)]
pub struct ProjectInsightsDto {
    pub project: ProjectDto,
    /// `readable`, `missing`, `not_a_folder` or `denied`.
    pub access: &'static str,
    /// One line, set exactly while `access` is `denied`.
    pub access_reason: Option<String>,
    pub repository: RepositoryDto,
    pub stack: Vec<StackFindingDto>,
    pub instructions: Vec<InstructionDto>,
    pub skipped: Vec<SkippedDto>,
    /// Why a Task cannot get a worktree of its own here; `null` when it can.
    pub isolation_blocker: Option<&'static str>,
    pub runtimes: Vec<RuntimeContextDto>,
    /// Agents of the project: it cannot be removed while any exists.
    pub agents: u32,
    pub scanned_at: String,
    pub limits: ProjectLimitsDto,
}

/// The limits of the look, so the screen says them without knowing them.
#[derive(Debug, Serialize)]
pub struct ProjectLimitsDto {
    pub scan_depth: usize,
    pub scan_folders: usize,
    pub instruction_files: usize,
    pub instruction_kib: u64,
    pub delivered_instructions: usize,
}

impl From<&ProjectInsights> for ProjectInsightsDto {
    fn from(insights: &ProjectInsights) -> Self {
        let (access, access_reason) = match &insights.access {
            RootAccess::Readable => ("readable", None),
            RootAccess::Missing => ("missing", None),
            RootAccess::NotAFolder => ("not_a_folder", None),
            RootAccess::Denied(reason) => ("denied", Some(reason.clone())),
        };
        Self {
            project: ProjectDto::from(&insights.project),
            access,
            access_reason,
            repository: RepositoryDto::from(&insights.repository),
            stack: insights.stack.iter().map(StackFindingDto::from).collect(),
            instructions: insights
                .instructions
                .iter()
                .map(InstructionDto::from)
                .collect(),
            skipped: insights.skipped.iter().map(SkippedDto::from).collect(),
            isolation_blocker: insights.isolation_blocker,
            runtimes: insights
                .runtimes
                .iter()
                .map(|runtime| RuntimeContextDto {
                    runtime_id: runtime.runtime_id.clone(),
                    name: runtime.name.clone(),
                    takes_instructions: runtime.takes_instructions,
                })
                .collect(),
            agents: insights.agents,
            scanned_at: insights.scanned_at.to_rfc3339(),
            limits: ProjectLimitsDto {
                scan_depth: MAX_SCAN_DEPTH,
                scan_folders: MAX_SCAN_FOLDERS,
                instruction_files: MAX_INSTRUCTION_FILES,
                instruction_kib: MAX_INSTRUCTION_BYTES / 1024,
                delivered_instructions: MAX_DELIVERED_INSTRUCTIONS,
            },
        }
    }
}

/// What Git says about the folder, read-only.
#[derive(Debug, Serialize)]
pub struct RepositoryDto {
    /// `none` (not in a repository), `git_missing`, `unreadable` or `found`.
    pub state: &'static str,
    /// One line, set exactly while `state` is `unreadable`.
    pub reason: Option<String>,
    /// Set while `state` is `found` and `HEAD` is on a branch.
    pub branch: Option<String>,
    pub detached: bool,
    /// The short id of `HEAD`; `null` before the first commit.
    pub head: Option<String>,
    /// The top of the working tree, set exactly while the folder is inside
    /// the repository and not its top.
    pub top_level: Option<String>,
    pub subfolder: bool,
    pub linked_worktree: bool,
    /// Set exactly while `state` is `found`.
    pub changes: Option<WorkingTreeDto>,
}

#[derive(Debug, Serialize)]
pub struct WorkingTreeDto {
    pub staged: u32,
    pub modified: u32,
    pub untracked: u32,
    pub conflicted: u32,
    /// Git's answer was cut: the counts are lower bounds.
    pub partial: bool,
    pub clean: bool,
}

impl From<&Repository> for RepositoryDto {
    fn from(repository: &Repository) -> Self {
        let empty = |state: &'static str, reason: Option<String>| Self {
            state,
            reason,
            branch: None,
            detached: false,
            head: None,
            top_level: None,
            subfolder: false,
            linked_worktree: false,
            changes: None,
        };
        match repository {
            Repository::None => empty("none", None),
            Repository::GitMissing => empty("git_missing", None),
            Repository::Unreadable { reason } => empty("unreadable", Some(reason.clone())),
            Repository::Found(state) => Self {
                state: "found",
                reason: None,
                branch: state.branch.clone(),
                detached: state.detached,
                head: state.head.clone(),
                top_level: state
                    .subfolder
                    .then(|| state.top_level.to_string_lossy().into_owned()),
                subfolder: state.subfolder,
                linked_worktree: state.linked_worktree,
                changes: Some(WorkingTreeDto {
                    staged: state.changes.staged,
                    modified: state.changes.modified,
                    untracked: state.changes.untracked,
                    conflicted: state.changes.conflicted,
                    partial: state.changes.partial,
                    clean: state.changes.is_clean(),
                }),
            },
        }
    }
}

/// A language, framework or tool a manifest or configuration file names.
#[derive(Debug, Serialize)]
pub struct StackFindingDto {
    pub name: String,
    /// `language`, `framework` or `tool`.
    pub kind: &'static str,
    /// `high`, `medium` or `low`.
    pub confidence: &'static str,
    /// The files that say so, relative to the project root.
    pub evidence: Vec<String>,
    pub more_evidence: u32,
}

impl From<&StackFinding> for StackFindingDto {
    fn from(finding: &StackFinding) -> Self {
        Self {
            name: finding.name.clone(),
            kind: finding.kind.as_str(),
            confidence: finding.confidence.as_str(),
            evidence: finding.evidence.clone(),
            more_evidence: finding.more_evidence,
        }
    }
}

/// An instruction file of the project and where it stands. Its text is the
/// project's own, so untrusted: `preview` has secret-shaped values masked and
/// hidden characters removed, and nothing in it is read for directives.
#[derive(Debug, Serialize)]
pub struct InstructionDto {
    /// Relative to the project root, with `/`: the file's identity.
    pub path: String,
    pub format: &'static str,
    pub format_label: &'static str,
    /// The folder the file governs; empty for the whole project.
    pub folder: String,
    pub bytes: u64,
    /// What including approves: `set_project_instruction` gets it back, and
    /// the Core refuses it once the file no longer matches.
    pub fingerprint: String,
    /// The text as the user reviews it: hidden and control characters written
    /// out as `<U+XXXX>`, secret-shaped values masked. `null` when the file
    /// could not be read (see `problem`).
    pub preview: Option<String>,
    /// The text holds something shaped like a secret, masked in `preview`.
    pub secret_like: bool,
    /// The text had hidden, control or direction-changing characters, shown
    /// in `preview` as `<U+XXXX>`.
    pub hidden_characters: bool,
    /// `pending`, `included`, `changed`, `excluded` or `unavailable`.
    pub state: &'static str,
    /// `link`, `unsafe_path`, `too_large`, `over_budget`, `not_text`,
    /// `unreadable`, `looks_secret` or `hidden_characters` (the last two keep
    /// their `preview`: the user may only include what can be seen in full).
    pub problem: Option<&'static str>,
    pub problem_text: Option<String>,
}

impl From<&InstructionView> for InstructionDto {
    fn from(view: &InstructionView) -> Self {
        let file = &view.file;
        Self {
            path: file.path.clone(),
            format: file.format.as_str(),
            format_label: file.format.label(),
            folder: file.folder().to_owned(),
            bytes: file.bytes,
            fingerprint: file.fingerprint.clone(),
            preview: file.preview.clone(),
            secret_like: file.secret_like,
            hidden_characters: file.hidden_characters,
            state: view.state.as_str(),
            problem: file.problem.map(|problem| problem.as_str()),
            problem_text: file.problem.map(|problem| problem.describe()),
        }
    }
}

/// Somewhere the bounded look did not go.
#[derive(Debug, Serialize)]
pub struct SkippedDto {
    /// Relative to the project root; empty for the root.
    pub path: String,
    pub reason: &'static str,
    pub text: String,
}

impl From<&Skipped> for SkippedDto {
    fn from(skipped: &Skipped) -> Self {
        Self {
            path: skipped.path.clone(),
            reason: skipped.reason.as_str(),
            text: skipped.reason.describe(),
        }
    }
}

/// A runtime and whether its Agents are given the included instruction files.
#[derive(Debug, Serialize)]
pub struct RuntimeContextDto {
    pub runtime_id: String,
    pub name: String,
    pub takes_instructions: bool,
}

/// A registered runtime (ADR 0009): what the UI shows for it and what it
/// declares. `health` is the last known state, `unknown` until checked.
#[derive(Debug, Serialize)]
pub struct RuntimeDto {
    pub runtime_id: String,
    pub display_name: String,
    pub model_hint: Option<String>,
    pub capabilities: Vec<&'static str>,
    pub health: &'static str,
}

impl From<&RuntimeView> for RuntimeDto {
    fn from(view: &RuntimeView) -> Self {
        Self {
            runtime_id: view.runtime_id.clone(),
            display_name: view.display_name.clone(),
            model_hint: view.model_hint.clone(),
            capabilities: view.capabilities.clone(),
            health: view.health.state.as_str(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AgentFailureDto {
    pub code: String,
    pub message: String,
}

impl From<&AgentFailure> for AgentFailureDto {
    fn from(failure: &AgentFailure) -> Self {
        Self {
            code: failure.code().to_owned(),
            message: failure.message().to_owned(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AgentDto {
    pub agent_id: String,
    pub display_name: String,
    pub project_id: String,
    pub runtime_id: String,
    pub config: BTreeMap<String, String>,
    /// `structured` or `terminal` (ADR 0006).
    pub interaction: &'static str,
    /// `worker` or `orchestrator` (ADR 0035).
    pub role: &'static str,
    pub state: &'static str,
    /// The attempt of a Task the Agent hosts; set exactly while it is `BUSY`.
    pub current_execution_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub last_failure: Option<AgentFailureDto>,
    /// What the runtime reported in the Agent's latest turn (ADR 0018).
    pub work: AgentWorkDto,
    /// The question its terminal asks before the CLI takes input
    /// (`trust_folder`), `None` when none (QA-001).
    pub terminal_prompt: Option<&'static str>,
}

/// An Agent's work phase and progress (ADR 0018), the same fields the
/// `agent.phase_changed`/`agent.progress_changed` payloads carry, so the
/// window applies a snapshot from either and keeps the greatest `revision`.
#[derive(Debug, Serialize)]
pub struct AgentWorkDto {
    pub revision: u64,
    /// `idle`, `running`, `completed`, `interrupted` or `failed`.
    pub turn: &'static str,
    /// A stable phase id (`running_tests`, ...); `None` without a phase.
    pub phase: Option<&'static str>,
    /// Steps of the runtime's own plan; `None` when it wrote none.
    pub progress: Option<StepProgressDto>,
    pub session_id: Option<String>,
    pub execution_id: Option<String>,
    pub task_id: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct StepProgressDto {
    pub completed: u32,
    pub total: u32,
}

impl From<&AgentWork> for AgentWorkDto {
    fn from(work: &AgentWork) -> Self {
        let snapshot = &work.snapshot;
        Self {
            revision: snapshot.revision,
            turn: snapshot.turn.as_str(),
            phase: snapshot.phase.map(|phase| phase.as_str()),
            progress: snapshot.progress.map(|progress| StepProgressDto {
                completed: progress.completed,
                total: progress.total,
            }),
            session_id: work.session_id.as_ref().map(ToString::to_string),
            execution_id: work.execution_id.as_ref().map(ToString::to_string),
            task_id: work.task_id.as_ref().map(ToString::to_string),
            updated_at: snapshot.updated_at.map(|at| at.to_rfc3339()),
        }
    }
}

impl AgentDto {
    pub fn new(agent: &Agent, work: &AgentWork, terminal_prompt: Option<TerminalPrompt>) -> Self {
        Self {
            agent_id: agent.agent_id().to_string(),
            display_name: agent.display_name().to_string(),
            project_id: agent.project_id().to_string(),
            runtime_id: agent.runtime_id().to_string(),
            config: agent
                .config()
                .iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect(),
            interaction: match agent.interaction() {
                InteractionMode::Structured => "structured",
                InteractionMode::Terminal => "terminal",
            },
            role: agent.role().as_str(),
            state: agent.state().as_str(),
            current_execution_id: agent.current_execution_id().map(ToString::to_string),
            created_at: agent.created_at().to_rfc3339(),
            updated_at: agent.updated_at().to_rfc3339(),
            last_failure: agent.last_failure().map(AgentFailureDto::from),
            work: AgentWorkDto::from(work),
            terminal_prompt: terminal_prompt.map(TerminalPrompt::as_str),
        }
    }
}

/// Why something ended or is not running: the stable `code` and the message.
#[derive(Debug, Serialize)]
pub struct CauseDto {
    pub code: String,
    pub message: String,
}

impl From<&Cause> for CauseDto {
    fn from(cause: &Cause) -> Self {
        Self {
            code: cause.code.clone(),
            message: cause.message.clone(),
        }
    }
}

/// One attempt of a Task (its Execution, Plan §15.2). `outcome` is `null`
/// while it runs.
#[derive(Debug, Serialize)]
pub struct AttemptDto {
    pub execution_id: String,
    pub attempt_number: u32,
    pub agent_id: String,
    pub runtime_id: String,
    pub session_id: String,
    pub process_refs: Vec<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub outcome: Option<&'static str>,
    pub cause: Option<CauseDto>,
    pub failure_class: Option<&'static str>,
    /// The Router's decision that started it (TODO 12.5); `None` for an
    /// attempt recorded before the Router.
    pub routing: Option<RoutingDecisionDto>,
    /// Its verification (ADR 0020), as the Core stores it.
    pub verification: Option<serde_json::Value>,
    /// The model its turn ran on and who chose it (S13.1, ADR 0030); `None`
    /// on a runtime that does not switch models.
    pub model: Option<serde_json::Value>,
    /// What it handed over to the Tasks that depend on it (S10, ADR 0026);
    /// `None` until its Task is approved.
    pub handoff: Option<serde_json::Value>,
    /// The worktree it ran in (S11, ADR 0027): `path`, `branch`, `base`;
    /// `None` when it ran in the project folder.
    pub workspace: Option<serde_json::Value>,
}

/// A recorded Router decision (Plan §22.5), as the Tasks screen shows it.
#[derive(Debug, Serialize)]
pub struct RoutingDecisionDto {
    pub decision_id: String,
    /// `manual`, `policy` or `auto`.
    pub mode: &'static str,
    pub decided_at: String,
    pub considered: Vec<RouteChoiceDto>,
    pub excluded: Vec<RoutingExclusionDto>,
    pub selected: Option<RouteChoiceDto>,
    /// Why `selected` went first (`routing.*`, ADR 0029); `None` with no
    /// selection and for a decision recorded before the codes.
    pub selected_by: Option<&'static str>,
    pub fallbacks: Vec<RouteChoiceDto>,
    pub rule_applied: Option<String>,
    pub reasons: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct RouteChoiceDto {
    pub agent_id: String,
    pub runtime_id: String,
}

#[derive(Debug, Serialize)]
pub struct RoutingExclusionDto {
    pub agent_id: String,
    pub runtime_id: String,
    pub code: &'static str,
    pub message: String,
    pub rule: Option<String>,
    /// What the Task requires that the runtime does not declare
    /// (`routing.capability_missing`).
    pub missing: Vec<String>,
}

impl From<&RoutingExclusion> for RoutingExclusionDto {
    fn from(exclusion: &RoutingExclusion) -> Self {
        Self {
            agent_id: exclusion.agent_id.to_string(),
            runtime_id: exclusion.runtime_id.to_string(),
            code: exclusion.code.as_str(),
            message: exclusion.message.clone(),
            rule: exclusion.rule.clone(),
            missing: exclusion.missing.clone(),
        }
    }
}

impl From<&RouteChoice> for RouteChoiceDto {
    fn from(choice: &RouteChoice) -> Self {
        Self {
            agent_id: choice.agent_id.to_string(),
            runtime_id: choice.runtime_id.to_string(),
        }
    }
}

impl From<&RoutingDecision> for RoutingDecisionDto {
    fn from(decision: &RoutingDecision) -> Self {
        let route = &decision.route;
        Self {
            decision_id: decision.decision_id.to_string(),
            mode: route.mode.as_str(),
            decided_at: decision.decided_at.to_rfc3339(),
            considered: route.considered.iter().map(RouteChoiceDto::from).collect(),
            excluded: route
                .excluded
                .iter()
                .map(RoutingExclusionDto::from)
                .collect(),
            selected: route.selected.as_ref().map(RouteChoiceDto::from),
            selected_by: route.selected_by.map(|code| code.as_str()),
            fallbacks: route.fallbacks.iter().map(RouteChoiceDto::from).collect(),
            rule_applied: route.rule_applied.clone(),
            reasons: route.reasons.clone(),
        }
    }
}

impl From<&Execution> for AttemptDto {
    fn from(attempt: &Execution) -> Self {
        Self {
            execution_id: attempt.execution_id().to_string(),
            attempt_number: attempt.attempt_number(),
            agent_id: attempt.agent_id().to_string(),
            runtime_id: attempt.runtime_id().to_string(),
            session_id: attempt.session_id().to_string(),
            process_refs: attempt
                .process_refs()
                .iter()
                .map(ToString::to_string)
                .collect(),
            started_at: attempt.started_at().to_rfc3339(),
            finished_at: attempt.finished_at().map(|at| at.to_rfc3339()),
            outcome: attempt.outcome().map(AttemptOutcome::as_str),
            cause: attempt.cause().map(CauseDto::from),
            failure_class: attempt.failure_class().map(|class| match class {
                FailureClass::Retryable => "retryable",
                FailureClass::Fatal => "fatal",
                FailureClass::UserActionRequired => "user_action_required",
            }),
            routing: attempt.routing().map(RoutingDecisionDto::from),
            verification: attempt
                .verification()
                .and_then(|record| serde_json::to_value(record).ok())
                .map(with_rfc3339_timestamps),
            model: attempt
                .model()
                .and_then(|decision| serde_json::to_value(decision).ok())
                .map(with_rfc3339_timestamps),
            handoff: attempt
                .handoff()
                .and_then(|handoff| serde_json::to_value(handoff).ok())
                .map(with_rfc3339_timestamps),
            workspace: attempt.workspace().map(|workspace| {
                serde_json::json!({
                    "path": workspace.path.display().to_string(),
                    "branch": workspace.branch,
                    "base": workspace.base,
                })
            }),
        }
    }
}

/// What a `COMPLETED` Task reported; `text` is `null` when its runtime ended
/// the turn without a final message.
#[derive(Debug, Serialize)]
pub struct TaskResultDto {
    pub execution_id: String,
    pub text: Option<String>,
    pub truncated: bool,
    /// Why it is complete (ADR 0020); `null` only before verification existed.
    pub evidence: Option<serde_json::Value>,
}

impl From<&TaskResult> for TaskResultDto {
    fn from(result: &TaskResult) -> Self {
        Self {
            execution_id: result.execution_id.to_string(),
            text: result.text.clone(),
            truncated: result.truncated,
            evidence: result
                .evidence
                .as_ref()
                .and_then(|evidence| serde_json::to_value(evidence).ok())
                .map(with_rfc3339_timestamps),
        }
    }
}

/// Why a `CREATED` or `READY` Task does not run (codes `waiting.*`).
#[derive(Debug, Serialize)]
pub struct WaitingDto {
    pub code: &'static str,
    pub message: String,
    /// The Agents the Router excluded for it, and why (ADR 0029); empty for
    /// a wait that is not the Router's.
    pub excluded: Vec<RoutingExclusionDto>,
}

impl From<&Waiting> for WaitingDto {
    fn from(waiting: &Waiting) -> Self {
        Self {
            code: waiting.code,
            message: waiting.message.clone(),
            excluded: waiting
                .excluded
                .iter()
                .map(RoutingExclusionDto::from)
                .collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct TaskDto {
    pub task_id: String,
    pub objective_id: String,
    pub title: String,
    pub description: String,
    #[serde(rename = "type")]
    pub task_type: &'static str,
    pub status: &'static str,
    pub priority: &'static str,
    pub dependencies: Vec<String>,
    pub requirements: Vec<String>,
    /// The project-relative files it declared it produces and writes, and the
    /// longest one attempt may run.
    pub outputs: Vec<String>,
    pub paths: Vec<String>,
    pub timeout_secs: Option<u32>,
    pub model: Option<String>,
    pub assigned_agent_id: Option<String>,
    pub max_retries: u32,
    pub attempts: Vec<AttemptDto>,
    pub result: Option<TaskResultDto>,
    pub waiting: Option<WaitingDto>,
    pub cause: Option<CauseDto>,
    pub not_before: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    /// What people decided about it while `BLOCKED` (ADR 0020).
    pub decisions: serde_json::Value,
    /// Its moves to another Agent, oldest first (S15, ADR 0033).
    pub reassignments: serde_json::Value,
    /// Who brought its worktree into the project folder (S11, ADR 0027);
    /// `None` until someone does.
    pub integration: Option<serde_json::Value>,
}

impl From<&TaskView> for TaskDto {
    fn from(view: &TaskView) -> Self {
        let task = &view.task;
        Self {
            task_id: task.task_id().to_string(),
            objective_id: task.objective_id().to_string(),
            title: task.title().to_owned(),
            description: task.description().to_owned(),
            task_type: task.task_type().as_str(),
            status: task.status().as_str(),
            priority: task.priority().as_str(),
            dependencies: task
                .dependencies()
                .iter()
                .map(ToString::to_string)
                .collect(),
            requirements: task.requirements().to_vec(),
            outputs: task.outputs().to_vec(),
            paths: task.paths().to_vec(),
            timeout_secs: task.timeout_secs(),
            model: task.model().map(ToOwned::to_owned),
            assigned_agent_id: task.assigned_agent_id().map(ToString::to_string),
            max_retries: task.retry_policy().max_retries,
            attempts: view.executions.iter().map(AttemptDto::from).collect(),
            result: task.result().map(TaskResultDto::from),
            waiting: view.waiting.as_ref().map(WaitingDto::from),
            cause: task.cause().map(CauseDto::from),
            not_before: task.not_before().map(|at| at.to_rfc3339()),
            created_at: task.created_at().to_rfc3339(),
            decisions: with_rfc3339_timestamps(
                serde_json::to_value(task.decisions()).unwrap_or_default(),
            ),
            reassignments: with_rfc3339_timestamps(
                serde_json::to_value(task.reassignments()).unwrap_or_default(),
            ),
            integration: task
                .integration()
                .and_then(|integration| serde_json::to_value(integration).ok())
                .map(with_rfc3339_timestamps),
            started_at: task.started_at().map(|at| at.to_rfc3339()),
            finished_at: task.finished_at().map(|at| at.to_rfc3339()),
        }
    }
}

/// An Objective with its Tasks; `status` is derived from them.
#[derive(Debug, Serialize)]
pub struct ObjectiveDto {
    pub objective_id: String,
    pub project_id: String,
    /// The conversation it was given in; `null` only before the boot gives one.
    pub conversation_id: Option<String>,
    pub title: String,
    pub status: &'static str,
    /// Paused or running, the policy, who decided and the generation of the
    /// decision (S15): `Flow::shown`, the same object the MCP tools return.
    pub flow: serde_json::Value,
    pub created_at: String,
    pub tasks: Vec<TaskDto>,
}

impl From<&ObjectiveView> for ObjectiveDto {
    fn from(view: &ObjectiveView) -> Self {
        let objective = &view.objective;
        Self {
            objective_id: objective.objective_id().to_string(),
            project_id: objective.project_id().to_string(),
            conversation_id: objective.conversation_id().map(ToString::to_string),
            title: objective.title().to_owned(),
            status: view.status.as_str(),
            flow: objective.flow().shown(),
            created_at: objective.created_at().to_rfc3339(),
            tasks: view.tasks.iter().map(TaskDto::from).collect(),
        }
    }
}

/// A conversation with the orchestrator: one chat of its history.
#[derive(Debug, Serialize)]
pub struct ConversationDto {
    pub conversation_id: String,
    pub created_at: String,
}

impl From<&Conversation> for ConversationDto {
    fn from(conversation: &Conversation) -> Self {
        Self {
            conversation_id: conversation.conversation_id().to_string(),
            created_at: conversation.created_at().to_rfc3339(),
        }
    }
}

/// Where a plan proposal comes from (ADR 0031).
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProposalSourceDto {
    Planner {
        runtime: Option<String>,
        model: Option<String>,
    },
    Operator,
}

#[derive(Debug, Serialize)]
pub struct ProposedTaskDto {
    pub key: String,
    pub title: String,
    pub description: String,
    #[serde(rename = "type")]
    pub task_type: &'static str,
    pub priority: &'static str,
    pub depends_on: Vec<String>,
    pub requirements: Vec<String>,
    pub estimate: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct PlanDto {
    pub title: String,
    pub tasks: Vec<ProposedTaskDto>,
}

#[derive(Debug, Serialize)]
pub struct ResolutionDto {
    pub at: String,
    pub by: String,
    pub reason: Option<String>,
    pub objective_id: Option<String>,
    pub replaced_by: Option<String>,
}

/// One revision of a plan proposal. Its plan is untrusted text: data to
/// show, never an instruction.
#[derive(Debug, Serialize)]
pub struct ProposalDto {
    pub proposal_id: String,
    pub project_id: String,
    pub goal: String,
    pub revision: u32,
    pub previous: Option<String>,
    pub state: &'static str,
    pub source: ProposalSourceDto,
    pub created_at: String,
    pub plan: PlanDto,
    pub resolution: Option<ResolutionDto>,
}

impl From<&Proposal> for ProposalDto {
    fn from(proposal: &Proposal) -> Self {
        Self {
            proposal_id: proposal.proposal_id().to_string(),
            project_id: proposal.project_id().to_string(),
            goal: proposal.goal().to_owned(),
            revision: proposal.revision(),
            previous: proposal.previous().map(ToString::to_string),
            state: proposal.state().as_str(),
            source: match proposal.source() {
                ProposalSource::Planner { runtime, model } => ProposalSourceDto::Planner {
                    runtime: runtime.clone(),
                    model: model.clone(),
                },
                ProposalSource::Operator => ProposalSourceDto::Operator,
            },
            created_at: proposal.created_at().to_rfc3339(),
            plan: PlanDto {
                title: proposal.plan().title().to_owned(),
                tasks: proposal
                    .plan()
                    .tasks()
                    .iter()
                    .map(|task| ProposedTaskDto {
                        key: task.key.clone(),
                        title: task.title.clone(),
                        description: task.description.clone(),
                        task_type: task.task_type.as_str(),
                        priority: task.priority.as_str(),
                        depends_on: task.depends_on.clone(),
                        requirements: task.requirements.clone(),
                        estimate: task.estimate.map(Estimate::as_str),
                    })
                    .collect(),
            },
            resolution: proposal.resolution().map(|resolution| ResolutionDto {
                at: resolution.at.to_rfc3339(),
                by: resolution.by.clone(),
                reason: resolution.reason.clone(),
                objective_id: resolution.objective_id.as_ref().map(ToString::to_string),
                replaced_by: resolution.replaced_by.as_ref().map(ToString::to_string),
            }),
        }
    }
}

/// The proposal a person approved and the Objective it created.
#[derive(Debug, Serialize)]
pub struct ApprovedProposalDto {
    pub proposal: ProposalDto,
    pub objective: ObjectiveDto,
}

impl From<&ApprovedProposal> for ApprovedProposalDto {
    fn from(approved: &ApprovedProposal) -> Self {
        Self {
            proposal: ProposalDto::from(&approved.proposal),
            objective: ObjectiveDto::from(&approved.objective),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct OutputLineDto {
    pub seq: u64,
    pub stream: &'static str,
    pub text: String,
    /// RFC 3339; `None` for a line an earlier run of Cortex kept.
    pub at: Option<String>,
}

impl From<&OutputLine> for OutputLineDto {
    fn from(line: &OutputLine) -> Self {
        Self {
            seq: line.seq,
            stream: line.stream.as_str(),
            text: line.text.clone(),
            at: line.at.map(|at| at.to_rfc3339()),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct OutputSliceDto {
    pub lines: Vec<OutputLineDto>,
    pub dropped: u64,
}

impl From<&OutputSlice> for OutputSliceDto {
    fn from(slice: &OutputSlice) -> Self {
        Self {
            lines: slice.lines.iter().map(OutputLineDto::from).collect(),
            dropped: slice.dropped,
        }
    }
}

/// The terminal session an Agent offers the UI (ADR 0006).
#[derive(Debug, Serialize)]
pub struct TerminalInfoDto {
    pub session_id: String,
    pub cols: u16,
    pub rows: u16,
}

impl From<&TerminalInfo> for TerminalInfoDto {
    fn from(info: &TerminalInfo) -> Self {
        Self {
            session_id: info.session_id.to_string(),
            cols: info.size.cols(),
            rows: info.size.rows(),
        }
    }
}

/// Raw console bytes cannot travel as JSON text (a VT sequence or a UTF-8
/// character can be cut at a slice boundary), so `data` is their base64.
#[derive(Debug, Serialize)]
pub struct TerminalSliceDto {
    pub data: String,
    pub next: u64,
    pub dropped: u64,
    pub ended: bool,
}

impl From<&TerminalSlice> for TerminalSliceDto {
    fn from(slice: &TerminalSlice) -> Self {
        Self {
            data: base64(&slice.data),
            next: slice.next,
            dropped: slice.dropped,
            ended: slice.ended,
        }
    }
}

/// RFC 4648 base64 with padding. It is the only place the host needs it, so a
/// dependency would cost more than these lines.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk.iter().enumerate().fold(0u32, |group, (index, byte)| {
            group | (u32::from(*byte) << (16 - 8 * index))
        });
        for index in 0..4 {
            // A chunk of n bytes fills n + 1 sextets; the rest is padding.
            text.push(if index <= chunk.len() {
                char::from(ALPHABET[((group >> (18 - 6 * index)) & 0x3F) as usize])
            } else {
                '='
            });
        }
    }
    text
}

#[derive(Debug, Serialize)]
pub struct ProcessOwnerDto {
    pub agent_id: String,
    pub session_id: String,
}

/// A live process of the Process Manager (ADR 0005). Every Process belongs to
/// a runtime Session (Plan §12.4), so `kind` has one value for now.
/// `memory_bytes` is the main process's working set, `null` when the system
/// did not say, never an estimate.
#[derive(Debug, Serialize)]
pub struct ProcessDto {
    pub process_id: String,
    pub pid: u32,
    pub parent_pid: u32,
    pub command: String,
    pub owner: ProcessOwnerDto,
    pub kind: &'static str,
    pub state: &'static str,
    pub started_at: String,
    pub memory_bytes: Option<u64>,
}

impl From<&ProcessSnapshot> for ProcessDto {
    fn from(process: &ProcessSnapshot) -> Self {
        Self {
            process_id: process.process_id.to_string(),
            pid: process.pid,
            parent_pid: process.parent_pid,
            command: process.command.clone(),
            owner: ProcessOwnerDto {
                agent_id: process.owner.agent_id.to_string(),
                session_id: process.owner.session_id.to_string(),
            },
            kind: "runtime",
            state: process.state.as_str(),
            started_at: process.started_at.to_rfc3339(),
            memory_bytes: process.memory_bytes,
        }
    }
}

/// Where a skill applies: `kind` is `global`, `runtime`, `project` or `agent`,
/// and `target` names the runtime, project or Agent (absent for `global`).
#[derive(Debug, Serialize)]
pub struct SkillScopeDto {
    pub kind: &'static str,
    pub target: Option<String>,
}

impl From<&SkillScope> for SkillScopeDto {
    fn from(scope: &SkillScope) -> Self {
        Self {
            kind: scope.as_str(),
            target: scope.target().map(str::to_owned),
        }
    }
}

/// Where the skill folder was found: `global` or `project` with its id.
#[derive(Debug, Serialize)]
pub struct SkillOriginDto {
    pub kind: &'static str,
    pub project_id: Option<String>,
}

impl From<&SkillSource> for SkillOriginDto {
    fn from(source: &SkillSource) -> Self {
        Self {
            kind: source.as_str(),
            project_id: source.project_id().map(|id| id.as_str().to_owned()),
        }
    }
}

/// A valid skill with the user's decision about it.
#[derive(Debug, Serialize)]
pub struct SkillDto {
    pub skill_id: String,
    /// What enabling approves: `set_skill_enabled` gets it back, and the Core
    /// refuses it once the folder no longer matches.
    pub fingerprint: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub scope: SkillScopeDto,
    pub origin: SkillOriginDto,
    pub runtimes: Vec<String>,
    pub content_path: String,
    /// `disabled`, `enabled` or `changed` (enabled, but the content changed since).
    pub state: &'static str,
    /// The version the user enabled; set exactly while `state` is `changed`.
    pub approved_version: Option<String>,
}

impl From<&SkillView> for SkillDto {
    fn from(skill: &SkillView) -> Self {
        let definition = &skill.definition;
        Self {
            skill_id: definition.skill_id().as_str().to_owned(),
            fingerprint: definition.fingerprint().to_owned(),
            name: definition.name().to_owned(),
            version: definition.version().to_owned(),
            description: definition.description().to_owned(),
            scope: definition.scope().into(),
            origin: definition.source().into(),
            runtimes: definition
                .runtimes()
                .iter()
                .map(|id| id.as_str().to_owned())
                .collect(),
            content_path: definition.content_path().display().to_string(),
            state: skill.state.as_str(),
            approved_version: match &skill.state {
                SkillState::Changed { approved_version } => Some(approved_version.clone()),
                SkillState::Enabled | SkillState::Disabled => None,
            },
        }
    }
}

/// A skill folder that could not be read as a skill, and why.
#[derive(Debug, Serialize)]
pub struct InvalidSkillDto {
    pub skill_id: String,
    pub origin: SkillOriginDto,
    pub folder: String,
    pub problem: String,
}

impl From<&InvalidSkill> for InvalidSkillDto {
    fn from(invalid: &InvalidSkill) -> Self {
        Self {
            skill_id: invalid.skill_id.as_str().to_owned(),
            origin: (&invalid.source).into(),
            folder: invalid.folder_path.display().to_string(),
            problem: invalid.problem.clone(),
        }
    }
}

fn skill_ids(ids: &[SkillId]) -> Vec<String> {
    ids.iter().map(|id| id.as_str().to_owned()).collect()
}

/// Skills that share a name for some Agents: `override` (the most specific one
/// wins) or `ambiguous` (none is delivered until one is disabled).
#[derive(Debug, Serialize)]
pub struct SkillConflictDto {
    pub name: String,
    pub kind: &'static str,
    pub skill_ids: Vec<String>,
    pub agent_ids: Vec<String>,
}

impl From<&SkillConflict> for SkillConflictDto {
    fn from(conflict: &SkillConflict) -> Self {
        Self {
            name: conflict.name.clone(),
            kind: conflict.kind.as_str(),
            skill_ids: skill_ids(&conflict.skills),
            agent_ids: conflict
                .agents
                .iter()
                .map(|id| id.as_str().to_owned())
                .collect(),
        }
    }
}

/// One skill that applies to an Agent and what becomes of it.
#[derive(Debug, Serialize)]
pub struct EffectiveSkillDto {
    pub skill_id: String,
    pub name: String,
    pub version: String,
    pub scope: SkillScopeDto,
    /// `delivered`, `disabled`, `changed`, `incompatible_runtime`, `overridden`,
    /// `ambiguous`, `over_limit` or `runtime_unsupported`.
    pub status: &'static str,
    /// The skills that override this one, or that it is ambiguous with.
    pub related_skill_ids: Vec<String>,
}

impl From<&EffectiveSkill> for EffectiveSkillDto {
    fn from(entry: &EffectiveSkill) -> Self {
        Self {
            skill_id: entry.skill_id.as_str().to_owned(),
            name: entry.name.clone(),
            version: entry.version.clone(),
            scope: (&entry.scope).into(),
            status: entry.status.as_str(),
            related_skill_ids: skill_ids(entry.status.related()),
        }
    }
}

/// The skills of one Agent, in the order the Core resolved them.
#[derive(Debug, Serialize)]
pub struct AgentSkillsDto {
    pub agent_id: String,
    /// Whether the Agent's runtime declares the `skills` capability.
    pub runtime_takes_skills: bool,
    pub skills: Vec<EffectiveSkillDto>,
}

impl From<&AgentSkills> for AgentSkillsDto {
    fn from(effective: &AgentSkills) -> Self {
        Self {
            agent_id: effective.agent_id.as_str().to_owned(),
            runtime_takes_skills: effective.runtime_takes_skills,
            skills: effective
                .skills
                .entries
                .iter()
                .map(EffectiveSkillDto::from)
                .collect(),
        }
    }
}

/// What `runtime_setup` answers (ADR 0015): the Runtimes screen.
#[derive(Debug, Serialize)]
pub struct RuntimeSetupDto {
    pub first_run: bool,
    pub installing: bool,
    pub runtimes: Vec<RuntimeSetupItemDto>,
}

impl From<&RuntimeSetupView> for RuntimeSetupDto {
    fn from(view: &RuntimeSetupView) -> Self {
        Self {
            first_run: view.first_run,
            installing: view.installing,
            runtimes: view
                .runtimes
                .iter()
                .map(RuntimeSetupItemDto::from)
                .collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RuntimeSetupItemDto {
    pub runtime_id: String,
    pub display_name: String,
    /// `checking`, `not_installed`, `installed`, `sign_in_required`,
    /// `limited`, `ready` or `unavailable`.
    pub status: &'static str,
    pub checking: bool,
    pub checked_at: Option<String>,
    pub executable: Option<String>,
    pub version: Option<String>,
    pub message: Option<String>,
    pub remediation: Option<String>,
    pub install: Option<InstallOfferDto>,
    pub can_install: bool,
    pub sign_in_command: Option<&'static str>,
    pub sign_in_required: bool,
    pub task: Option<InstallTaskDto>,
}

#[derive(Debug, Serialize)]
pub struct InstallOfferDto {
    /// `winget`, `npm` or `vendor_installer`.
    pub method: &'static str,
    pub source: String,
    pub manual_command: &'static str,
    pub docs_url: &'static str,
}

#[derive(Debug, Serialize)]
pub struct InstallTaskDto {
    /// `queued`, `checking`, `installing`, `verifying`, `installed`,
    /// `already_installed`, `failed` or `cancelled`.
    pub state: &'static str,
    pub message: Option<String>,
    pub remediation: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
}

impl From<&RuntimeSetupItem> for RuntimeSetupItemDto {
    fn from(item: &RuntimeSetupItem) -> Self {
        Self {
            runtime_id: item.runtime_id.clone(),
            display_name: item.display_name.clone(),
            status: item.status.as_str(),
            checking: item.checking,
            checked_at: item.checked_at.map(|at| at.to_rfc3339()),
            executable: item
                .executable
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned()),
            version: item.version.clone(),
            message: item.message.clone(),
            remediation: item.remediation.clone(),
            install: item.install.as_ref().map(|offer| InstallOfferDto {
                method: offer.method,
                source: offer.source.clone(),
                manual_command: offer.manual_command,
                docs_url: offer.docs_url,
            }),
            can_install: item.can_install,
            sign_in_command: item.sign_in_command,
            sign_in_required: item.sign_in_required,
            task: item.task.as_ref().map(|task| InstallTaskDto {
                state: task.state.as_str(),
                message: task.message.clone(),
                remediation: task.remediation.clone(),
                started_at: task.started_at.to_rfc3339(),
                ended_at: task.ended_at.map(|at| at.to_rfc3339()),
            }),
        }
    }
}

/// What `list_skills` answers; `effective` is set exactly when an Agent was named.
#[derive(Debug, Serialize)]
pub struct SkillsDto {
    pub skills: Vec<SkillDto>,
    pub invalid: Vec<InvalidSkillDto>,
    pub conflicts: Vec<SkillConflictDto>,
    pub effective: Option<AgentSkillsDto>,
}

impl From<&SkillsView> for SkillsDto {
    fn from(view: &SkillsView) -> Self {
        Self {
            skills: view.skills.iter().map(SkillDto::from).collect(),
            invalid: view.invalid.iter().map(InvalidSkillDto::from).collect(),
            conflicts: view.conflicts.iter().map(SkillConflictDto::from).collect(),
            effective: view.effective.as_ref().map(AgentSkillsDto::from),
        }
    }
}

/// Where a hook or a behavior applies: `kind` is `global`, `project` or
/// `agent`, and `target` names the project or Agent (absent for `global`).
#[derive(Debug, Serialize)]
pub struct PolicyScopeDto {
    pub kind: &'static str,
    pub target: Option<String>,
}

impl From<&PolicyScope> for PolicyScopeDto {
    fn from(scope: &PolicyScope) -> Self {
        let (kind, target) = match scope {
            PolicyScope::Global => ("global", None),
            PolicyScope::Project(project_id) => ("project", Some(project_id.as_str().to_owned())),
            PolicyScope::Agent(agent_id) => ("agent", Some(agent_id.as_str().to_owned())),
        };
        Self { kind, target }
    }
}

/// One field of a file and its value, as the screens show it: `field` is the
/// path in the file (`retry.max_retries`), `value` already reads well
/// (`1000 ms`, `failed, crashed`).
#[derive(Debug, Serialize)]
pub struct SettingDto {
    pub field: String,
    pub value: String,
}

fn setting(field: impl Into<String>, value: impl Into<String>) -> SettingDto {
    SettingDto {
        field: field.into(),
        value: value.into(),
    }
}

/// An entry of `hooks.json` or `behaviors.json` that is not valid; `index`
/// is absent for a problem of the whole file.
#[derive(Debug, Serialize)]
pub struct InvalidEntryDto {
    pub index: Option<usize>,
    pub name: Option<String>,
    pub problem: String,
}

impl From<&InvalidEntry> for InvalidEntryDto {
    fn from(entry: &InvalidEntry) -> Self {
        Self {
            index: entry.index,
            name: entry.name.clone(),
            problem: entry.problem.clone(),
        }
    }
}

/// What a hook does: `kind` is `notify`, `send_message` or `create_task`;
/// `text` is the message, the input or the Task's title; `agent_id` the Agent
/// written to or assigned.
#[derive(Debug, Serialize)]
pub struct HookActionDto {
    pub kind: &'static str,
    pub text: String,
    pub agent_id: Option<String>,
    pub task_type: Option<&'static str>,
    pub priority: Option<&'static str>,
}

impl From<&HookAction> for HookActionDto {
    fn from(action: &HookAction) -> Self {
        let kind = action.kind();
        match action {
            HookAction::Notify { message } => Self {
                kind,
                text: message.clone(),
                agent_id: None,
                task_type: None,
                priority: None,
            },
            HookAction::SendMessage { agent_id, text } => Self {
                kind,
                text: text.clone(),
                agent_id: Some(agent_id.as_str().to_owned()),
                task_type: None,
                priority: None,
            },
            HookAction::CreateTask {
                title,
                task_type,
                priority,
                agent_id,
                ..
            } => Self {
                kind,
                text: title.clone(),
                agent_id: agent_id.as_ref().map(|id| id.as_str().to_owned()),
                task_type: Some(task_type.as_str()),
                priority: Some(priority.as_str()),
            },
        }
    }
}

/// A valid hook of `hooks.json`; `filter` holds only the conditions it sets.
#[derive(Debug, Serialize)]
pub struct HookDto {
    pub name: String,
    pub scope: PolicyScopeDto,
    pub enabled: bool,
    pub trigger: &'static str,
    pub order: i32,
    pub filter: Vec<SettingDto>,
    pub action: HookActionDto,
    pub timeout_ms: u64,
}

impl From<&HookDefinition> for HookDto {
    fn from(hook: &HookDefinition) -> Self {
        let filter = hook.filter();
        let mut conditions = Vec::new();
        if let Some(agent_id) = &filter.agent_id {
            conditions.push(setting("agent_id", agent_id.as_str()));
        }
        if let Some(runtime_id) = &filter.runtime_id {
            conditions.push(setting("runtime_id", runtime_id.as_str()));
        }
        if let Some(task_type) = filter.task_type {
            conditions.push(setting("task_type", task_type.as_str()));
        }
        if let Some(code) = &filter.failure_code {
            conditions.push(setting("failure_code", code.as_str()));
        }
        Self {
            name: hook.name().to_owned(),
            scope: PolicyScopeDto::from(hook.scope()),
            enabled: hook.enabled(),
            trigger: hook.trigger(),
            order: hook.order(),
            filter: conditions,
            action: HookActionDto::from(hook.action()),
            timeout_ms: hook.timeout_ms(),
        }
    }
}

/// One run of a hook; `outcome` is `executed` or `failed`.
#[derive(Debug, Serialize)]
pub struct HookRunDto {
    pub at: String,
    pub hook: Option<String>,
    pub trigger: String,
    pub outcome: &'static str,
    pub code: Option<String>,
    pub message: Option<String>,
    pub duration_ms: u64,
    pub origin: Vec<String>,
    pub effect: Option<String>,
}

impl From<&HookRun> for HookRunDto {
    fn from(run: &HookRun) -> Self {
        Self {
            at: run.at.to_rfc3339(),
            hook: run.hook.clone(),
            trigger: run.trigger.clone(),
            outcome: match run.outcome {
                HookOutcome::Executed => "executed",
                HookOutcome::Failed => "failed",
            },
            code: run.code.clone(),
            message: run.message.clone(),
            duration_ms: run.duration_ms,
            origin: run.origin.clone(),
            effect: run.effect.clone(),
        }
    }
}

/// What `list_hooks` answers: `runs` newest first.
#[derive(Debug, Serialize)]
pub struct HooksDto {
    pub hooks: Vec<HookDto>,
    pub invalid: Vec<InvalidEntryDto>,
    pub runs: Vec<HookRunDto>,
}

impl From<&HooksView> for HooksDto {
    fn from(view: &HooksView) -> Self {
        Self {
            hooks: view.hooks.iter().map(HookDto::from).collect(),
            invalid: view.invalid.iter().map(InvalidEntryDto::from).collect(),
            runs: view.runs.iter().map(HookRunDto::from).collect(),
        }
    }
}

fn retry_on_text(retry_on: RetryOn) -> String {
    let classes: Vec<&str> = [("failed", retry_on.failed), ("crashed", retry_on.crashed)]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect();
    classes.join(", ")
}

fn idle_text(idle: IdleRelease) -> String {
    match idle {
        IdleRelease::Never => "never".to_owned(),
        IdleRelease::AfterSecs(secs) => format!("{secs} s"),
    }
}

/// `deny opencode for review (keep-off, priority 5); ...`, in evaluation
/// order; `none` without rules.
fn rules_text(rules: &[RoutingRule]) -> String {
    if rules.is_empty() {
        return "none".to_owned();
    }
    rules
        .iter()
        .map(|rule| {
            let mut target = Vec::new();
            if let Some(runtime) = &rule.runtime {
                target.push(format!("runtime {runtime}"));
            }
            if let Some(agent) = &rule.agent {
                target.push(format!("agent {agent}"));
            }
            if target.is_empty() {
                target.push("every agent".to_owned());
            }
            let types = if rule.task_types.is_empty() {
                String::new()
            } else {
                format!(" for {}", task_types_text(&rule.task_types))
            };
            format!(
                "{} {}{types} ({}, priority {})",
                rule.effect.as_str(),
                target.join(" and "),
                rule.id,
                rule.priority
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// `claude-code → codex, opencode; ...`; `none` without fallbacks.
fn fallbacks_text(fallbacks: &FallbackChains) -> String {
    if fallbacks.is_empty() {
        return "none".to_owned();
    }
    fallbacks
        .chains()
        .iter()
        .map(|(from, to)| {
            let to: Vec<&str> = to.iter().map(|runtime| runtime.as_str()).collect();
            format!("{from} → {}", to.join(", "))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn task_types_text(types: &[TaskType]) -> String {
    types
        .iter()
        .map(|task_type| task_type.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

/// A valid behavior of `behaviors.json`; `settings` holds only the fields it
/// sets, in the order of the file format.
#[derive(Debug, Serialize)]
pub struct BehaviorDto {
    pub name: String,
    pub scope: PolicyScopeDto,
    pub enabled: bool,
    pub settings: Vec<SettingDto>,
}

impl From<&BehaviorDefinition> for BehaviorDto {
    fn from(behavior: &BehaviorDefinition) -> Self {
        let retry = behavior.retry();
        let review = behavior.review();
        let mut settings = Vec::new();
        if let Some(max) = retry.max_retries {
            settings.push(setting("retry.max_retries", max.to_string()));
        }
        if let Some(ms) = retry.backoff_ms {
            settings.push(setting("retry.backoff_ms", format!("{ms} ms")));
        }
        if let Some(ms) = retry.max_backoff_ms {
            settings.push(setting("retry.max_backoff_ms", format!("{ms} ms")));
        }
        if let Some(retry_on) = retry.retry_on {
            settings.push(setting("retry.retry_on", retry_on_text(retry_on)));
        }
        if let Some(required) = review.required {
            settings.push(setting("review.required", yes_no(required)));
        }
        if let Some(types) = &review.task_types {
            settings.push(setting("review.task_types", task_types_text(types)));
        }
        if let Some(reviewers) = review.reviewers {
            settings.push(setting("review.reviewers", reviewers.to_string()));
        }
        if let Some(idle) = behavior.idle() {
            settings.push(setting("idle.release_after_secs", idle_text(idle)));
        }
        for (task_type, runtime_id) in behavior.routing() {
            settings.push(setting(
                format!("routing.prefer_runtime.{}", task_type.as_str()),
                runtime_id.as_str(),
            ));
        }
        if let Some(mode) = behavior.routing_mode() {
            settings.push(setting("routing.mode", mode.as_str()));
        }
        if let Some(rules) = behavior.routing_rules() {
            settings.push(setting("routing.rules", rules_text(rules)));
        }
        if let Some(fallbacks) = behavior.routing_fallbacks() {
            settings.push(setting("routing.fallbacks", fallbacks_text(fallbacks)));
        }
        Self {
            name: behavior.name().to_owned(),
            scope: PolicyScopeDto::from(behavior.scope()),
            enabled: behavior.enabled(),
            settings,
        }
    }
}

/// A behavior's request for permissions: never applied, only recorded.
#[derive(Debug, Serialize)]
pub struct IgnoredPermissionsDto {
    pub index: usize,
    pub name: Option<String>,
    pub requested: Vec<String>,
    pub critical: Vec<String>,
}

impl From<&IgnoredPermissions> for IgnoredPermissionsDto {
    fn from(ignored: &IgnoredPermissions) -> Self {
        Self {
            index: ignored.index,
            name: ignored.behavior.clone(),
            requested: ignored.requested.clone(),
            critical: ignored.critical.clone(),
        }
    }
}

/// Behaviors of one scope that set different values for `field`: neither
/// applies, the level below decides.
#[derive(Debug, Serialize)]
pub struct BehaviorConflictDto {
    pub field: String,
    pub level: &'static str,
    pub behaviors: Vec<String>,
}

impl From<&BehaviorConflict> for BehaviorConflictDto {
    fn from(conflict: &BehaviorConflict) -> Self {
        Self {
            field: conflict.field.clone(),
            level: conflict.level.as_str(),
            behaviors: conflict.behaviors.clone(),
        }
    }
}

/// One effective value and where it comes from: `level` is `default`,
/// `global`, `project` or `agent`; `behavior` names the behavior that set it.
#[derive(Debug, Serialize)]
pub struct EffectiveSettingDto {
    pub field: String,
    pub value: String,
    pub level: &'static str,
    pub behavior: Option<String>,
}

fn effective<T>(
    field: impl Into<String>,
    sourced: &Sourced<T>,
    value: String,
) -> EffectiveSettingDto {
    EffectiveSettingDto {
        field: field.into(),
        value,
        level: sourced.level.as_str(),
        behavior: sourced.behavior.clone(),
    }
}

/// What the behaviors decide for one Agent. `review_enforced` is false until
/// the Task can be `REVIEWING` (S19): a required review is only declared.
#[derive(Debug, Serialize)]
pub struct AgentBehaviorsDto {
    pub agent_id: String,
    pub review_enforced: bool,
    pub settings: Vec<EffectiveSettingDto>,
}

impl From<&AgentBehaviors> for AgentBehaviorsDto {
    fn from(agent: &AgentBehaviors) -> Self {
        let decided = &agent.behaviors;
        let mut settings = vec![
            effective(
                "retry.max_retries",
                &decided.max_retries,
                decided.max_retries.value.to_string(),
            ),
            effective(
                "retry.backoff_ms",
                &decided.backoff_ms,
                format!("{} ms", decided.backoff_ms.value),
            ),
            effective(
                "retry.max_backoff_ms",
                &decided.max_backoff_ms,
                format!("{} ms", decided.max_backoff_ms.value),
            ),
            effective(
                "retry.retry_on",
                &decided.retry_on,
                retry_on_text(decided.retry_on.value),
            ),
            effective(
                "review.required",
                &decided.review_required,
                yes_no(decided.review_required.value).to_owned(),
            ),
            effective(
                "review.task_types",
                &decided.review_task_types,
                task_types_text(&decided.review_task_types.value),
            ),
            effective(
                "review.reviewers",
                &decided.reviewers,
                decided.reviewers.value.to_string(),
            ),
            effective(
                "idle.release_after_secs",
                &decided.idle_release,
                idle_text(decided.idle_release.value),
            ),
        ];
        for (task_type, runtime) in &decided.routing {
            settings.push(effective(
                format!("routing.prefer_runtime.{}", task_type.as_str()),
                runtime,
                runtime.value.as_str().to_owned(),
            ));
        }
        settings.push(effective(
            "routing.mode",
            &decided.routing_mode,
            decided.routing_mode.value.as_str().to_owned(),
        ));
        settings.push(effective(
            "routing.rules",
            &decided.routing_rules,
            rules_text(&decided.routing_rules.value),
        ));
        settings.push(effective(
            "routing.fallbacks",
            &decided.routing_fallbacks,
            fallbacks_text(&decided.routing_fallbacks.value),
        ));
        Self {
            agent_id: agent.agent_id.as_str().to_owned(),
            review_enforced: EffectiveBehaviors::REVIEW_ENFORCED,
            settings,
        }
    }
}

/// What `list_behaviors` answers; `effective` is set exactly when an Agent
/// was named.
#[derive(Debug, Serialize)]
pub struct BehaviorsDto {
    pub behaviors: Vec<BehaviorDto>,
    pub invalid: Vec<InvalidEntryDto>,
    pub ignored_permissions: Vec<IgnoredPermissionsDto>,
    pub conflicts: Vec<BehaviorConflictDto>,
    pub effective: Option<AgentBehaviorsDto>,
}

impl From<&BehaviorsView> for BehaviorsDto {
    fn from(view: &BehaviorsView) -> Self {
        Self {
            behaviors: view.behaviors.iter().map(BehaviorDto::from).collect(),
            invalid: view.invalid.iter().map(InvalidEntryDto::from).collect(),
            ignored_permissions: view
                .ignored_permissions
                .iter()
                .map(IgnoredPermissionsDto::from)
                .collect(),
            conflicts: view
                .conflicts
                .iter()
                .map(BehaviorConflictDto::from)
                .collect(),
            effective: view.effective.as_ref().map(AgentBehaviorsDto::from),
        }
    }
}

/// `Clone` because Tauri's `emit` requires it.
#[derive(Debug, Clone, Serialize)]
pub struct CortexEventDto {
    pub event_type: &'static str,
    pub timestamp: String,
    pub correlation_id: String,
    pub payload: Value,
}

impl From<&Event> for CortexEventDto {
    fn from(event: &Event) -> Self {
        Self {
            event_type: event.event_type,
            timestamp: event.timestamp.to_rfc3339(),
            correlation_id: event.correlation_id.to_string(),
            payload: event.payload.clone(),
        }
    }
}

/// The settings the Core reads (S13.1, ADR 0030), as the Settings screen
/// shows them.
#[derive(Debug, Serialize)]
pub struct SettingsDto {
    pub automatic_decisions: bool,
    pub default_model: String,
    /// The models the Default Model may be: those the runtimes that switch
    /// models declare.
    pub models: Vec<String>,
    pub router: RouterStatusDto,
    /// Why the saved settings could not be read; the defaults apply.
    pub problem: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RouterStatusDto {
    pub name: Option<String>,
    /// `not_configured`, `starting`, `ready` or `unavailable`.
    pub state: &'static str,
    pub detail: Option<String>,
}

impl From<&SettingsView> for SettingsDto {
    fn from(view: &SettingsView) -> Self {
        Self {
            automatic_decisions: view.settings.automatic_decisions,
            default_model: view.settings.default_model.clone(),
            models: view.models.clone(),
            router: RouterStatusDto {
                name: view.router.name.clone(),
                state: view.router.state,
                detail: view.router.detail.clone(),
            },
            problem: view.problem.clone(),
        }
    }
}

/// A tool permission request of a running turn (S13.1, ADR 0030).
#[derive(Debug, Serialize)]
pub struct ApprovalDto {
    pub approval_id: String,
    pub agent_id: String,
    pub session_id: String,
    pub tool: String,
    /// What the tool would do, redacted.
    pub summary: String,
    /// `low`, `uncertain` or `high`.
    pub risk: &'static str,
    /// The stable code of the rule that set the risk (`approval.*`).
    pub reason: &'static str,
    /// `pending`, `allowed` or `denied`.
    pub state: &'static str,
    /// `automatic`, `user`, `timeout`, `turn_ended` or `withdrawn`.
    pub decided_by: Option<&'static str>,
    pub requested_at: String,
    pub expires_at: String,
    pub decided_at: Option<String>,
}

impl From<&ApprovalView> for ApprovalDto {
    fn from(view: &ApprovalView) -> Self {
        Self {
            approval_id: view.approval_id.clone(),
            agent_id: view.agent_id.as_str().to_owned(),
            session_id: view.session_id.as_str().to_owned(),
            tool: view.tool.clone(),
            summary: view.summary.clone(),
            risk: view.risk.as_str(),
            reason: view.reason,
            state: view.state.as_str(),
            decided_by: view.decided_by.map(DecidedBy::as_str),
            requested_at: view.requested_at.to_rfc3339(),
            expires_at: view.expires_at.to_rfc3339(),
            decided_at: view.decided_at.map(|at| at.to_rfc3339()),
        }
    }
}

/// The desktop's per-user preferences (S13.1, ADR 0030).
#[derive(Debug, Serialize)]
pub struct PreferencesDto {
    pub notify_task_completed: bool,
    pub notify_task_failed: bool,
    pub notify_approval_required: bool,
    /// The workspace the app opens at start; `None`: the default one.
    pub default_workspace: Option<String>,
    /// The default workspace is a folder that does not exist yet: the next
    /// start creates it (QUAL-006), so Settings says so.
    pub default_workspace_missing: bool,
    /// The size of every Agent card, in CSS pixels.
    pub card_width: u32,
    pub card_height: u32,
    /// Whether Windows starts this executable at sign-in (`HKCU\...\Run`).
    pub launch_at_sign_in: bool,
    /// Whether the preferences are saved: not while `CORTEX_DATA_DIR` pins
    /// the workspace, when they last only until the app closes.
    pub remembered: bool,
    /// The folder of Cortex's logs, for Diagnostics.
    pub logs_dir: Option<String>,
}

/// The person's account (WIT-32). It never carries a token, and signing in never connects GitHub repositories.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountDto {
    /// `signed_out` or `signed_in`.
    pub state: &'static str,
    /// Whether the session is kept for the next run.
    pub remembered: bool,
    /// The session just ended because the account service would not renew it.
    pub expired: bool,
    pub profile: Option<AccountProfileDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountProfileDto {
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub identities: Vec<AccountIdentityDto>,
}

#[derive(Debug, Serialize)]
pub struct AccountIdentityDto {
    pub id: String,
    /// `google` or `github`.
    pub provider: &'static str,
    pub email: Option<String>,
}

impl From<&AccountView> for AccountDto {
    fn from(view: &AccountView) -> Self {
        Self {
            state: match view.state {
                AccountState::SignedOut => "signed_out",
                AccountState::SignedIn => "signed_in",
            },
            remembered: view.remembered,
            expired: view.expired,
            profile: view.profile.as_ref().map(|profile| AccountProfileDto {
                display_name: profile.display_name.clone(),
                email: profile.email.clone(),
                identities: profile
                    .identities
                    .iter()
                    .map(|identity| AccountIdentityDto {
                        id: identity.identity_id.clone(),
                        provider: identity.provider.as_str(),
                        email: identity.email.clone(),
                    })
                    .collect(),
            }),
        }
    }
}

// ------------------------------------------------------------ github --

/// The GitHub connection (session 06, ADR 0041). A different authorization from the account: it carries no token,
/// only whether Cortex is connected, as whom, and the permission a connection uses.
#[derive(Debug, Serialize)]
pub struct GitHubDto {
    /// `not_connected`, `connected` or `expired`.
    pub state: &'static str,
    pub login: Option<String>,
    /// Whether the authorization is kept for the next run.
    pub remembered: bool,
    /// The GitHub App permissions a connection uses: what the consent shows.
    pub permissions: Vec<GitHubPermissionDto>,
    /// A connection never writes to GitHub.
    pub writes: bool,
    /// Where the person revokes the authorization at GitHub.
    pub revoke_url: &'static str,
}

#[derive(Debug, Serialize)]
pub struct GitHubPermissionDto {
    pub name: &'static str,
    pub level: &'static str,
}

impl From<&GitHubView> for GitHubDto {
    fn from(view: &GitHubView) -> Self {
        Self {
            state: match view.state {
                GitHubState::NotConnected => "not_connected",
                GitHubState::Connected => "connected",
                GitHubState::Expired => "expired",
            },
            login: view.login.clone(),
            remembered: view.remembered,
            permissions: view
                .permissions
                .iter()
                .map(|(name, level)| GitHubPermissionDto { name, level })
                .collect(),
            writes: view.writes,
            revoke_url: view.revoke_url,
        }
    }
}

/// What the person does at GitHub to finish a connection.
#[derive(Debug, Serialize)]
pub struct ConnectPromptDto {
    pub user_code: String,
    pub verification_uri: String,
    /// Unix milliseconds.
    pub expires_at: i64,
}

impl From<&ConnectPrompt> for ConnectPromptDto {
    fn from(prompt: &ConnectPrompt) -> Self {
        Self {
            user_code: prompt.user_code.clone(),
            verification_uri: prompt.verification_uri.clone(),
            expires_at: prompt.expires_at.as_unix_millis(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RemoteRepositoryDto {
    pub id: u64,
    /// `owner/name`.
    pub full_name: String,
    pub private: bool,
    pub default_branch: String,
    pub html_url: String,
}

#[derive(Debug, Serialize)]
pub struct RepositoryListDto {
    pub repositories: Vec<RemoteRepositoryDto>,
    /// Installations of the App the person can use; 0 means it is not installed anywhere yet.
    pub installations: usize,
    /// There were more repositories than Cortex lists.
    pub truncated: bool,
}

impl From<&RepositoryList> for RepositoryListDto {
    fn from(list: &RepositoryList) -> Self {
        Self {
            repositories: list
                .repositories
                .iter()
                .map(|repository| RemoteRepositoryDto {
                    id: repository.id,
                    full_name: repository.full_name.clone(),
                    private: repository.private,
                    default_branch: repository.default_branch.clone(),
                    html_url: repository.html_url.clone(),
                })
                .collect(),
            installations: list.installations,
            truncated: list.truncated,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RemoteBranchDto {
    pub name: String,
    /// The full id of the branch's tip on GitHub.
    pub head: String,
}

#[derive(Debug, Serialize)]
pub struct BranchListDto {
    pub branches: Vec<RemoteBranchDto>,
    pub truncated: bool,
}

impl From<&BranchList> for BranchListDto {
    fn from(list: &BranchList) -> Self {
        Self {
            branches: list
                .branches
                .iter()
                .map(|branch| RemoteBranchDto {
                    name: branch.name.clone(),
                    head: branch.head.clone(),
                })
                .collect(),
            truncated: list.truncated,
        }
    }
}

/// The repository and branch a project follows on GitHub.
#[derive(Debug, Serialize)]
pub struct GitHubLinkDto {
    pub repository_id: u64,
    pub full_name: String,
    pub branch: String,
}

impl From<&GitHubLink> for GitHubLinkDto {
    fn from(link: &GitHubLink) -> Self {
        Self {
            repository_id: link.repository_id,
            full_name: link.full_name.clone(),
            branch: link.branch.clone(),
        }
    }
}

/// What GitHub says about the linked branch, apart from what Git says locally.
#[derive(Debug, Serialize)]
pub struct RemoteCheckDto {
    /// `not_linked`, `not_connected`, `same`, `differs`, `no_local_commit` or `failed`.
    pub state: &'static str,
    /// The full id of the branch's tip on GitHub, set while the check worked.
    pub head: Option<String>,
    /// Why the check failed, set exactly while `state` is `failed`.
    pub error: Option<ErrorDto>,
}

/// A project's link and both sources of truth: Git for the working tree, GitHub for the remote branch. Each source
/// reports its own failure, so the local state is always shown.
#[derive(Debug, Serialize)]
pub struct ProjectGitHubDto {
    pub link: Option<GitHubLinkDto>,
    pub local_branch: Option<String>,
    /// The short id of the local `HEAD`.
    pub local_head: Option<String>,
    pub local_error: Option<ErrorDto>,
    pub remote: RemoteCheckDto,
}

impl From<&ProjectGitHub> for ProjectGitHubDto {
    fn from(status: &ProjectGitHub) -> Self {
        let remote = match &status.remote {
            RemoteCheck::NotLinked => ("not_linked", None, None),
            RemoteCheck::NotConnected => ("not_connected", None, None),
            RemoteCheck::Checked { head, comparison } => (
                match comparison {
                    HeadComparison::Same => "same",
                    HeadComparison::Differs => "differs",
                    HeadComparison::NoLocalCommit => "no_local_commit",
                },
                Some(head.clone()),
                None,
            ),
            RemoteCheck::Failed(error) => ("failed", None, Some(ErrorDto::from(error))),
        };
        Self {
            link: status.link.as_ref().map(GitHubLinkDto::from),
            local_branch: status.local_branch.clone(),
            local_head: status.local_head.clone(),
            local_error: status.local_error.as_ref().map(ErrorDto::from),
            remote: RemoteCheckDto {
                state: remote.0,
                head: remote.1,
                error: remote.2,
            },
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ChangedFileDto {
    /// Relative to the top of the repository; what a diff is asked with.
    pub path: String,
    /// `path` with every control or hidden character shown as `?`.
    pub display_path: String,
    pub original_path: Option<String>,
    /// `added`, `modified`, `deleted`, `renamed`, `copied`, `type_changed`, `untracked` or `conflicted`.
    pub kind: &'static str,
    pub staged: bool,
    pub unstaged: bool,
}

/// The working tree as Git reports it now.
#[derive(Debug, Serialize)]
pub struct RepositoryChangesDto {
    pub branch: Option<String>,
    pub detached: bool,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub head: Option<String>,
    pub files: Vec<ChangedFileDto>,
    /// More files changed than the list holds, or Git's answer was cut.
    pub truncated: bool,
    pub clean: bool,
}

impl From<&RepositoryChanges> for RepositoryChangesDto {
    fn from(changes: &RepositoryChanges) -> Self {
        Self {
            branch: changes.branch.clone(),
            detached: changes.detached,
            upstream: changes.upstream.clone(),
            ahead: changes.ahead,
            behind: changes.behind,
            head: changes.head.clone(),
            files: changes
                .files
                .iter()
                .map(|file| ChangedFileDto {
                    path: file.path.clone(),
                    display_path: display_path(&file.path),
                    original_path: file.original_path.clone(),
                    kind: match file.kind {
                        ChangeKind::Added => "added",
                        ChangeKind::Modified => "modified",
                        ChangeKind::Deleted => "deleted",
                        ChangeKind::Renamed => "renamed",
                        ChangeKind::Copied => "copied",
                        ChangeKind::TypeChanged => "type_changed",
                        ChangeKind::Untracked => "untracked",
                        ChangeKind::Conflicted => "conflicted",
                    },
                    staged: file.staged,
                    unstaged: file.unstaged,
                })
                .collect(),
            truncated: changes.truncated,
            clean: changes.is_clean(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct CommitDto {
    pub id: String,
    pub short_id: String,
    pub author: String,
    /// ISO 8601.
    pub date: String,
    pub subject: String,
}

impl From<&CommitSummary> for CommitDto {
    fn from(commit: &CommitSummary) -> Self {
        Self {
            id: commit.id.clone(),
            short_id: commit.short_id.clone(),
            author: commit.author.clone(),
            date: commit.date.clone(),
            subject: commit.subject.clone(),
        }
    }
}

/// The diff of one file, cleaned and bounded: for the person's screen only.
#[derive(Debug, Serialize)]
pub struct FileDiffDto {
    pub path: String,
    pub lines: Vec<String>,
    pub truncated: bool,
    pub binary: bool,
    /// Something shaped like a secret was replaced by `[REDACTED]`.
    pub secrets_masked: bool,
}

impl From<&FileDiff> for FileDiffDto {
    fn from(diff: &FileDiff) -> Self {
        Self {
            path: diff.path.clone(),
            lines: diff.lines.clone(),
            truncated: diff.truncated,
            binary: diff.binary,
            secrets_masked: diff.secrets_masked,
        }
    }
}

/// The latest snapshot of a project (ADR 0043).
#[derive(Debug, Serialize)]
pub struct SnapshotDto {
    pub project_id: String,
    pub project_name: String,
    pub snapshot_id: String,
    pub taken_at: String,
    /// `session` (before the project's first session) or `restore` (before a restore).
    pub reason: &'static str,
    pub files: u32,
    pub bytes: u64,
}

impl From<&SnapshotView> for SnapshotDto {
    fn from(view: &SnapshotView) -> Self {
        Self {
            project_id: view.project_id.as_str().to_owned(),
            project_name: view.project_name.clone(),
            snapshot_id: view.snapshot.snapshot_id.clone(),
            taken_at: view.snapshot.taken_at.to_rfc3339(),
            reason: view.snapshot.reason.as_str(),
            files: view.snapshot.files,
            bytes: view.snapshot.bytes,
        }
    }
}

/// What a restore did to one project.
#[derive(Debug, Serialize)]
pub struct RestoredProjectDto {
    pub project_id: String,
    pub project_name: String,
    pub taken_at: String,
    pub restored: u32,
    pub removed: u32,
    /// Files it could not replace or delete (the first few).
    pub failed: Vec<String>,
}

impl From<&RestoredProject> for RestoredProjectDto {
    fn from(restored: &RestoredProject) -> Self {
        Self {
            project_id: restored.project_id.as_str().to_owned(),
            project_name: restored.project_name.clone(),
            taken_at: restored.snapshot.taken_at.to_rfc3339(),
            restored: restored.report.restored,
            removed: restored.report.removed,
            failed: restored.report.failed.clone(),
        }
    }
}

/// What `usage_snapshot` answers (ADR 0042): what each CLI reports about its
/// plan limits, as it reports it. Nothing here is estimated: a CLI with no
/// data is `unavailable` and says why.
#[derive(Debug, Serialize)]
pub struct UsageDto {
    pub runtimes: Vec<RuntimeUsageDto>,
}

impl From<&UsageSnapshot> for UsageDto {
    fn from(snapshot: &UsageSnapshot) -> Self {
        Self {
            runtimes: snapshot.runtimes.iter().map(RuntimeUsageDto::from).collect(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RuntimeUsageDto {
    pub runtime_id: String,
    pub display_name: String,
    /// A read of this CLI is running now.
    pub refreshing: bool,
    /// `checking` (nothing read yet), `available` or `unavailable`.
    pub status: &'static str,
    /// Percentage limits the CLI reports; empty when it gives no denominator.
    pub windows: Vec<UsageWindowDto>,
    pub amounts: Vec<UsageAmountDto>,
    pub plan: Option<String>,
    pub consumption: Option<UsageConsumptionDto>,
    pub balance_usd: Option<f64>,
    pub policy: Option<String>,
    /// When what is shown was true (RFC 3339).
    pub observed_at: Option<String>,
    /// Older than the CLI keeps its readings fresh.
    pub stale: bool,
    /// Why the latest read failed, when the numbers are from an earlier one.
    pub note: Option<String>,
    /// `unavailable`: why, what to do and a command to copy.
    pub reason: Option<String>,
    pub hint: Option<String>,
    pub command: Option<String>,
    /// What Cortex's agents on this runtime used since the Core started
    /// (ADR 0047); `null` before their first turn.
    pub agents: Option<AgentsUsageDto>,
}

impl From<&RuntimeUsage> for RuntimeUsageDto {
    fn from(runtime: &RuntimeUsage) -> Self {
        let mut dto = Self {
            runtime_id: runtime.runtime_id.clone(),
            display_name: runtime.display_name.clone(),
            refreshing: runtime.refreshing,
            status: "checking",
            windows: Vec::new(),
            amounts: Vec::new(),
            plan: None,
            consumption: None,
            balance_usd: None,
            policy: None,
            observed_at: None,
            stale: false,
            note: None,
            reason: None,
            hint: None,
            command: None,
            agents: runtime.agents.as_ref().map(AgentsUsageDto::from),
        };
        match &runtime.state {
            UsageState::Checking => {}
            UsageState::Available {
                reading,
                stale,
                note,
            } => {
                dto.status = "available";
                dto.windows = reading.windows.iter().map(UsageWindowDto::from).collect();
                dto.amounts = reading.amounts.iter().map(UsageAmountDto::from).collect();
                dto.plan = reading.plan.clone();
                dto.consumption = reading.consumption.as_ref().map(UsageConsumptionDto::from);
                dto.balance_usd = reading.balance_usd;
                dto.policy = reading.policy.clone();
                dto.observed_at = Some(reading.observed_at.to_rfc3339());
                dto.stale = *stale;
                dto.note = note.clone();
            }
            UsageState::Unavailable(problem) => {
                dto.status = "unavailable";
                dto.reason = Some(problem.reason.clone());
                dto.hint = problem.hint.clone();
                dto.command = problem.command.clone();
            }
        }
        dto
    }
}

#[derive(Debug, Serialize)]
pub struct UsageAmountDto {
    pub label: String,
    pub remaining: f64,
    pub resets_at: Option<String>,
}

impl From<&UsageAmount> for UsageAmountDto {
    fn from(amount: &UsageAmount) -> Self {
        Self {
            label: amount.label().to_owned(),
            remaining: amount.remaining(),
            resets_at: amount.resets_at().map(Timestamp::to_rfc3339),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UsageWindowDto {
    /// `5h`, `Weekly`, `Monthly`, ...
    pub label: String,
    pub duration_minutes: Option<u32>,
    pub used_percent: f64,
    /// Exactly `100 - used_percent`.
    pub remaining_percent: f64,
    pub resets_at: Option<String>,
}

impl From<&UsageWindow> for UsageWindowDto {
    fn from(window: &UsageWindow) -> Self {
        Self {
            label: window.label(),
            duration_minutes: window.duration_minutes(),
            used_percent: window.used_percent(),
            remaining_percent: window.remaining_percent(),
            resets_at: window.resets_at().map(Timestamp::to_rfc3339),
        }
    }
}

/// The accounts of the CLIs (ADR 0059). Holds no credential.
#[derive(Debug, Serialize)]
pub struct CliAccountsDto {
    pub settings: AccountSettings,
    /// The runtimes accounts can be added to.
    pub runtimes: Vec<String>,
    pub accounts: Vec<CliAccountDto>,
}

#[derive(Debug, Serialize)]
pub struct CliAccountDto {
    pub account_id: String,
    pub runtime_id: String,
    pub label: String,
    /// The CLI's own login, which Cortex neither signs in nor removes.
    pub default_login: bool,
    pub enabled: bool,
    /// `signed_in`, `expired`, `signed_out`, `login_required`, `api_key` or
    /// `unknown`.
    pub auth_state: &'static str,
    pub email: Option<String>,
    pub plan: Option<String>,
    pub windows: Vec<UsageWindowDto>,
    pub resets_at: Option<String>,
    pub checked_at: Option<String>,
    pub quota_error: Option<String>,
    /// `null` while the account can take work.
    pub unavailable_reason: Option<String>,
    pub selected: bool,
    pub next: bool,
    pub agent_ids: Vec<String>,
    pub pinned_agent_ids: Vec<String>,
}

impl From<&CliAccountsView> for CliAccountsDto {
    fn from(view: &CliAccountsView) -> Self {
        Self {
            settings: view.settings,
            runtimes: view.runtimes.clone(),
            accounts: view.accounts.iter().map(CliAccountDto::from).collect(),
        }
    }
}

impl From<&CliAccountView> for CliAccountDto {
    fn from(view: &CliAccountView) -> Self {
        let ids = |ids: &[cortex_application::AgentId]| {
            ids.iter().map(|id| id.as_str().to_owned()).collect()
        };
        Self {
            account_id: view.account.account_id.clone(),
            runtime_id: view.account.runtime_id.clone(),
            label: view.account.label.clone(),
            default_login: view.account.is_default(),
            enabled: view.account.enabled,
            auth_state: view.probe.auth.as_str(),
            email: view.probe.email.clone(),
            plan: view.probe.plan.clone(),
            windows: view
                .reading
                .iter()
                .flat_map(|reading| &reading.windows)
                .map(UsageWindowDto::from)
                .collect(),
            resets_at: view.resets_at.map(Timestamp::to_rfc3339),
            checked_at: view.checked_at.map(Timestamp::to_rfc3339),
            quota_error: view.quota_error.clone(),
            unavailable_reason: view.unavailable_reason.clone(),
            selected: view.selected,
            next: view.next,
            agent_ids: ids(&view.agents),
            pinned_agent_ids: ids(&view.pinned),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct UsageConsumptionDto {
    pub period_days: u32,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct AgentsUsageDto {
    /// When the sum started (RFC 3339).
    pub since: String,
    pub turns: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// At list price, as the CLI computes it; `null` when a turn came without
    /// its cost.
    pub cost_usd: Option<f64>,
}

impl From<&AgentsUsage> for AgentsUsageDto {
    fn from(agents: &AgentsUsage) -> Self {
        Self {
            since: agents.since.to_rfc3339(),
            turns: agents.turns,
            input_tokens: agents.input_tokens,
            output_tokens: agents.output_tokens,
            cost_usd: agents.cost_usd,
        }
    }
}

impl From<&UsageConsumption> for UsageConsumptionDto {
    fn from(consumption: &UsageConsumption) -> Self {
        Self {
            period_days: consumption.period_days,
            input_tokens: consumption.input_tokens,
            output_tokens: consumption.output_tokens,
            cost_usd: consumption.cost_usd,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt;

    use cortex_application::{
        AgentId, ProcessId, ProcessOwner, ProcessSnapshot, ProcessState, SessionId, StepProgress,
        TaskId, Timestamp, WorkPhase, WorkSnapshot, WorkTurn,
    };
    use serde_json::json;

    use super::*;
    use crate::test_support::Harness;

    /// The work snapshot has the fields of the `agent.phase_changed` and
    /// `agent.progress_changed` payloads, with the stable ids (ADR 0018).
    #[test]
    fn the_work_of_an_agent_serializes_with_the_ids_the_window_maps() {
        let work = AgentWork {
            snapshot: WorkSnapshot {
                revision: 7,
                turn: WorkTurn::Running,
                phase: Some(WorkPhase::RunningTests),
                progress: Some(StepProgress {
                    completed: 1,
                    total: 3,
                }),
                updated_at: Some(Timestamp::from_unix_millis(1_000)),
            },
            session_id: Some(SessionId::from_string("session-1")),
            execution_id: None,
            task_id: Some(TaskId::from_string("task-1")),
        };

        assert_eq!(
            serde_json::to_value(AgentWorkDto::from(&work)).unwrap(),
            json!({
                "revision": 7,
                "turn": "running",
                "phase": "running_tests",
                "progress": {"completed": 1, "total": 3},
                "session_id": "session-1",
                "execution_id": null,
                "task_id": "task-1",
                "updated_at": Timestamp::from_unix_millis(1_000).to_rfc3339(),
            })
        );
    }

    /// A recorded Router decision as the Tasks screen reads it: the mode and
    /// the `routing.*` codes as strings, absent values as `null`.
    #[test]
    fn a_routing_decision_serializes_as_the_tasks_screen_reads_it() {
        let decision: RoutingDecision = serde_json::from_value(json!({
            "decision_id": "decision-1",
            "task_id": "task-1",
            "decided_at": 1_000,
            "correlation_id": "corr-1",
            "mode": "policy",
            "considered": [
                {"agent_id": "a1", "runtime_id": "claude-code"},
                {"agent_id": "a2", "runtime_id": "codex"}
            ],
            "excluded": [{"agent_id": "a2", "runtime_id": "codex",
                          "code": "routing.denied_by_rule", "message": "denied by rule no-codex",
                          "rule": "no-codex"}],
            "selected": {"agent_id": "a1", "runtime_id": "claude-code"},
            "fallbacks": [],
            "reasons": ["mode policy"]
        }))
        .unwrap();

        assert_eq!(
            serde_json::to_value(RoutingDecisionDto::from(&decision)).unwrap(),
            json!({
                "decision_id": "decision-1",
                "mode": "policy",
                "decided_at": Timestamp::from_unix_millis(1_000).to_rfc3339(),
                "considered": [
                    {"agent_id": "a1", "runtime_id": "claude-code"},
                    {"agent_id": "a2", "runtime_id": "codex"}
                ],
                "excluded": [{"agent_id": "a2", "runtime_id": "codex",
                              "code": "routing.denied_by_rule",
                              "message": "denied by rule no-codex", "rule": "no-codex",
                              "missing": []}],
                "selected": {"agent_id": "a1", "runtime_id": "claude-code"},
                // Recorded before the selection codes (ADR 0029).
                "selected_by": null,
                "fallbacks": [],
                "rule_applied": null,
                "reasons": ["mode policy"],
            })
        );
    }

    /// One link of an error chain, like the causes a failing adapter wraps.
    #[derive(Debug)]
    struct Layer {
        text: &'static str,
        source: Option<Box<dyn Error + Send + Sync>>,
    }

    impl fmt::Display for Layer {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.text)
        }
    }

    impl Error for Layer {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            self.source
                .as_deref()
                .map(|source| source as &(dyn Error + 'static))
        }
    }

    /// The JSON the UI receives is the contract of ADR 0004/0005, not the Domain's
    /// own shape: the owner is nested, `kind` is `runtime` and memory is `null`.
    #[test]
    fn a_process_serializes_as_the_adr_contract() {
        let snapshot = ProcessSnapshot {
            process_id: ProcessId::from_string("process-1"),
            pid: 4242,
            parent_pid: 100,
            command: "claude.exe -p".to_owned(),
            owner: ProcessOwner {
                session_id: SessionId::from_string("session-1"),
                agent_id: AgentId::from_string("agent-1"),
            },
            state: ProcessState::Running,
            started_at: Timestamp::from_unix_millis(1_000),
            memory_bytes: Some(236 * 1024 * 1024),
        };

        let dto = ProcessDto::from(&snapshot);

        assert_eq!(
            serde_json::to_value(&dto).unwrap(),
            json!({
                "process_id": "process-1",
                "pid": 4242,
                "parent_pid": 100,
                "command": "claude.exe -p",
                "owner": {"agent_id": "agent-1", "session_id": "session-1"},
                "kind": "runtime",
                "state": "RUNNING",
                "started_at": "1970-01-01T00:00:01.000Z",
                "memory_bytes": 247_463_936,
            })
        );
        let unknown = ProcessSnapshot {
            memory_bytes: None,
            ..snapshot
        };
        assert_eq!(
            serde_json::to_value(ProcessDto::from(&unknown)).unwrap()["memory_bytes"],
            Value::Null
        );
    }

    /// The RFC 4648 test vectors, plus bytes that are not text.
    #[test]
    fn terminal_bytes_travel_as_base64() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
            (&[0x00, 0xFF, 0xFE, 0x1B, 0x5B], "AP/+G1s="),
        ] {
            assert_eq!(base64(bytes), text);
        }
    }

    #[test]
    fn a_terminal_slice_serializes_as_the_adr_contract() {
        let slice = TerminalSlice {
            data: vec![0xE2, 0x82, 0x1B, b'['],
            next: 41,
            dropped: 3,
            ended: true,
        };

        assert_eq!(
            serde_json::to_value(TerminalSliceDto::from(&slice)).unwrap(),
            json!({"data": "4oIbWw==", "next": 41, "dropped": 3, "ended": true})
        );
    }

    #[test]
    fn an_error_keeps_its_fields_and_the_whole_chain_of_causes() {
        // The host cannot build a correlation id (that is Domain), so it
        // borrows the one of a real error.
        let harness = Harness::start();
        let real = harness
            .api()
            .get_agent(&AgentId::from_string("missing"))
            .unwrap_err();
        let error = CortexError::new(
            "storage.write_failed",
            ErrorCategory::Integration,
            "The record could not be saved",
            real.correlation_id(),
        )
        .with_remediation("Free some disk space.")
        .with_cause(Layer {
            text: "write failed",
            source: Some(Box::new(Layer {
                text: "disk full",
                source: None,
            })),
        });

        let dto = ErrorDto::from(&error);

        assert_eq!(
            serde_json::to_value(&dto).unwrap(),
            json!({
                "code": "storage.write_failed",
                "category": "integration",
                "message": "The record could not be saved",
                "remediation": "Free some disk space.",
                "causes": ["write failed", "disk full"],
                "correlation_id": real.correlation_id().to_string(),
            })
        );
    }

    /// The account the window receives has exactly the fields of the contract, and nothing of the session.
    #[test]
    fn an_account_serializes_with_the_contract_fields_and_no_token() {
        use cortex_application::{LinkedIdentity, Profile, Provider};

        let signed_out = AccountView {
            state: AccountState::SignedOut,
            profile: None,
            remembered: false,
            expired: true,
        };
        assert_eq!(
            serde_json::to_value(AccountDto::from(&signed_out)).unwrap(),
            json!({
                "state": "signed_out",
                "remembered": false,
                "expired": true,
                "profile": null,
            })
        );

        let signed_in = AccountView {
            state: AccountState::SignedIn,
            profile: Some(Profile {
                user_id: "user-1".to_owned(),
                display_name: Some("Ada".to_owned()),
                email: None,
                identities: vec![
                    LinkedIdentity {
                        identity_id: "identity-g".to_owned(),
                        provider: Provider::Google,
                        email: None,
                    },
                    LinkedIdentity {
                        identity_id: "identity-h".to_owned(),
                        provider: Provider::GitHub,
                        email: None,
                    },
                ],
                avatar_url: Some("https://lh3.googleusercontent.com/a/photo".to_owned()),
            }),
            remembered: true,
            expired: false,
        };
        let value = serde_json::to_value(AccountDto::from(&signed_in)).unwrap();
        assert_eq!(
            value,
            json!({
                "state": "signed_in",
                "remembered": true,
                "expired": false,
                "profile": {
                    "displayName": "Ada",
                    "email": null,
                    "identities": [
                        {"id": "identity-g", "provider": "google", "email": null},
                        {"id": "identity-h", "provider": "github", "email": null},
                    ],
                },
            })
        );
        // The user id and the picture's address stay on the Rust side: the window has no use for them.
        let text = value.to_string();
        for absent in ["user-1", "token", "userId", "googleusercontent", "avatar"] {
            assert!(!text.contains(absent), "{absent} in {text}");
        }
    }

    /// The GitHub connection reaches the window as names and states only (session 06, ADR 0041): no token, no
    /// device code, and a failed remote check keeps the local state beside it.
    #[test]
    fn the_github_dtos_serialize_with_the_contract_fields_and_no_secret() {
        use cortex_application::{
            ChangeKind, ChangedFile, GitHubLink, GitHubState, GitHubView, HeadComparison,
            ProjectGitHub, RemoteCheck, RepositoryChanges,
        };

        let view = GitHubView {
            state: GitHubState::Expired,
            login: None,
            remembered: false,
            permissions: vec![("metadata", "read")],
            writes: false,
            revoke_url: "https://github.com/settings/apps/authorizations",
        };
        assert_eq!(
            serde_json::to_value(GitHubDto::from(&view)).unwrap(),
            json!({
                "state": "expired",
                "login": null,
                "remembered": false,
                "permissions": [{"name": "metadata", "level": "read"}],
                "writes": false,
                "revoke_url": "https://github.com/settings/apps/authorizations",
            })
        );

        let harness = Harness::start();
        let real = harness
            .api()
            .get_agent(&AgentId::from_string("missing"))
            .unwrap_err();
        let status = ProjectGitHub {
            link: Some(GitHubLink {
                repository_id: 7,
                full_name: "acme/widgets".to_owned(),
                branch: "main".to_owned(),
            }),
            local_branch: Some("feature/x".to_owned()),
            local_head: Some("abc1234".to_owned()),
            local_error: None,
            remote: RemoteCheck::Failed(CortexError::new(
                "github.rate_limited",
                ErrorCategory::Integration,
                "GitHub is limiting requests for now",
                real.correlation_id(),
            )),
        };
        let value = serde_json::to_value(ProjectGitHubDto::from(&status)).unwrap();
        assert_eq!(value["remote"]["state"], "failed");
        assert_eq!(value["remote"]["error"]["code"], "github.rate_limited");
        assert_eq!(value["local_branch"], "feature/x");
        assert_eq!(value["link"]["full_name"], "acme/widgets");
        let same = ProjectGitHub {
            remote: RemoteCheck::Checked {
                head: "abc1234def".to_owned(),
                comparison: HeadComparison::Same,
            },
            ..status
        };
        let same = serde_json::to_value(ProjectGitHubDto::from(&same)).unwrap();
        assert_eq!(
            same["remote"],
            json!({"state": "same", "head": "abc1234def", "error": null})
        );

        let changes = RepositoryChanges {
            branch: Some("main".to_owned()),
            head: Some("abc1234".to_owned()),
            files: vec![ChangedFile {
                path: "src/new name.rs".to_owned(),
                original_path: Some("src/old\u{202e}name.rs".to_owned()),
                kind: ChangeKind::Renamed,
                staged: true,
                unstaged: false,
            }],
            ..RepositoryChanges::default()
        };
        let value = serde_json::to_value(RepositoryChangesDto::from(&changes)).unwrap();
        assert_eq!(
            value["files"][0],
            json!({
                "path": "src/new name.rs",
                "display_path": "src/new name.rs",
                "original_path": "src/old\u{202e}name.rs",
                "kind": "renamed",
                "staged": true,
                "unstaged": false,
            })
        );
        assert_eq!(value["clean"], false);
        assert_eq!(value["truncated"], false);
    }
}

// ------------------------------------------------------------ collaboration --

/// An Agent of a collaborating project and how it stands (WIT-22): what the
/// Collaboration section of the right panel lists.
#[derive(Debug, Serialize)]
pub struct ParticipantDto {
    pub agent_id: String,
    pub display_name: String,
    pub runtime_id: String,
    pub state: &'static str,
    /// `joined`, `needs_restart`, `not_running`, `unsupported` or `terminal`.
    pub standing: &'static str,
    pub can_message: bool,
    pub can_delegate: bool,
}

impl From<&Participant> for ParticipantDto {
    fn from(participant: &Participant) -> Self {
        Self {
            agent_id: participant.agent_id.as_str().to_owned(),
            display_name: participant.display_name.clone(),
            runtime_id: participant.runtime_id.clone(),
            state: participant.state.as_str(),
            standing: participant.standing.as_str(),
            can_message: participant.can_message,
            can_delegate: participant.can_delegate,
        }
    }
}

/// A delegation and where it stands.
#[derive(Debug, Serialize)]
pub struct DelegationDto {
    pub delegation_id: String,
    pub from_agent_id: String,
    pub from_name: String,
    pub to_agent_id: String,
    pub to_name: String,
    pub title: String,
    /// `waiting`, `running`, `completed`, `awaiting_approval`, `failed` or
    /// `cancelled`.
    pub state: &'static str,
    pub objective_id: String,
    pub task_id: String,
    /// What the delegate wrote: data from another agent, shown as such.
    pub answer: Option<String>,
    pub reason: Option<String>,
    pub created_at: String,
    pub outcome_delivered_at: Option<String>,
}

impl From<&DelegationView> for DelegationDto {
    fn from(view: &DelegationView) -> Self {
        let delegation = &view.delegation;
        Self {
            delegation_id: delegation.delegation_id().as_str().to_owned(),
            from_agent_id: delegation.from().as_str().to_owned(),
            from_name: view.from_name.clone(),
            to_agent_id: delegation.to().as_str().to_owned(),
            to_name: view.to_name.clone(),
            title: delegation.title().to_owned(),
            state: view.state,
            objective_id: delegation.objective_id().as_str().to_owned(),
            task_id: delegation.task_id().as_str().to_owned(),
            answer: view.answer.clone(),
            reason: view.reason.clone(),
            created_at: delegation.created_at().to_rfc3339(),
            outcome_delivered_at: delegation.notified_at().map(|at| at.to_rfc3339()),
        }
    }
}

/// A message of the project's channel as the feed shows it: who, to whom, its
/// kind and state, and the start of its text (the whole text stays in the Core).
#[derive(Debug, Serialize)]
pub struct CollaborationMessageDto {
    pub message_id: String,
    pub sequence: u64,
    /// `user`, `core` or `agent`.
    pub from_kind: &'static str,
    pub from_agent_id: Option<String>,
    pub to_agent_id: String,
    pub kind: &'static str,
    /// `PENDING`, `ACKED` or `EXPIRED`.
    pub state: &'static str,
    pub preview: String,
    pub sent_at: String,
}

/// How many characters of a message the feed keeps.
const MESSAGE_PREVIEW_CHARS: usize = 160;

impl From<&Message> for CollaborationMessageDto {
    fn from(message: &Message) -> Self {
        let (from_kind, from_agent_id) = match message.sender() {
            MessageSender::User => ("user", None),
            MessageSender::Core => ("core", None),
            MessageSender::Agent { agent_id, .. } => ("agent", Some(agent_id.as_str().to_owned())),
        };
        Self {
            message_id: message.message_id().as_str().to_owned(),
            sequence: message.sequence(),
            from_kind,
            from_agent_id,
            to_agent_id: message.reader().as_str().to_owned(),
            kind: message.kind().as_str(),
            state: message.state().as_str(),
            preview: message.body().chars().take(MESSAGE_PREVIEW_CHARS).collect(),
            sent_at: message.sent_at().to_rfc3339(),
        }
    }
}

/// Why collaboration cannot work now: a stable code and a sentence.
#[derive(Debug, Serialize)]
pub struct CollaborationProblemDto {
    pub code: &'static str,
    pub message: String,
}

/// The collaboration of one project: the switch, its problem if any, who takes
/// part and the latest delegations and messages (WIT-22, ADR 0037).
#[derive(Debug, Serialize)]
pub struct CollaborationDto {
    pub project_id: String,
    pub enabled: bool,
    pub problem: Option<CollaborationProblemDto>,
    pub skill_name: &'static str,
    pub skill_version: &'static str,
    pub participants: Vec<ParticipantDto>,
    pub delegations: Vec<DelegationDto>,
    pub messages: Vec<CollaborationMessageDto>,
}

impl From<&CollaborationView> for CollaborationDto {
    fn from(view: &CollaborationView) -> Self {
        Self {
            project_id: view.project_id.as_str().to_owned(),
            enabled: view.enabled,
            problem: view
                .problem
                .as_ref()
                .map(|(code, message)| CollaborationProblemDto {
                    code,
                    message: message.clone(),
                }),
            skill_name: view.skill_name,
            skill_version: view.skill_version,
            participants: view.participants.iter().map(ParticipantDto::from).collect(),
            delegations: view.delegations.iter().map(DelegationDto::from).collect(),
            messages: view
                .messages
                .iter()
                .map(CollaborationMessageDto::from)
                .collect(),
        }
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn usage_serializes_the_numbers_the_cli_gave_and_nothing_it_did_not() {
        use cortex_application::{UsageReading, UsageUnavailable};

        let reading = UsageReading {
            windows: vec![
                UsageWindow::new(23.5, Some(300), Some(Timestamp::from_unix_millis(1_000)))
                    .unwrap(),
            ],
            amounts: Vec::new(),
            plan: Some("plus".to_owned()),
            consumption: None,
            balance_usd: None,
            policy: None,
            observed_at: Timestamp::from_unix_millis(500),
        };
        let snapshot = UsageSnapshot {
            runtimes: vec![
                RuntimeUsage {
                    runtime_id: "codex".to_owned(),
                    display_name: "Codex".to_owned(),
                    refreshing: false,
                    state: UsageState::Available {
                        reading,
                        stale: true,
                        note: Some("No network".to_owned()),
                    },
                    agents: None,
                },
                RuntimeUsage {
                    runtime_id: "claude-code".to_owned(),
                    display_name: "Claude Code".to_owned(),
                    refreshing: true,
                    state: UsageState::Unavailable(
                        UsageUnavailable::new("usage.bridge_missing", "Not connected")
                            .with_hint("Set the status line")
                            .with_command("powershell -File x.ps1"),
                    ),
                    agents: Some(AgentsUsage {
                        since: Timestamp::from_unix_millis(250),
                        turns: 2,
                        input_tokens: 116_635,
                        output_tokens: 8,
                        cost_usd: Some(0.015_471),
                    }),
                },
                RuntimeUsage {
                    runtime_id: "opencode".to_owned(),
                    display_name: "OpenCode".to_owned(),
                    refreshing: true,
                    state: UsageState::Checking,
                    agents: None,
                },
            ],
        };

        let value = serde_json::to_value(UsageDto::from(&snapshot)).unwrap();

        assert_eq!(
            value["runtimes"][0],
            json!({
                "runtime_id": "codex",
                "display_name": "Codex",
                "refreshing": false,
                "status": "available",
                "windows": [{
                    "label": "5h",
                    "duration_minutes": 300,
                    "used_percent": 23.5,
                    "remaining_percent": 76.5,
                    "resets_at": "1970-01-01T00:00:01.000Z",
                }],
                "amounts": [],
                "plan": "plus",
                "consumption": null,
                "balance_usd": null,
                "policy": null,
                "observed_at": "1970-01-01T00:00:00.500Z",
                "stale": true,
                "note": "No network",
                "reason": null,
                "hint": null,
                "command": null,
                "agents": null,
            })
        );
        let claude = &value["runtimes"][1];
        assert_eq!(
            claude["agents"],
            json!({
                "since": "1970-01-01T00:00:00.250Z",
                "turns": 2,
                "input_tokens": 116_635,
                "output_tokens": 8,
                "cost_usd": 0.015_471,
            }),
            "the turns of the agents show even while the CLI's limits are unavailable"
        );
        assert_eq!(claude["status"], "unavailable");
        assert_eq!(claude["reason"], "Not connected");
        assert_eq!(claude["command"], "powershell -File x.ps1");
        assert_eq!(claude["windows"], json!([]), "no numbers without a reading");
        assert_eq!(value["runtimes"][2]["status"], "checking");
    }
}

/// A post of the main group (WIT-47), with the names Cortex knows now.
#[derive(Debug, Serialize)]
pub struct GroupPostDto {
    pub sequence: u64,
    /// `user` or the agent's id.
    pub author_kind: &'static str,
    pub author_agent_id: Option<String>,
    pub author_name: String,
    /// A direct message between agents, mirrored: the agent it went to.
    pub to_agent_id: Option<String>,
    pub to_name: Option<String>,
    pub text: String,
    pub mentions: Vec<String>,
    /// The files and tasks it points at.
    pub references: Vec<ReferenceDto>,
    /// The clip the person recorded it from (WIT-48).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoiceClip>,
    pub at: String,
}

/// A file or task a message points at (`kind` `file` with `project_id` and
/// `path`, or `task` with `task_id`), with what Cortex knows of it now.
#[derive(Debug, Serialize)]
pub struct ReferenceDto {
    #[serde(flatten)]
    pub reference: Reference,
    /// A file's path, or a task's title.
    pub label: String,
    /// A file's project, or a task's status.
    pub detail: String,
    pub missing: bool,
}

impl From<&ReferenceEntry> for ReferenceDto {
    fn from(entry: &ReferenceEntry) -> Self {
        Self {
            reference: entry.reference.clone(),
            label: entry.label.clone(),
            detail: entry.detail.clone(),
            missing: entry.missing,
        }
    }
}

/// A file of a project a message can point at.
#[derive(Debug, Serialize)]
pub struct FileMatchDto {
    pub project_id: String,
    pub project_name: String,
    pub path: String,
}

impl From<&FileMatch> for FileMatchDto {
    fn from(file: &FileMatch) -> Self {
        Self {
            project_id: file.project_id.as_str().to_owned(),
            project_name: file.project_name.clone(),
            path: file.path.clone(),
        }
    }
}

impl From<&GroupEntry> for GroupPostDto {
    fn from(post: &GroupEntry) -> Self {
        let (author_kind, author_agent_id) = match &post.author {
            GroupAuthor::User => ("user", None),
            GroupAuthor::Agent { agent_id } => ("agent", Some(agent_id.as_str().to_owned())),
        };
        Self {
            sequence: post.sequence,
            author_kind,
            author_agent_id,
            author_name: post.author_name.clone(),
            to_agent_id: post.to.as_ref().map(|to| to.as_str().to_owned()),
            to_name: post.to_name.clone(),
            text: post.text.clone(),
            mentions: post.mentions.iter().map(|id| id.as_str().to_owned()).collect(),
            references: post.references.iter().map(ReferenceDto::from).collect(),
            voice: post.voice.clone(),
            at: post.at.to_rfc3339(),
        }
    }
}

/// One read of the main group.
#[derive(Debug, Serialize)]
pub struct GroupReadDto {
    pub posts: Vec<GroupPostDto>,
    pub more: bool,
}

impl From<&GroupRead> for GroupReadDto {
    fn from(read: &GroupRead) -> Self {
        Self {
            posts: read.posts.iter().map(GroupPostDto::from).collect(),
            more: read.more,
        }
    }
}

#[cfg(test)]
mod reference_tests {
    use cortex_application::{ProjectId, TaskId};
    use serde_json::json;

    use super::*;

    #[test]
    fn a_reference_reads_and_shows_as_the_window_writes_it() {
        let file: Reference =
            serde_json::from_value(json!({"kind": "file", "project_id": "p1", "path": "src/a.rs"}))
                .unwrap();
        assert_eq!(
            file,
            Reference::File {
                project_id: ProjectId::from_string("p1"),
                path: "src/a.rs".to_owned()
            }
        );
        let task = ReferenceEntry {
            reference: Reference::Task {
                task_id: TaskId::from_string("t1"),
            },
            label: "Fix it".to_owned(),
            detail: "RUNNING".to_owned(),
            missing: false,
        };
        assert_eq!(
            serde_json::to_value(ReferenceDto::from(&task)).unwrap(),
            json!({"kind": "task", "task_id": "t1", "label": "Fix it", "detail": "RUNNING", "missing": false})
        );
    }
}
