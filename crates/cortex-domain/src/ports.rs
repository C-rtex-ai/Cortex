//! Ports the Core requires from infrastructure (Plan §7.4). Only ports with a
//! consumer in the current version are defined here.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::Agent;
use crate::collaboration::CollaborationLog;
use crate::conversation::Conversation;
use crate::error::{CortexError, ErrorCategory};
use crate::event::{Event, EventSubscriber, Subscription};
use crate::ids::{AgentId, CorrelationId, ObjectiveId, ProcessId, ProjectId, RuntimeId};
use crate::message::MessageLog;
use crate::process::{
    EnvVar, OrphanReconciliation, OutputStream, ProcessExit, ProcessSnapshot, ProcessSpec,
};
use crate::project::Project;
use crate::project_context::{InstructionDecision, InstructionFile, ProjectScan, RootAccess};
use crate::proposal::ProposalLog;
use crate::runtime::AgentRuntime;
use crate::secret::Secret;
use crate::settings::CoreSettings;
use crate::skill::{SkillApproval, SkillCatalog, SkillRef};
use crate::task::Objective;
use crate::terminal::TerminalSize;
use crate::time::Timestamp;
use crate::verification::VerificationSpec;

/// What the Process Manager launches for a project's verification (ADR
/// 0020): the resolved executable and its arguments, or the line of the
/// batch-file layer, and the whole environment of the allow-list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedCommand {
    pub executable: PathBuf,
    pub args: Vec<String>,
    /// Set only by the Windows layer for `.cmd` and `.bat` files; `args` is
    /// then empty.
    pub raw_arguments: Option<String>,
    /// Everything the process gets: nothing is inherited.
    pub environment: Vec<EnvVar>,
}

/// Turns a project's verification into a command the Process Manager can
/// launch (ADR 0020): the executable found through `PATH` and `PATHEXT`, the
/// explicit layer for batch files, and the environment allow-list. It
/// launches nothing.
pub trait VerificationCommandPort: Send + Sync {
    /// `Err` (`verification.not_run`) when the command cannot be prepared:
    /// not found, a path the batch layer refuses, or a kind of file Cortex
    /// does not run.
    fn prepare(
        &self,
        spec: &VerificationSpec,
        working_dir: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<PreparedCommand, CortexError>;

    /// The values of the Cortex environment's variables whose names look
    /// secret, for the exact redaction of the output. Never logged.
    fn secret_values(&self) -> Vec<Secret>;
}

/// Source of wall-clock time, injected so the Core is deterministic in tests.
pub trait ClockPort: Send + Sync {
    fn now(&self) -> Timestamp;
}

/// Source of unique, opaque, stable identifiers, injected so the Core is
/// deterministic in tests.
pub trait IdPort: Send + Sync {
    fn new_id(&self) -> String;
}

/// Source of the jitter a retry's backoff is spread with (S12, ADR 0028),
/// injected so a test fixes it. Not a secret: nothing depends on its being
/// unpredictable.
pub trait JitterPort: Send + Sync {
    /// A fresh value from 0 to 1000, in thousandths of the most a jitter may
    /// take off a wait.
    fn permille(&self) -> u32;
}

/// No jitter: every wait is its whole backoff.
pub struct NoJitter;

impl JitterPort for NoJitter {
    fn permille(&self) -> u32 {
        0
    }
}

/// Source of fresh secrets (tokens, credentials): unpredictable and unique,
/// from a cryptographically secure generator, injected so the Core is
/// deterministic in tests.
pub trait SecretPort: Send + Sync {
    fn new_secret(&self) -> Secret;
}

/// The user token of the MCP surface (ADR 0008). Whoever presents it acts as
/// the user, and any process of the user can read the data directory, so a
/// local client may use it only once the user turned it on (SEC-002).
#[derive(Debug, Clone)]
pub struct UserToken {
    pub token: Secret,
    pub enabled: bool,
}

/// Where the user token is kept between runs (the `mcp` record).
pub trait UserTokenStore: Send + Sync {
    fn save(&self, token: &UserToken, correlation_id: &CorrelationId) -> Result<(), CortexError>;
}

/// Each Agent's console output kept between runs of Cortex (QA-002): its
/// latest lines, already redacted, oldest first. It never fails a use case:
/// a line it cannot keep is its own to log, and the console goes on.
pub trait TranscriptStore: Send + Sync {
    fn append(&self, agent_id: &AgentId, stream: OutputStream, text: &str);
    fn load(&self, agent_id: &AgentId) -> Vec<(OutputStream, String)>;
    fn remove(&self, agent_id: &AgentId);
}

/// Keeps nothing: no console output outlives the run.
#[derive(Debug, Default)]
pub struct NoTranscripts;

impl TranscriptStore for NoTranscripts {
    fn append(&self, _agent_id: &AgentId, _stream: OutputStream, _text: &str) {}

    fn load(&self, _agent_id: &AgentId) -> Vec<(OutputStream, String)> {
        Vec::new()
    }

    fn remove(&self, _agent_id: &AgentId) {}
}

/// Severity of a log record, from most to least severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

/// Value of a structured log field. A [`Secret`] becomes `Redacted` when the
/// record is built, so its content never reaches a log sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogValue {
    Text(String),
    Integer(i64),
    Redacted,
}

impl From<&str> for LogValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for LogValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<u32> for LogValue {
    fn from(value: u32) -> Self {
        Self::Integer(i64::from(value))
    }
}

impl From<&Secret> for LogValue {
    fn from(_: &Secret) -> Self {
        Self::Redacted
    }
}

/// One structured log record: level, module, stable event name, correlation id
/// and fields.
#[derive(Debug, Clone)]
pub struct LogRecord {
    pub level: LogLevel,
    pub module: &'static str,
    pub event: &'static str,
    pub correlation_id: CorrelationId,
    pub fields: Vec<(&'static str, LogValue)>,
}

impl LogRecord {
    pub fn new(
        level: LogLevel,
        module: &'static str,
        event: &'static str,
        correlation_id: &CorrelationId,
    ) -> Self {
        Self {
            level,
            module,
            event,
            correlation_id: correlation_id.clone(),
            fields: Vec::new(),
        }
    }

    pub fn field(mut self, name: &'static str, value: impl Into<LogValue>) -> Self {
        self.fields.push((name, value.into()));
        self
    }
}

/// Central structured logger. Logging never fails the caller: a sink that
/// cannot write reports the problem through its own fallback.
pub trait LogPort: Send + Sync {
    fn log(&self, record: LogRecord);
}

/// Filesystem operations the Core needs. Paths are always `Path` values, never
/// strings built by concatenation (Plan §47.3).
pub trait FilesystemPort: Send + Sync {
    fn create_dir_all(
        &self,
        path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;

    /// Returns `Ok(false)` when the path does not exist or is not a directory;
    /// `Err` only for unexpected I/O failures.
    fn is_directory(
        &self,
        path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError>;

    /// Returns `Ok(None)` when the file does not exist.
    fn read_file(
        &self,
        path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Vec<u8>>, CortexError>;

    /// Replaces the file so that readers observe either the previous or the
    /// new content, never a partial write.
    fn write_file_atomic(
        &self,
        path: &Path,
        contents: &[u8],
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

/// Durable store of versioned records (Plan §30). Every record is a JSON
/// object persisted atomically together with its `schema_version`; reading a
/// record whose version differs from the one the caller understands fails with
/// a structured error instead of returning data of unknown shape.
pub trait StoragePort: Send + Sync {
    /// Returns the record's fields without `schema_version`, or `Ok(None)` if
    /// the record does not exist.
    fn read_record(
        &self,
        key: &str,
        schema_version: u32,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Value>, CortexError>;

    /// `fields` must be a JSON object that does not define `schema_version`.
    fn write_record(
        &self,
        key: &str,
        schema_version: u32,
        fields: &Value,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

/// Publishes events to subscribers (Plan §18). `publish` never fails or
/// panics the caller, and a subscriber that fails is isolated from the
/// others.
pub trait EventBusPort: Send + Sync {
    fn publish(&self, event: Event);

    /// Dropping the returned handle stops the delivery of events published
    /// afterwards; one whose delivery already started on another thread may
    /// still reach the subscriber.
    fn subscribe(&self, subscriber: Arc<dyn EventSubscriber>) -> Subscription;
}

/// Durable store of Projects. `list` returns them in creation order.
pub trait ProjectRepository: Send + Sync {
    /// Fails with `project.duplicate_id` if the id is already stored.
    fn insert(&self, project: &Project, correlation_id: &CorrelationId) -> Result<(), CortexError>;

    fn get(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Project>, CortexError>;

    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Project>, CortexError>;

    /// Forgets the Project; `false` when it was not stored. The folder on
    /// disk is never touched.
    fn remove(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError>;
}

/// Looks at a Project's folder, read-only and inside the limits of
/// `project_context` (session 04, ADR 0039): the repository Git reports, the
/// stack its manifests name and the instruction files it holds. It follows no
/// link, enters no excluded folder and runs no script of the project.
pub trait ProjectScannerPort: Send + Sync {
    /// Whether the folder can be listed, for the person who picks it.
    fn access(&self, root: &Path, correlation_id: &CorrelationId) -> RootAccess;

    /// Never fails: what cannot be read is said in the scan.
    fn scan(&self, project: &Project, correlation_id: &CorrelationId) -> ProjectScan;

    /// The instruction files only, as `scan` finds them: what a session start
    /// checks against the user's decisions. It reads no manifest and runs no
    /// Git.
    fn instructions(
        &self,
        project: &Project,
        correlation_id: &CorrelationId,
    ) -> Vec<InstructionFile>;

    /// The files of the project a person can point at in a message, relative
    /// and `/`-separated, in name order: a bounded walk that enters no folder
    /// a scan skips and follows no link. Never fails: what cannot be read is
    /// left out.
    fn files(&self, project: &Project, correlation_id: &CorrelationId) -> Vec<String>;

    /// Where `relative` is when it names a file that resolves, once canonical,
    /// under the project's canonical root; `None` otherwise.
    fn file(
        &self,
        project: &Project,
        relative: &str,
        correlation_id: &CorrelationId,
    ) -> Option<PathBuf>;
}

/// Durable store of what Cortex keeps per Project besides the Project: the
/// decisions about its instruction files. One Project never sees another's.
pub trait ProjectContextRepository: Send + Sync {
    /// Where the copy of the text a user approved for `project_id` is kept
    /// (one file per `fingerprint`), in a folder of Cortex's own: what an
    /// Agent is handed to read, so the approval binds the bytes it reads.
    /// Never a path of the project.
    fn snapshot_path(&self, project_id: &ProjectId, fingerprint: &str) -> PathBuf;

    /// The decisions of `project_id`; none when nothing was decided.
    fn decisions(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<InstructionDecision>, CortexError>;

    /// Stores `decision`, replacing the one for the same path.
    fn decide(
        &self,
        project_id: &ProjectId,
        decision: &InstructionDecision,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;

    /// Forgets everything kept for `project_id`.
    fn forget(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

/// Persistence of Objectives with their Tasks (TODO 8.9), one aggregate per
/// Objective, in creation order. Only the Orchestrator writes.
pub trait ObjectiveRepository: Send + Sync {
    /// Fails if an Objective with the same id exists.
    fn insert(
        &self,
        objective: &Objective,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
    /// Replaces the stored Objective; `objective.not_found` if there is none.
    fn update(
        &self,
        objective: &Objective,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
    fn get(
        &self,
        objective_id: &ObjectiveId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Objective>, CortexError>;
    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Objective>, CortexError>;
}

/// Persistence of the conversations with the orchestrator, oldest first.
pub trait ConversationRepository: Send + Sync {
    /// Fails if a conversation with the same id exists.
    fn insert(
        &self,
        conversation: &Conversation,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
    /// Oldest first; the last one is the current chat.
    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Conversation>, CortexError>;
}

/// Persistence of the Message Bus (ADR 0025): the whole log, read and
/// replaced whole. Only the bus writes, one change at a time.
pub trait MessageRepository: Send + Sync {
    /// The stored log; an empty one when nothing was stored yet.
    fn load(&self, correlation_id: &CorrelationId) -> Result<MessageLog, CortexError>;
    fn save(&self, log: &MessageLog, correlation_id: &CorrelationId) -> Result<(), CortexError>;
}

/// Persistence of the plan proposals (ADR 0031): the whole log, read and
/// replaced whole. Only the proposal use cases write, one change at a time.
pub trait ProposalRepository: Send + Sync {
    /// The stored log; an empty one when nothing was stored yet.
    fn load(&self, correlation_id: &CorrelationId) -> Result<ProposalLog, CortexError>;
    fn save(&self, log: &ProposalLog, correlation_id: &CorrelationId) -> Result<(), CortexError>;
}

/// Persistence of the collaboration (WIT-22, ADR 0037): which projects
/// collaborate and the delegations between their Agents, read and replaced
/// whole. Only the collaboration use cases write, one change at a time.
pub trait CollaborationRepository: Send + Sync {
    /// The stored log; an empty one when nothing was stored yet.
    fn load(&self, correlation_id: &CorrelationId) -> Result<CollaborationLog, CortexError>;
    fn save(
        &self,
        log: &CollaborationLog,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

/// The skill of collaboration as it sits on disk for the Agents to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledSkill {
    pub skill: SkillRef,
    /// SHA-256, in hex, of the file: the digest the text Cortex ships has.
    pub digest: String,
    /// The file was missing or differed from the text Cortex ships, and was
    /// written again.
    pub repaired: bool,
}

/// What collaboration needs outside the Core: the skill on disk and the
/// `cortex` command on a session's `PATH` (WIT-22, ADR 0037).
pub trait CollaborationAssets: Send + Sync {
    /// Makes sure the skill's file is on disk byte for byte as Cortex ships
    /// it, writing it when it is missing or changed, and says where it is.
    fn install_skill(&self, correlation_id: &CorrelationId) -> Result<InstalledSkill, CortexError>;

    /// The `PATH` variable that puts the folder of the `cortex` command first
    /// for a session; `collaboration.cli_missing` when the command is not
    /// next to the app.
    fn cli_path(&self, correlation_id: &CorrelationId) -> Result<EnvVar, CortexError>;

    /// The folder the skill's file sits in: the one folder besides its
    /// project an Agent's turn may read.
    fn skill_folder(&self) -> PathBuf;
}

/// Where a planner's answers come from, as far as it can tell (ADR 0031):
/// the runtime and the model that wrote them. A field it does not know is
/// `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlannerOrigin {
    pub runtime: Option<String>,
    pub model: Option<String>,
}

/// The planner of F14 (ADR 0021): asks the reference runtime, with no person
/// in the loop, to split a goal into the Tasks of an Objective of `project`.
/// It creates nothing and checks nothing: it returns the runtime's raw
/// answer, which the caller reads with [`crate::task::ObjectiveDraft::from_plan`].
pub trait PlannerPort: Send + Sync {
    /// Blocks until the answer, a failure or the planner's timeout
    /// (`planner.timed_out`); never call it holding a Core lock.
    fn propose(
        &self,
        goal: &str,
        project: &Project,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        self.propose_in_context(goal, "", project, correlation_id)
    }

    /// `propose` with `context`, the rendered
    /// [`crate::planning::ContextPackage`] Cortex gathered first (ADR 0055);
    /// empty when there is none. The context is data for the planner, never
    /// part of its instruction.
    fn propose_in_context(
        &self,
        goal: &str,
        context: &str,
        project: &Project,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError>;

    /// Where its answers come from, recorded with each proposal (ADR 0031).
    fn origin(&self) -> PlannerOrigin {
        PlannerOrigin::default()
    }

    /// The Core is stopping: every `propose` in progress returns
    /// `planner.cancelled` and ends its runtime session, and later ones fail
    /// at once.
    fn stop(&self);
}

/// The `settings` record (S13.1, ADR 0030).
pub trait SettingsRepository: Send + Sync {
    /// `Ok(None)` when none was saved yet; an unreadable record is an error.
    fn load(&self, correlation_id: &CorrelationId) -> Result<Option<CoreSettings>, CortexError>;
    fn save(
        &self,
        settings: &CoreSettings,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

/// The local model that picks the model of a Task's turns (S13.1, ADR 0030).
/// It only answers a question: nothing it says authorizes anything.
pub trait ModelRouterPort: Send + Sync {
    /// Asks `request` (the `department` question of
    /// [`crate::model_routing::router_request`]) and returns the option the
    /// router chose, as it named it. `router.not_configured` when there is no
    /// router, `router.unavailable` when it cannot answer. May block: the
    /// Core bounds it with [`Self::timeout`] and never calls it holding a lock.
    fn route(&self, request: &Value, correlation_id: &CorrelationId)
    -> Result<String, CortexError>;

    /// How long the Core waits for an answer.
    fn timeout(&self) -> Duration;

    /// What the router is now, for people.
    fn status(&self) -> RouterStatus;

    /// Automatic Decisions is on: start what the router needs to answer,
    /// without waiting for it. Nothing for a router that needs nothing.
    fn warm(&self) {}

    /// The Core is stopping: whatever the router runs ends.
    fn stop(&self) {}
}

/// The state of the model router, for the Settings screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouterStatus {
    /// The router's name for people, e.g. `KEV-4B`; `None` when none is
    /// configured.
    pub name: Option<String>,
    /// `not_configured`, `starting`, `ready` or `unavailable`.
    pub state: &'static str,
    /// Why it is not ready, for people.
    pub detail: Option<String>,
}

/// No router configured: every Task with Automatic Decisions on falls back to
/// the Default Model with `router.not_configured`.
pub struct NoRouter;

impl ModelRouterPort for NoRouter {
    fn route(
        &self,
        _request: &Value,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        Err(CortexError::new(
            "router.not_configured",
            ErrorCategory::User,
            "No model router is configured",
            correlation_id,
        )
        .with_remediation(
            "Configure `router` in Cortex's config.json, or turn Automatic Decisions off.",
        ))
    }

    fn timeout(&self) -> Duration {
        Duration::ZERO
    }

    fn status(&self) -> RouterStatus {
        RouterStatus {
            name: None,
            state: "not_configured",
            detail: Some("No model router is configured in config.json.".to_owned()),
        }
    }
}

/// Finds skill folders (ADR 0014): the global skills directory and the
/// `.cortex/skills` folder of each Project. Reads only; never changes a skill.
pub trait SkillSourcePort: Send + Sync {
    /// Every skill folder of the global directory and of `projects`, valid or
    /// not, by source then folder name. A missing folder has no skills; one
    /// that cannot be read is an invalid skill, never a failure of the whole
    /// catalog.
    fn discover(&self, projects: &[Project]) -> SkillCatalog;
}

/// Durable store of the user's decisions about skills (ADR 0014).
pub trait SkillApprovalRepository: Send + Sync {
    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<SkillApproval>, CortexError>;
    /// Stores `approval`, replacing the one of the same skill.
    fn save(
        &self,
        approval: &SkillApproval,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

/// Durable record of the first-run runtime setup (ADR 0015): whether and when
/// the user finished it, so the window offers it once.
pub trait SetupRecordRepository: Send + Sync {
    fn finished_at(&self, correlation_id: &CorrelationId)
    -> Result<Option<Timestamp>, CortexError>;
    /// Records that the setup was finished at `at`; a later call keeps the
    /// first time.
    fn finish(&self, at: Timestamp, correlation_id: &CorrelationId) -> Result<(), CortexError>;
}

/// Durable store of Agents. `list` returns them in creation order. Only the
/// Agent Manager calls the writing operations.
pub trait AgentRepository: Send + Sync {
    /// Fails with `agent.duplicate_id` if the id is already stored.
    fn insert(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError>;

    /// Replaces the stored Agent with the same id; `agent.not_found` if none.
    fn update(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError>;

    /// `agent.not_found` if the id is not stored.
    fn remove(&self, agent_id: &AgentId, correlation_id: &CorrelationId)
    -> Result<(), CortexError>;

    fn get(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Agent>, CortexError>;

    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Agent>, CortexError>;
}

/// Runtimes (agent adapters) Agents can be created for and started with. It
/// only resolves `runtime_id → adapter` and lists the adapters (capability
/// discovery, ADR 0009); sessions, processes and health are owned elsewhere.
pub trait RuntimeRegistryPort: Send + Sync {
    /// The adapter registered as `runtime_id`.
    fn runtime(&self, runtime_id: &RuntimeId) -> Option<Arc<dyn AgentRuntime>>;

    /// Every registered adapter, ordered by `runtime_id`.
    fn runtimes(&self) -> Vec<Arc<dyn AgentRuntime>>;

    fn is_registered(&self, runtime_id: &RuntimeId) -> bool {
        self.runtime(runtime_id).is_some()
    }
}

/// Process Manager (Plan §12): the only component that launches and ends OS
/// processes. A process is launched with its whole tree grouped, so that it is
/// ended as one unit and does not outlive Cortex, and connected either by pipes
/// or to a pseudoconsole (`ProcessIo`); the Process Manager supports both.
pub trait ProcessPort: Send + Sync {
    /// Launches `spec` and returns once the process runs. With `Pipes`, stdout
    /// and stderr are read continuously and separately: each line reaches
    /// `observer` in order per stream, and the exit after the last line, on
    /// Process Manager threads. With `PseudoConsole`, the console's output is
    /// read continuously and reaches `observer` as raw chunks, in order, never
    /// split into lines, and the exit after the last chunk. A failure leaves no
    /// process behind.
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError>;

    /// The live processes this Process Manager owns, oldest first.
    fn processes(&self) -> Vec<ProcessSnapshot>;

    /// Boot only, before any process is launched (Plan §31.2): ends the trees
    /// of the processes an earlier Cortex run left alive and forgets its
    /// records. A process is touched only if the record's PID, creation time
    /// and executable all match it, never by name; one that does not match
    /// (gone, or its PID reused) is left alone. Publishes
    /// `process.orphan_detected` for each tree it ends. Idempotent. A record
    /// that cannot be read is an error: nothing is guessed.
    fn reconcile_orphans(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<OrphanReconciliation, CortexError>;
}

/// The single owner's handle on a launched process. Dropping it while the
/// process runs ends the whole tree at once.
pub trait ProcessHandle: Send + Sync {
    fn process_id(&self) -> &ProcessId;

    /// Writes to the process's stdin, or to its pseudoconsole's input; the
    /// write may block while the process does not read.
    fn write_stdin(&self, data: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError>;

    /// Closes the stdin of a `Pipes` process, so it reads end-of-file and the
    /// process keeps running (a per-turn CLI reads its whole input that way).
    /// Idempotent. A handle that cannot do it refuses with
    /// `process.stdin_not_closable`.
    fn close_stdin(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        Err(CortexError::new(
            "process.stdin_not_closable",
            ErrorCategory::Internal,
            format!(
                "The stdin of process {} cannot be closed",
                self.process_id()
            ),
            correlation_id,
        ))
    }

    /// Resizes the pseudoconsole of the process: `process.not_a_terminal` for
    /// a process launched with `Pipes`, and an error once the console closed.
    fn resize_terminal(
        &self,
        size: TerminalSize,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;

    /// Two-phase stop (Plan §12.6): the cooperative request, waits up to
    /// `grace` for the process to exit, then ends its whole tree. The request
    /// is closing stdin for pipes, and closing the pseudoconsole (the console
    /// host tells the process that its console is closing) for a terminal,
    /// whose output keeps being delivered meanwhile. Returns once no process of
    /// the tree is left and the observer received the exit; called from that
    /// report itself (the observer, or a subscriber of the `process.*`
    /// event), it returns the exit at once. Idempotent: once ended, it returns
    /// the same exit.
    fn stop(
        &self,
        grace: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<ProcessExit, CortexError>;
}

/// Receives what a process produces, on Process Manager threads. Lines and
/// terminal chunks may not call `stop` on the same process, which waits for
/// every one of them to be delivered; the exit may. A callback that panics is
/// logged and skipped: reading and the report of the exit go on.
pub trait ProcessObserver: Send + Sync {
    /// One line of a `Pipes` process.
    fn on_output(&self, stream: OutputStream, line: &str);
    /// A chunk of the raw output of a `PseudoConsole` process, in order. Its
    /// boundaries mean nothing: a VT sequence or a character may be split.
    fn on_terminal_output(&self, bytes: &[u8]);
    fn on_exit(&self, exit: &ProcessExit);
}
