//! Test doubles shared by the tests of every layer. Available to other crates
//! through the `testing` feature; they are not part of the production API.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use crate::agent::{Agent, AgentRole, InteractionMode};
use crate::code_graph::{CodeGraphPort, GraphBuild, GraphQuestion, GraphStatus};
use crate::collaboration::CollaborationLog;
use crate::conversation::Conversation;
use crate::approval::{PERMISSION_PROMPTS, PermissionAnswer, ToolRequest};
use crate::error::{CortexError, ErrorCategory};
use crate::event::{Event, EventSubscriber, Subscription};
use crate::handoff::{Artifact, ArtifactState, OutputSealer, Refusal, RefusedOutput, Sealed};
use crate::ids::{AgentId, CorrelationId, ObjectiveId, ProcessId, ProjectId, RuntimeId, TaskId};
use crate::message::MessageLog;
use crate::model_routing::MODEL_SWITCHING;
use crate::oauth::{OAuthRecords, OAuthStore};
use crate::ports::{
    AgentRepository, ClockPort, CollaborationAssets, CollaborationRepository,
    ConversationRepository, EventBusPort, FilesystemPort, IdPort, InstalledSkill, JitterPort,
    MessageRepository, ModelRouterPort, ObjectiveRepository, ProcessHandle, ProcessObserver,
    ProcessPort, ProjectContextRepository, ProjectRepository, ProjectScannerPort,
    ProposalRepository, RouterStatus, RuntimeRegistryPort, SettingsRepository,
    SetupRecordRepository, SkillApprovalRepository, SkillSourcePort,
};
use crate::process::{
    EnvVar, OrphanReconciliation, OutputStream, ProcessExit, ProcessIo, ProcessSnapshot,
    ProcessSpec, ProcessState,
};
use crate::project::Project;
use crate::project_context::{
    InstructionDecision, InstructionFile, ProjectContext, ProjectScan, RootAccess,
};
use crate::proposal::ProposalLog;
use crate::runtime::{
    AgentRuntime, HealthReport, ModelOptions, ModelSupport, ProcessStrategy,
    RUNTIME_CONTRACT_VERSION, RuntimeCapabilities, RuntimeEvent, RuntimeEventSink, RuntimeIdentity,
    RuntimeSession, RuntimeStartRequest, RuntimeTerminal, TurnFailure, TurnFailureKind,
    TurnOutcome, capability_missing, turn_in_progress, unsupported_in_terminal_mode,
};
use crate::settings::CoreSettings;
use crate::setup::{
    CommandOutcome, CommandPort, CommandSpec, ExecutableLocator, InstallMethod, KnownFolder,
    RuntimeSetup,
};
use crate::skill::{SkillApproval, SkillCatalog, SkillRef};
use crate::snapshot::{RestoreReport, SnapshotInfo, SnapshotPort, SnapshotReason};
use crate::task::Objective;
use crate::terminal::TerminalSize;
use crate::time::Timestamp;
use crate::work::RuntimeActivity;
use crate::workspace::{Integrated, WORKSPACE_ISOLATION, Workspace, WorkspacePort, branch_of};

pub mod runtime_contract;

/// The first bytes a fake terminal session prints.
const TERMINAL_BANNER: &[u8] = b"fake terminal ready\r\n";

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

/// Jitter that only changes when told to: always the same `permille`.
pub struct FixedJitter(AtomicU32);

impl FixedJitter {
    pub fn new(permille: u32) -> Self {
        Self(AtomicU32::new(permille))
    }

    pub fn set(&self, permille: u32) {
        self.0.store(permille, Ordering::SeqCst);
    }
}

impl JitterPort for FixedJitter {
    fn permille(&self) -> u32 {
        self.0.load(Ordering::SeqCst)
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

    fn remove(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        let mut projects = lock(&self.projects);
        let before = projects.len();
        projects.retain(|stored| stored.project_id() != project_id);
        Ok(projects.len() < before)
    }
}

/// A `ProjectScannerPort` that reads nothing: the scan of a project is the
/// one the test set for its root (an empty scan otherwise), and every folder
/// is readable unless the test said otherwise.
#[derive(Default)]
pub struct FakeProjectScanner {
    scans: Mutex<Vec<(PathBuf, ProjectScan)>>,
    denied: Mutex<Vec<(PathBuf, RootAccess)>>,
    asked: AtomicUsize,
    files: Mutex<Vec<(PathBuf, Vec<String>)>>,
}

impl FakeProjectScanner {
    pub fn set_scan(&self, root: impl Into<PathBuf>, scan: ProjectScan) {
        let root = root.into();
        let mut scans = lock(&self.scans);
        scans.retain(|(stored, _)| *stored != root);
        scans.push((root, scan));
    }

    pub fn set_access(&self, root: impl Into<PathBuf>, access: RootAccess) {
        let root = root.into();
        let mut denied = lock(&self.denied);
        denied.retain(|(stored, _)| *stored != root);
        denied.push((root, access));
    }

    /// The files `files` lists, and `file` finds, under `root`.
    pub fn set_files(&self, root: impl Into<PathBuf>, files: &[&str]) {
        let root = root.into();
        let mut held = lock(&self.files);
        held.retain(|(stored, _)| *stored != root);
        held.push((root, files.iter().map(|file| (*file).to_owned()).collect()));
    }

    /// How many scans were asked for.
    pub fn scans(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl ProjectScannerPort for FakeProjectScanner {
    fn access(&self, root: &Path, _correlation_id: &CorrelationId) -> RootAccess {
        lock(&self.denied)
            .iter()
            .find(|(stored, _)| stored == root)
            .map_or(RootAccess::Readable, |(_, access)| access.clone())
    }

    fn scan(&self, project: &Project, _correlation_id: &CorrelationId) -> ProjectScan {
        self.asked.fetch_add(1, Ordering::SeqCst);
        lock(&self.scans)
            .iter()
            .find(|(stored, _)| stored == project.root_path())
            .map(|(_, scan)| scan.clone())
            .unwrap_or_default()
    }

    fn instructions(
        &self,
        project: &Project,
        _correlation_id: &CorrelationId,
    ) -> Vec<InstructionFile> {
        lock(&self.scans)
            .iter()
            .find(|(stored, _)| stored == project.root_path())
            .map(|(_, scan)| scan.instructions.clone())
            .unwrap_or_default()
    }

    fn files(&self, project: &Project, _correlation_id: &CorrelationId) -> Vec<String> {
        lock(&self.files)
            .iter()
            .find(|(stored, _)| stored == project.root_path())
            .map(|(_, files)| files.clone())
            .unwrap_or_default()
    }

    fn file(
        &self,
        project: &Project,
        relative: &str,
        correlation_id: &CorrelationId,
    ) -> Option<PathBuf> {
        self.files(project, correlation_id)
            .iter()
            .any(|file| file == relative)
            .then(|| project.root_path().join(relative))
    }
}

/// `ProjectContextRepository` in memory.
#[derive(Default)]
pub struct InMemoryProjectContext {
    contexts: Mutex<Vec<ProjectContext>>,
}

impl ProjectContextRepository for InMemoryProjectContext {
    fn snapshot_path(&self, project_id: &ProjectId, fingerprint: &str) -> PathBuf {
        PathBuf::from("C:/Cortex Fixture/project-context")
            .join(project_id.as_str())
            .join(format!("{fingerprint}.md"))
    }

    fn decisions(
        &self,
        project_id: &ProjectId,
        _correlation_id: &CorrelationId,
    ) -> Result<Vec<InstructionDecision>, CortexError> {
        Ok(lock(&self.contexts)
            .iter()
            .find(|context| &context.project_id == project_id)
            .map(|context| context.decisions.clone())
            .unwrap_or_default())
    }

    fn decide(
        &self,
        project_id: &ProjectId,
        decision: &InstructionDecision,
        _correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let mut contexts = lock(&self.contexts);
        let index = match contexts
            .iter()
            .position(|context| &context.project_id == project_id)
        {
            Some(index) => index,
            None => {
                contexts.push(ProjectContext {
                    project_id: project_id.clone(),
                    decisions: Vec::new(),
                });
                contexts.len() - 1
            }
        };
        let decisions = &mut contexts[index].decisions;
        match decisions
            .iter_mut()
            .find(|stored| stored.path == decision.path)
        {
            Some(stored) => *stored = decision.clone(),
            None => decisions.push(decision.clone()),
        }
        Ok(())
    }

    fn forget(
        &self,
        project_id: &ProjectId,
        _correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        lock(&self.contexts).retain(|context| &context.project_id != project_id);
        Ok(())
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

/// A `SkillSourcePort` whose catalog the test sets; the Projects asked for
/// filter its project skills.
#[derive(Default)]
pub struct FakeSkillSource {
    catalog: Mutex<SkillCatalog>,
}

impl FakeSkillSource {
    pub fn set(&self, catalog: SkillCatalog) {
        *lock(&self.catalog) = catalog;
    }
}

impl SkillSourcePort for FakeSkillSource {
    fn discover(&self, projects: &[Project]) -> SkillCatalog {
        let asked = |source: &crate::skill::SkillSource| match source.project_id() {
            None => true,
            Some(project_id) => projects
                .iter()
                .any(|project| project.project_id() == project_id),
        };
        let catalog = lock(&self.catalog);
        SkillCatalog {
            skills: catalog
                .skills
                .iter()
                .filter(|skill| asked(skill.source()))
                .cloned()
                .collect(),
            invalid: catalog
                .invalid
                .iter()
                .filter(|invalid| asked(&invalid.source))
                .cloned()
                .collect(),
        }
    }
}

#[derive(Default)]
pub struct InMemorySkillApprovals {
    approvals: Mutex<Vec<SkillApproval>>,
}

impl SkillApprovalRepository for InMemorySkillApprovals {
    fn list(&self, _: &CorrelationId) -> Result<Vec<SkillApproval>, CortexError> {
        Ok(lock(&self.approvals).clone())
    }

    fn save(&self, approval: &SkillApproval, _: &CorrelationId) -> Result<(), CortexError> {
        let mut approvals = lock(&self.approvals);
        match approvals
            .iter_mut()
            .find(|stored| stored.skill_id == approval.skill_id)
        {
            Some(stored) => *stored = approval.clone(),
            None => approvals.push(approval.clone()),
        }
        Ok(())
    }
}

/// An [`OutputSealer`] that seals what the test scripted: a path given with
/// `with_file` is sealed as that artifact, any other is refused as missing.
/// `check` answers what `set_state` scripted for the path (intact when
/// nothing was).
#[derive(Default)]
pub struct ScriptedSealer {
    artifacts: Mutex<Vec<Artifact>>,
    states: Mutex<Vec<(String, ArtifactState)>>,
    sealed: Mutex<Vec<String>>,
    /// The workspace of each `seal`, then of each `check`, in order.
    roots: Mutex<Vec<Option<PathBuf>>>,
}

impl ScriptedSealer {
    pub fn new() -> Self {
        Self::default()
    }

    /// `path` exists, with `bytes` and the digest `sha256`.
    pub fn with_file(self, path: &str, bytes: u64, sha256: &str) -> Self {
        self.add_file(path, bytes, sha256);
        self
    }

    /// Like `with_file`, for a sealer already shared.
    pub fn add_file(&self, path: &str, bytes: u64, sha256: &str) {
        lock(&self.artifacts).push(Artifact {
            path: path.to_owned(),
            bytes,
            sha256: sha256.to_owned(),
        });
    }

    /// How `check` finds the artifact at `path` from now on.
    pub fn set_state(&self, path: &str, state: ArtifactState) {
        let mut states = lock(&self.states);
        states.retain(|(known, _)| known != path);
        states.push((path.to_owned(), state));
    }

    /// Every path `seal` was asked for, in order.
    pub fn sealed(&self) -> Vec<String> {
        lock(&self.sealed).clone()
    }

    /// The workspace every `seal` and `check` was asked in (`None`: the
    /// project folder), in the order they were called.
    pub fn roots(&self) -> Vec<Option<PathBuf>> {
        lock(&self.roots).clone()
    }
}

impl OutputSealer for ScriptedSealer {
    fn seal(&self, _: &ProjectId, workspace: Option<&Path>, outputs: &[String]) -> Vec<Sealed> {
        lock(&self.roots).push(workspace.map(Path::to_path_buf));
        lock(&self.sealed).extend(outputs.iter().cloned());
        let artifacts = lock(&self.artifacts);
        outputs
            .iter()
            .map(|path| {
                artifacts
                    .iter()
                    .find(|artifact| artifact.path == *path)
                    .map_or_else(
                        || {
                            Sealed::Refused(RefusedOutput {
                                path: path.clone(),
                                reason: Refusal::Missing,
                            })
                        },
                        |artifact| Sealed::Artifact(artifact.clone()),
                    )
            })
            .collect()
    }

    fn check(&self, _: &ProjectId, workspace: Option<&Path>, artifact: &Artifact) -> ArtifactState {
        lock(&self.roots).push(workspace.map(Path::to_path_buf));
        lock(&self.states)
            .iter()
            .find(|(path, _)| *path == artifact.path)
            .map_or(ArtifactState::Intact, |(_, state)| *state)
    }
}

/// A [`WorkspacePort`] without Git (ADR 0027): the workspace of a Task is
/// `<base>/<task_id>` on its branch, from the commit `base-commit`, or what
/// an earlier attempt recorded. It records what it was asked; `fail_prepare`
/// and `fail_integrate` script the error of the calls from then on.
pub struct FakeWorkspaces {
    base: PathBuf,
    prepared: Mutex<Vec<(TaskId, Option<Workspace>)>>,
    integrated: Mutex<Vec<(PathBuf, TaskId)>>,
    removed: Mutex<Vec<TaskId>>,
    prepare_failure: Mutex<Option<&'static str>>,
    integrate_failure: Mutex<Option<&'static str>>,
}

impl FakeWorkspaces {
    pub fn new(base: impl Into<PathBuf>) -> Self {
        Self {
            base: base.into(),
            prepared: Mutex::default(),
            integrated: Mutex::default(),
            removed: Mutex::default(),
            prepare_failure: Mutex::default(),
            integrate_failure: Mutex::default(),
        }
    }

    /// Where the workspace of `task_id` is.
    pub fn path_of(&self, task_id: &TaskId) -> PathBuf {
        self.base.join(task_id.as_str())
    }

    /// From now on `prepare` fails with `code` (a `User` error); `None`
    /// makes it work again.
    pub fn fail_prepare(&self, code: Option<&'static str>) {
        *lock(&self.prepare_failure) = code;
    }

    /// From now on `integrate` fails with `code`; `None` makes it work again.
    pub fn fail_integrate(&self, code: Option<&'static str>) {
        *lock(&self.integrate_failure) = code;
    }

    /// Every `prepare`: the Task and what an earlier attempt recorded.
    pub fn prepared(&self) -> Vec<(TaskId, Option<Workspace>)> {
        lock(&self.prepared).clone()
    }

    /// Every `integrate` that worked: the project folder and the Task.
    pub fn integrated(&self) -> Vec<(PathBuf, TaskId)> {
        lock(&self.integrated).clone()
    }

    pub fn removed(&self) -> Vec<TaskId> {
        lock(&self.removed).clone()
    }

    fn injected(code: &'static str, correlation_id: &CorrelationId) -> CortexError {
        CortexError::new(
            code,
            ErrorCategory::User,
            "Injected workspace failure",
            correlation_id,
        )
        .with_remediation("Fix the workspace.")
    }
}

impl WorkspacePort for FakeWorkspaces {
    fn prepare(
        &self,
        _: &Path,
        task_id: &TaskId,
        earlier: Option<&Workspace>,
        correlation_id: &CorrelationId,
    ) -> Result<Workspace, CortexError> {
        lock(&self.prepared).push((task_id.clone(), earlier.cloned()));
        if let Some(code) = *lock(&self.prepare_failure) {
            return Err(Self::injected(code, correlation_id));
        }
        Ok(earlier.cloned().unwrap_or_else(|| Workspace {
            path: self.path_of(task_id),
            branch: branch_of(task_id),
            base: "base-commit".to_owned(),
        }))
    }

    fn integrate(
        &self,
        root: &Path,
        task_id: &TaskId,
        _: &Workspace,
        _: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Integrated, CortexError> {
        if let Some(code) = *lock(&self.integrate_failure) {
            return Err(Self::injected(code, correlation_id));
        }
        lock(&self.integrated).push((root.to_path_buf(), task_id.clone()));
        Ok(Integrated {
            commit: format!("commit-of-{task_id}"),
            files: 1,
        })
    }

    fn remove(
        &self,
        _: &Path,
        task_id: &TaskId,
        _: &Workspace,
        _: &CorrelationId,
    ) -> Result<(), CortexError> {
        lock(&self.removed).push(task_id.clone());
        Ok(())
    }
}

/// Objectives in memory, like the file repository: whole aggregates, in
/// creation order.
#[derive(Default)]
pub struct InMemoryObjectiveRepository {
    objectives: Mutex<Vec<Objective>>,
    fail_writes: AtomicBool,
}

impl InMemoryObjectiveRepository {
    pub fn new() -> Self {
        Self::default()
    }

    /// While `true`, `insert` and `update` fail with an `Integration` error
    /// and change nothing.
    pub fn fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::SeqCst);
    }
}

impl ObjectiveRepository for InMemoryObjectiveRepository {
    fn insert(
        &self,
        objective: &Objective,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        let mut objectives = lock(&self.objectives);
        if objectives
            .iter()
            .any(|stored| stored.objective_id() == objective.objective_id())
        {
            return Err(CortexError::new(
                "objective.duplicate_id",
                ErrorCategory::Internal,
                format!("Objective {} already exists", objective.objective_id()),
                correlation_id,
            ));
        }
        objectives.push(objective.clone());
        Ok(())
    }

    fn update(
        &self,
        objective: &Objective,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        let mut objectives = lock(&self.objectives);
        let stored = objectives
            .iter_mut()
            .find(|stored| stored.objective_id() == objective.objective_id())
            .ok_or_else(|| Objective::not_found_error(objective.objective_id(), correlation_id))?;
        *stored = objective.clone();
        Ok(())
    }

    fn get(
        &self,
        objective_id: &ObjectiveId,
        _correlation_id: &CorrelationId,
    ) -> Result<Option<Objective>, CortexError> {
        Ok(lock(&self.objectives)
            .iter()
            .find(|stored| stored.objective_id() == objective_id)
            .cloned())
    }

    fn list(&self, _correlation_id: &CorrelationId) -> Result<Vec<Objective>, CortexError> {
        Ok(lock(&self.objectives).clone())
    }
}

/// Conversations in memory, like the file repository: in creation order.
#[derive(Default)]
pub struct InMemoryConversationRepository {
    conversations: Mutex<Vec<Conversation>>,
}

impl InMemoryConversationRepository {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ConversationRepository for InMemoryConversationRepository {
    fn insert(
        &self,
        conversation: &Conversation,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let mut conversations = lock(&self.conversations);
        if conversations
            .iter()
            .any(|stored| stored.conversation_id() == conversation.conversation_id())
        {
            return Err(CortexError::new(
                "conversation.duplicate_id",
                ErrorCategory::Internal,
                format!(
                    "Conversation {} already exists",
                    conversation.conversation_id()
                ),
                correlation_id,
            ));
        }
        conversations.push(conversation.clone());
        Ok(())
    }

    fn list(&self, _correlation_id: &CorrelationId) -> Result<Vec<Conversation>, CortexError> {
        Ok(lock(&self.conversations).clone())
    }
}

/// The Message Bus's log in memory, like the file repository: replaced whole.
#[derive(Default)]
pub struct InMemoryMessageRepository {
    log: Mutex<MessageLog>,
    fail_loads: AtomicBool,
    fail_writes: AtomicBool,
}

impl InMemoryMessageRepository {
    /// While `true`, `load` fails with an `Integration` error.
    pub fn fail_loads(&self, fail: bool) {
        self.fail_loads.store(fail, Ordering::SeqCst);
    }

    /// While `true`, `save` fails with an `Integration` error and changes
    /// nothing.
    pub fn fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::SeqCst);
    }
}

impl MessageRepository for InMemoryMessageRepository {
    fn load(&self, correlation_id: &CorrelationId) -> Result<MessageLog, CortexError> {
        if self.fail_loads.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "storage.read_failed",
                ErrorCategory::Integration,
                "Injected read failure",
                correlation_id,
            ));
        }
        Ok(lock(&self.log).clone())
    }

    fn save(&self, log: &MessageLog, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        *lock(&self.log) = log.clone();
        Ok(())
    }
}

/// The collaboration in memory, like the file repository: replaced whole.
#[derive(Default)]
pub struct InMemoryCollaborationRepository {
    log: Mutex<CollaborationLog>,
    fail_writes: AtomicBool,
}

impl InMemoryCollaborationRepository {
    /// While `true`, `save` fails with an `Integration` error and changes
    /// nothing.
    pub fn fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::SeqCst);
    }
}

impl CollaborationRepository for InMemoryCollaborationRepository {
    fn load(&self, _correlation_id: &CorrelationId) -> Result<CollaborationLog, CortexError> {
        Ok(lock(&self.log).clone())
    }

    fn save(
        &self,
        log: &CollaborationLog,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        *lock(&self.log) = log.clone();
        Ok(())
    }
}

/// The skill and the `cortex` command of collaboration, without a disk: the
/// skill's reference is fixed and the path variable is `PATH=<folder>`.
pub struct FakeCollaborationAssets {
    folder: PathBuf,
    missing_cli: AtomicBool,
    fail_install: AtomicBool,
    repaired: AtomicBool,
    installs: AtomicUsize,
}

impl Default for FakeCollaborationAssets {
    fn default() -> Self {
        Self {
            folder: PathBuf::from(r"C:\fake\cortex-collaboration"),
            missing_cli: AtomicBool::new(false),
            fail_install: AtomicBool::new(false),
            repaired: AtomicBool::new(false),
            installs: AtomicUsize::new(0),
        }
    }
}

impl FakeCollaborationAssets {
    /// While `true`, `cli_path` says the `cortex` command is not there.
    pub fn missing_cli(&self, missing: bool) {
        self.missing_cli.store(missing, Ordering::SeqCst);
    }

    /// While `true`, `install_skill` fails.
    pub fn fail_install(&self, fail: bool) {
        self.fail_install.store(fail, Ordering::SeqCst);
    }

    /// The next installs report that they wrote the file again.
    pub fn repaired(&self, repaired: bool) {
        self.repaired.store(repaired, Ordering::SeqCst);
    }

    /// How many times the skill was installed or checked.
    pub fn installs(&self) -> usize {
        self.installs.load(Ordering::SeqCst)
    }

    pub fn folder(&self) -> PathBuf {
        self.folder.clone()
    }
}

impl CollaborationAssets for FakeCollaborationAssets {
    fn install_skill(&self, correlation_id: &CorrelationId) -> Result<InstalledSkill, CortexError> {
        self.installs.fetch_add(1, Ordering::SeqCst);
        if self.fail_install.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        Ok(InstalledSkill {
            skill: SkillRef {
                name: crate::collaboration::SKILL_NAME.to_owned(),
                version: crate::collaboration::SKILL_VERSION.to_owned(),
                description: crate::collaboration::SKILL_DESCRIPTION.to_owned(),
                content_path: self.folder.join("SKILL.md"),
            },
            digest: "fake-digest".to_owned(),
            repaired: self.repaired.load(Ordering::SeqCst),
        })
    }

    fn cli_path(&self, correlation_id: &CorrelationId) -> Result<EnvVar, CortexError> {
        if self.missing_cli.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "collaboration.cli_missing",
                ErrorCategory::Integration,
                "The cortex command is not next to the app",
                correlation_id,
            ));
        }
        Ok(EnvVar {
            name: "PATH".to_owned(),
            value: crate::secret::Secret::new(r"C:\fake\bin"),
        })
    }

    fn skill_folder(&self) -> PathBuf {
        self.folder.clone()
    }
}

/// The plan proposals in memory, like the file repository: replaced whole.
#[derive(Default)]
pub struct InMemoryProposalRepository {
    log: Mutex<ProposalLog>,
    fail_writes: AtomicBool,
}

impl InMemoryProposalRepository {
    /// While `true`, `save` fails with an `Integration` error and changes
    /// nothing.
    pub fn fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::SeqCst);
    }
}

impl ProposalRepository for InMemoryProposalRepository {
    fn load(&self, _correlation_id: &CorrelationId) -> Result<ProposalLog, CortexError> {
        Ok(lock(&self.log).clone())
    }

    fn save(&self, log: &ProposalLog, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        *lock(&self.log) = log.clone();
        Ok(())
    }
}

/// The OAuth records in memory. `seed` plays a file written by an earlier run.
#[derive(Default)]
pub struct InMemoryOAuthStore {
    records: Mutex<OAuthRecords>,
    fail_loads: AtomicBool,
    fail_saves: AtomicBool,
    saves: AtomicUsize,
}

impl InMemoryOAuthStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// What is stored now.
    pub fn records(&self) -> OAuthRecords {
        lock(&self.records).clone()
    }

    pub fn seed(&self, records: OAuthRecords) {
        *lock(&self.records) = records;
    }

    /// While `true`, `load` fails like a record that is not valid.
    pub fn fail_loads(&self, fail: bool) {
        self.fail_loads.store(fail, Ordering::SeqCst);
    }

    /// While `true`, `save` fails with an `Integration` error and stores
    /// nothing.
    pub fn fail_saves(&self, fail: bool) {
        self.fail_saves.store(fail, Ordering::SeqCst);
    }

    /// How many times `save` stored something.
    pub fn saves(&self) -> usize {
        self.saves.load(Ordering::SeqCst)
    }
}

impl OAuthStore for InMemoryOAuthStore {
    fn load(&self, correlation_id: &CorrelationId) -> Result<OAuthRecords, CortexError> {
        if self.fail_loads.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "mcp.oauth_record_invalid",
                ErrorCategory::User,
                "Injected invalid OAuth record",
                correlation_id,
            )
            .with_remediation("Delete mcp_oauth.json and try again."));
        }
        Ok(self.records())
    }

    fn save(
        &self,
        records: &OAuthRecords,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if self.fail_saves.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        *lock(&self.records) = records.clone();
        self.saves.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

type Subscribers = Vec<(u64, Arc<dyn EventSubscriber>)>;

/// Records what was published, so a test can assert on the events a component
/// emits, and hands each event to the subscribers on the publisher's thread,
/// like the real bus (a subscriber's error is ignored).
#[derive(Default)]
pub struct RecordingEventBus {
    events: Mutex<Vec<Event>>,
    subscribers: Arc<Mutex<Subscribers>>,
    next_subscriber: AtomicU64,
}

impl RecordingEventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn published(&self) -> Vec<Event> {
        lock(&self.events).clone()
    }

    /// Forgets what was published so far, to assert only on what follows.
    pub fn clear(&self) {
        lock(&self.events).clear();
    }
}

impl EventBusPort for RecordingEventBus {
    fn publish(&self, event: Event) {
        lock(&self.events).push(event.clone());
        let subscribers: Vec<_> = lock(&self.subscribers)
            .iter()
            .map(|(_, subscriber)| Arc::clone(subscriber))
            .collect();
        for subscriber in subscribers {
            let _ = subscriber.on_event(&event);
        }
    }

    fn subscribe(&self, subscriber: Arc<dyn EventSubscriber>) -> Subscription {
        let id = self.next_subscriber.fetch_add(1, Ordering::Relaxed);
        lock(&self.subscribers).push((id, subscriber));
        let subscribers = Arc::downgrade(&self.subscribers);
        Subscription::new(move || {
            if let Some(subscribers) = subscribers.upgrade() {
                let removed = {
                    let mut entries = lock(&subscribers);
                    let index = entries.iter().position(|(entry_id, _)| *entry_id == id);
                    index.map(|index| entries.remove(index))
                };
                drop(removed);
            }
        })
    }
}

/// Filesystem where only the listed directories exist; a file exists only
/// once something wrote it, and every other operation succeeds without doing
/// anything.
#[derive(Default)]
pub struct FakeFilesystem {
    directories: BTreeSet<PathBuf>,
    files: Mutex<BTreeMap<PathBuf, Vec<u8>>>,
    fail_writes: AtomicBool,
}

impl FakeFilesystem {
    pub fn with_directories(directories: impl IntoIterator<Item = impl Into<PathBuf>>) -> Self {
        Self {
            directories: directories.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// While `true`, `write_file_atomic` fails with an `Integration` error.
    pub fn fail_writes(&self, fail: bool) {
        self.fail_writes.store(fail, Ordering::SeqCst);
    }

    /// What was written at `path`, if anything.
    pub fn file(&self, path: &Path) -> Option<Vec<u8>> {
        lock(&self.files).get(path).cloned()
    }

    /// Puts `contents` at `path` as if someone else wrote it.
    pub fn put(&self, path: impl Into<PathBuf>, contents: &[u8]) {
        lock(&self.files).insert(path.into(), contents.to_vec());
    }

    /// Every path written, in order.
    pub fn paths(&self) -> Vec<PathBuf> {
        lock(&self.files).keys().cloned().collect()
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
        path: &Path,
        _correlation_id: &CorrelationId,
    ) -> Result<Option<Vec<u8>>, CortexError> {
        Ok(self.file(path))
    }

    fn write_file_atomic(
        &self,
        path: &Path,
        contents: &[u8],
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if self.fail_writes.load(Ordering::SeqCst) {
            return Err(write_failed(correlation_id));
        }
        self.put(path, contents);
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

    /// Adds a terminal-capable fake as `runtime_id`.
    pub fn with_terminal(self, runtime_id: &str) -> Self {
        self.with_runtime(FakeRuntime::terminal_capable(runtime_id))
    }

    /// Adds `runtime`, built by one of the [`FakeRuntime`] constructors.
    pub fn with_runtime(mut self, runtime: FakeRuntime) -> Self {
        self.runtimes.push(Arc::new(runtime));
        self
    }

    pub fn fake(&self, runtime_id: &str) -> Arc<FakeRuntime> {
        self.runtimes
            .iter()
            .find(|runtime| runtime.runtime_id.as_str() == runtime_id)
            .cloned()
            .expect("the fake runtime is registered")
    }
}

impl RuntimeRegistryPort for FakeRuntimeRegistry {
    fn runtime(&self, runtime_id: &RuntimeId) -> Option<Arc<dyn AgentRuntime>> {
        self.runtimes
            .iter()
            .find(|runtime| runtime.runtime_id == *runtime_id)
            .map(|runtime| Arc::clone(runtime) as Arc<dyn AgentRuntime>)
    }

    fn runtimes(&self) -> Vec<Arc<dyn AgentRuntime>> {
        let mut runtimes: Vec<Arc<dyn AgentRuntime>> = self
            .runtimes
            .iter()
            .map(|runtime| Arc::clone(runtime) as Arc<dyn AgentRuntime>)
            .collect();
        runtimes.sort_by(|a, b| a.runtime_id().as_str().cmp(b.runtime_id().as_str()));
        runtimes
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
    /// The handshake succeeds, then the process exits with code 1 before the
    /// Core opens the session.
    ExitAfterReady,
    /// The handshake never comes: `wait_ready` returns when the session is
    /// stopped or the timeout passes.
    Hang,
    /// `wait_ready` panics, like an adapter with a bug, its process alive.
    PanicDuringStartup,
}

/// How the turns of a fake that declares `turn_completion` end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeTurns {
    /// Each turn completes right after its echo, with the echo as its result.
    Complete,
    /// Each turn fails with this message right after its echo.
    Fail(String),
    /// Each turn completes right after its echo, with this text as its
    /// result, like a planner's answer.
    Answer(String),
    /// Each turn keeps running until [`FakeRuntimeSession::complete_turn`],
    /// `interrupt`, a crash or `stop` ends it.
    Hold,
}

/// Deterministic runtime without processes: the base of the runtime contract
/// tests. Its sessions echo every input as `echo: <input>` on stdout. One made
/// with [`FakeRuntime::terminal_capable`] also runs terminal sessions: ready
/// once they print their first bytes, echoing what is written to them. One
/// made with [`FakeRuntime::with_turns`] or [`FakeRuntime::per_turn`] also
/// reports the end of each turn and can interrupt it; a per-turn one has a
/// pretend process only while a turn runs.
pub struct FakeRuntime {
    runtime_id: RuntimeId,
    capabilities: RuntimeCapabilities,
    start: Mutex<FakeStart>,
    stop_delay: Mutex<Duration>,
    /// `(send_delay, panicking_sends)` of the sessions started from now on.
    sends: Mutex<(Duration, bool)>,
    turns: Mutex<FakeTurns>,
    health: Mutex<Option<String>>,
    health_delay: Mutex<Duration>,
    health_checks: AtomicUsize,
    sessions: Mutex<Vec<Arc<FakeRuntimeSession>>>,
    environments: Mutex<Vec<Vec<(String, String)>>>,
    skills: Mutex<Vec<Vec<SkillRef>>>,
    roles: Mutex<Vec<AgentRole>>,
    peak_running: AtomicUsize,
    setup: Mutex<Option<RuntimeSetup>>,
    model_options: ModelOptions,
}

impl FakeRuntime {
    pub fn new(runtime_id: &str) -> Self {
        Self::declaring(runtime_id, RuntimeCapabilities::default())
    }

    /// The model names this fake offers (none by default).
    pub fn with_models(mut self, options: ModelOptions) -> Self {
        self.model_options = options;
        self
    }

    /// A fake that declares exactly `capabilities`.
    pub fn declaring(runtime_id: &str, capabilities: RuntimeCapabilities) -> Self {
        let correlation_id = CorrelationId::generate(&SequentialIds::new("fake"));
        Self {
            runtime_id: RuntimeId::parse(runtime_id, &correlation_id).unwrap(),
            capabilities,
            start: Mutex::new(FakeStart::Ready),
            stop_delay: Mutex::new(Duration::ZERO),
            sends: Mutex::new((Duration::ZERO, false)),
            turns: Mutex::new(FakeTurns::Complete),
            health: Mutex::new(None),
            health_delay: Mutex::new(Duration::ZERO),
            health_checks: AtomicUsize::new(0),
            sessions: Mutex::default(),
            environments: Mutex::default(),
            skills: Mutex::default(),
            roles: Mutex::default(),
            peak_running: AtomicUsize::new(0),
            setup: Mutex::new(None),
            model_options: ModelOptions::None,
        }
    }

    /// A fake that declares the `interactive_terminal` capability.
    pub fn terminal_capable(runtime_id: &str) -> Self {
        Self::declaring(
            runtime_id,
            RuntimeCapabilities {
                interactive_terminal: true,
                ..RuntimeCapabilities::default()
            },
        )
    }

    /// A fake that declares `skills` and records the ones each start gets.
    pub fn taking_skills(runtime_id: &str) -> Self {
        Self::declaring(
            runtime_id,
            RuntimeCapabilities {
                skills: true,
                ..RuntimeCapabilities::default()
            },
        )
    }

    /// A persistent fake that reports the end of each turn and can interrupt
    /// it.
    pub fn with_turns(runtime_id: &str) -> Self {
        Self::declaring(
            runtime_id,
            Self::turn_capabilities(ProcessStrategy::Persistent),
        )
    }

    /// A per-turn fake: one pretend process per turn, none between turns.
    pub fn per_turn(runtime_id: &str) -> Self {
        Self::declaring(
            runtime_id,
            Self::turn_capabilities(ProcessStrategy::PerTurn),
        )
    }

    /// A per-turn fake that also runs a turn in another folder
    /// (`workspace_isolation`, ADR 0027), like Codex.
    pub fn isolating(runtime_id: &str) -> Self {
        Self::declaring(
            runtime_id,
            RuntimeCapabilities {
                workspace_isolation: true,
                ..Self::turn_capabilities(ProcessStrategy::PerTurn)
            },
        )
    }

    /// A persistent fake that also declares `heartbeat` (S12): its test
    /// sends the beats with [`FakeRuntimeSession::emit_heartbeat`].
    pub fn heartbeating(runtime_id: &str) -> Self {
        Self::declaring(
            runtime_id,
            RuntimeCapabilities {
                heartbeat: true,
                ..Self::turn_capabilities(ProcessStrategy::Persistent)
            },
        )
    }

    /// A persistent fake like Claude Code (S13.1): it switches models between
    /// turns (`sonnet`, `opus`, `haiku`) and sends its tool permission
    /// requests to the host.
    pub fn switching(runtime_id: &str) -> Self {
        Self::declaring(
            runtime_id,
            RuntimeCapabilities {
                model_switching: true,
                permission_prompts: true,
                ..Self::turn_capabilities(ProcessStrategy::Persistent)
            },
        )
        .with_models(ModelOptions::Fixed(&["sonnet", "opus", "haiku"]))
    }

    /// A persistent fake that can host an Orchestrator (ADR 0035): it reports
    /// turn ends, interrupts, and sends its tool permission requests to the
    /// host, like Claude Code.
    pub fn orchestrating(runtime_id: &str) -> Self {
        Self::declaring(
            runtime_id,
            RuntimeCapabilities {
                permission_prompts: true,
                orchestrator_role: true,
                ..Self::turn_capabilities(ProcessStrategy::Persistent)
            },
        )
    }

    /// A persistent fake like Claude Code (WIT-22): it takes skills, sends its
    /// tool permission requests to the host and its sessions run the `cortex`
    /// command of collaboration.
    pub fn collaborating(runtime_id: &str) -> Self {
        Self::declaring(
            runtime_id,
            RuntimeCapabilities {
                skills: true,
                cortex_cli: true,
                permission_prompts: true,
                ..Self::turn_capabilities(ProcessStrategy::Persistent)
            },
        )
    }

    fn turn_capabilities(process_strategy: ProcessStrategy) -> RuntimeCapabilities {
        RuntimeCapabilities {
            interrupt: true,
            streaming: true,
            turn_completion: true,
            context_handoff: true,
            process_strategy,
            ..RuntimeCapabilities::default()
        }
    }

    pub fn set_start(&self, start: FakeStart) {
        *lock(&self.start) = start;
    }

    /// How the turns of the sessions started from now on end.
    pub fn set_turns(&self, turns: FakeTurns) {
        *lock(&self.turns) = turns;
    }

    /// How long the `stop` of the sessions started from now on takes, like a
    /// runtime that needs its grace period.
    pub fn set_stop_delay(&self, delay: Duration) {
        *lock(&self.stop_delay) = delay;
    }

    /// How the `send` of the sessions started from now on behaves: it
    /// blocks `delay` first, or it panics (see the session's setters).
    pub fn set_sends(&self, delay: Duration, panicking: bool) {
        *lock(&self.sends) = (delay, panicking);
    }

    /// From now on `health` fails with `runtime.not_installed` and `reason`;
    /// `None` makes it healthy again.
    pub fn set_unavailable(&self, reason: Option<&str>) {
        *lock(&self.health) = reason.map(str::to_owned);
    }

    /// What `setup` declares from now on (ADR 0015); none by default.
    pub fn set_setup(&self, setup: Option<RuntimeSetup>) {
        *lock(&self.setup) = setup;
    }

    /// How long `health` takes from now on, like a slow check.
    pub fn set_health_delay(&self, delay: Duration) {
        *lock(&self.health_delay) = delay;
    }

    /// How many times `health` was called.
    pub fn health_checks(&self) -> usize {
        self.health_checks.load(Ordering::SeqCst)
    }

    /// Every session started so far, oldest first.
    pub fn sessions(&self) -> Vec<Arc<FakeRuntimeSession>> {
        lock(&self.sessions).clone()
    }

    /// The `(name, value)` environment each start request carried, oldest
    /// first, also for the starts that failed.
    pub fn environments(&self) -> Vec<Vec<(String, String)>> {
        lock(&self.environments).clone()
    }

    /// The skills each start request carried, oldest first.
    pub fn skills(&self) -> Vec<Vec<SkillRef>> {
        lock(&self.skills).clone()
    }

    /// The role each start request carried, oldest first, also for the
    /// starts that were refused.
    pub fn roles(&self) -> Vec<AgentRole> {
        lock(&self.roles).clone()
    }

    /// Pretend processes alive: one per persistent session that has not
    /// ended, one per running turn of a per-turn session.
    pub fn running(&self) -> usize {
        self.sessions()
            .iter()
            .filter(|session| session.is_running())
            .count()
    }

    /// The most sessions that were running at once, checked at each start.
    pub fn peak_running(&self) -> usize {
        self.peak_running.load(Ordering::SeqCst)
    }
}

impl AgentRuntime for FakeRuntime {
    fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    fn contract_version(&self) -> u32 {
        RUNTIME_CONTRACT_VERSION
    }

    fn identity(&self) -> RuntimeIdentity {
        RuntimeIdentity {
            runtime_id: self.runtime_id.clone(),
            display_name: format!("Fake {}", self.runtime_id),
            adapter_version: "0.0.0-test".to_owned(),
            cli_version: None,
        }
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        self.capabilities
    }

    fn models(&self) -> ModelSupport {
        ModelSupport {
            selectable: true,
            hint: Some("Any model name".to_owned()),
            options: self.model_options,
        }
    }

    fn health(&self, correlation_id: &CorrelationId) -> Result<HealthReport, CortexError> {
        self.health_checks.fetch_add(1, Ordering::SeqCst);
        thread::sleep(*lock(&self.health_delay));
        match lock(&self.health).clone() {
            None => Ok(HealthReport {
                detail: "the fake runtime is always there".to_owned(),
                executable: Some(PathBuf::from(format!("{}.exe", self.runtime_id.as_str()))),
            }),
            Some(reason) => Err(CortexError::new(
                "runtime.not_installed",
                ErrorCategory::Integration,
                reason,
                correlation_id,
            )
            .with_remediation("Install the fake runtime.")),
        }
    }

    fn setup(&self) -> Option<RuntimeSetup> {
        lock(&self.setup).clone()
    }

    fn start(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let start = *lock(&self.start);
        lock(&self.environments).push(
            request
                .environment
                .iter()
                .map(|var| (var.name.clone(), var.value.expose().to_owned()))
                .collect(),
        );
        lock(&self.skills).push(request.skills.clone());
        lock(&self.roles).push(request.role);
        // The contract (ADR 0035): a runtime that does not declare the
        // capability never runs an Orchestrator, not even as a Worker.
        if request.role == AgentRole::Orchestrator && !self.capabilities.orchestrator_role {
            return Err(crate::runtime::capability_missing(
                self.runtime_id.as_str(),
                crate::runtime::ORCHESTRATOR_ROLE,
                correlation_id,
            ));
        }
        if start == FakeStart::FailToLaunch {
            return Err(CortexError::new(
                "runtime.not_installed",
                ErrorCategory::Integration,
                "The fake runtime cannot be launched",
                correlation_id,
            )
            .with_remediation("Install the fake runtime."));
        }
        let (send_delay, panicking_sends) = *lock(&self.sends);
        let session = Arc::new(FakeRuntimeSession {
            process_id: ProcessId::from_string(format!("process-of-{}", request.session_id)),
            start,
            interaction: request.interaction,
            capabilities: self.capabilities,
            turns: Mutex::new(lock(&self.turns).clone()),
            stop_delay: *lock(&self.stop_delay),
            events: Some(events),
            state: Mutex::new(FakeProcess {
                size: request.terminal_size,
                send_delay,
                panicking_sends,
                ..FakeProcess::default()
            }),
            changed: Condvar::new(),
        });
        let mut sessions = lock(&self.sessions);
        sessions.push(Arc::clone(&session));
        let running = sessions
            .iter()
            .filter(|session| session.is_running())
            .count();
        self.peak_running.fetch_max(running, Ordering::SeqCst);
        drop(sessions);
        Ok(Box::new(FakeSessionHandle(session)))
    }
}

/// A fake session and its pretend process (or, per turn, processes).
pub struct FakeRuntimeSession {
    process_id: ProcessId,
    start: FakeStart,
    interaction: InteractionMode,
    capabilities: RuntimeCapabilities,
    turns: Mutex<FakeTurns>,
    stop_delay: Duration,
    events: Option<Arc<dyn RuntimeEventSink>>,
    state: Mutex<FakeProcess>,
    changed: Condvar,
}

#[derive(Default)]
struct FakeProcess {
    /// How the session ended, once it did: what `stop` returns.
    ended: Option<Option<ProcessExit>>,
    /// The turn running now, and its pretend process for a per-turn session.
    turn: Option<ProcessId>,
    /// Turns started so far.
    turns: usize,
    inputs: Vec<String>,
    /// The folder of each input: `None` for the session's, the folder given
    /// to `send_in` otherwise.
    dirs: Vec<Option<PathBuf>>,
    /// The folder of the input `send_in` is delivering.
    next_dir: Option<PathBuf>,
    /// `send` fails while the session lives, like a broken pipe.
    failing_sends: bool,
    /// How long `send` blocks before it echoes, like a full pipe.
    send_delay: Duration,
    /// `send` panics, like an adapter with a bug.
    panicking_sends: bool,
    /// What was typed into the terminal, one entry per write.
    writes: Vec<Vec<u8>>,
    /// The size of the pretend console.
    size: TerminalSize,
    resizes: usize,
    stops: usize,
    /// `stop` and `abort` fail and the session lives on, like a process the
    /// OS does not end.
    failing_stops: bool,
    /// A `wait_ready` that hangs was entered.
    awaiting_ready: bool,
    /// `stop` and `abort` panic, like an adapter with a bug.
    panicking_stops: bool,
    /// The stops that were `abort`s (counted in `stops` too).
    aborts: usize,
    /// The model the next turns run on, once `set_model` set one.
    model: Option<String>,
    /// Every `set_model`, in order.
    models: Vec<String>,
    /// The model of each input, in the order of `inputs`.
    turn_models: Vec<Option<String>>,
    /// `set_model` fails while the session lives.
    failing_model_switch: bool,
    /// `interrupt` is accepted and the turn goes on, like a slow runtime.
    ignoring_interrupts: bool,
    /// Every `interrupt` accepted so far.
    interrupts: usize,
    /// Every `answer_permission`, in order.
    answers: Vec<(String, PermissionAnswer)>,
}

impl FakeRuntimeSession {
    /// A ready session that reports to nobody.
    pub fn new(process_id: &str) -> Self {
        Self {
            process_id: ProcessId::from_string(process_id),
            start: FakeStart::Ready,
            interaction: InteractionMode::Structured,
            capabilities: RuntimeCapabilities::default(),
            turns: Mutex::new(FakeTurns::Complete),
            stop_delay: Duration::ZERO,
            events: None,
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    /// While `true`, `send` fails with `runtime.send_failed` and starts no
    /// turn, though the session stays alive.
    pub fn fail_sends(&self, fail: bool) {
        lock(&self.state).failing_sends = fail;
    }

    /// How the next turns of this session end.
    pub fn set_turns(&self, turns: FakeTurns) {
        *lock(&self.turns) = turns;
    }

    /// While `true`, `stop` and `abort` fail with `process.kill_failed` and
    /// the session lives on.
    pub fn fail_stops(&self, fail: bool) {
        lock(&self.state).failing_stops = fail;
    }

    /// Whether the Core is waiting for a hanging handshake: it holds the
    /// session's runtime by then.
    pub fn is_awaiting_ready(&self) -> bool {
        lock(&self.state).awaiting_ready
    }

    /// While `true`, `stop` and `abort` panic.
    pub fn panic_on_stop(&self, panic: bool) {
        lock(&self.state).panicking_stops = panic;
    }

    /// From now on `send` blocks `delay` before it echoes.
    pub fn set_send_delay(&self, delay: Duration) {
        lock(&self.state).send_delay = delay;
    }

    /// While `true`, `send` panics.
    pub fn panic_on_send(&self, panic: bool) {
        lock(&self.state).panicking_sends = panic;
    }

    fn per_turn(&self) -> bool {
        self.capabilities.process_strategy == ProcessStrategy::PerTurn
    }

    pub fn inputs(&self) -> Vec<String> {
        lock(&self.state).inputs.clone()
    }

    /// The folder each input ran in, in the order of [`Self::inputs`]: `None`
    /// for the session's own.
    pub fn dirs(&self) -> Vec<Option<PathBuf>> {
        lock(&self.state).dirs.clone()
    }

    /// What was written to the terminal, one entry per write.
    pub fn terminal_writes(&self) -> Vec<Vec<u8>> {
        lock(&self.state).writes.clone()
    }

    /// The size of the pretend console and how many times it was resized.
    pub fn terminal_size(&self) -> (TerminalSize, usize) {
        let process = lock(&self.state);
        (process.size, process.resizes)
    }

    /// The console prints `bytes`.
    pub fn emit_terminal(&self, bytes: &[u8]) {
        self.report(RuntimeEvent::Terminal(bytes.to_vec()));
    }

    pub fn stops(&self) -> usize {
        lock(&self.state).stops
    }

    /// How many of [`Self::stops`] cut a start short with `abort`.
    pub fn aborts(&self) -> usize {
        lock(&self.state).aborts
    }

    /// Whether a pretend process is alive: the session's until it ended, or,
    /// per turn, the running turn's.
    pub fn is_running(&self) -> bool {
        let process = lock(&self.state);
        if self.per_turn() {
            process.turn.is_some()
        } else {
            process.ended.is_none()
        }
    }

    /// Whether a turn is running.
    pub fn turn_running(&self) -> bool {
        lock(&self.state).turn.is_some()
    }

    /// The process ends without being asked to: `EXITED` for code 0,
    /// `CRASHED` otherwise. For a persistent session that ends the session;
    /// for a per-turn one it fails the running turn (`process_exited`) and the
    /// session goes on.
    pub fn exit_by_itself(&self, code: i32) {
        let state = if code == 0 {
            ProcessState::Exited
        } else {
            ProcessState::Crashed
        };
        if self.per_turn() {
            if lock(&self.state).turn.take().is_some() {
                self.changed.notify_all();
                self.end_turn(TurnOutcome::Failed {
                    cause: TurnFailure {
                        kind: TurnFailureKind::ProcessExited,
                        message: format!("The turn's process ended with code {code}"),
                    },
                });
            }
            return;
        }
        self.end(Some(ProcessExit {
            state,
            exit_code: Some(code),
        }));
    }

    pub fn emit_output(&self, stream: OutputStream, text: &str) {
        self.report(RuntimeEvent::Output {
            stream,
            text: text.to_owned(),
        });
    }

    /// Reports what the runtime is doing (ADR 0018), as an adapter would.
    pub fn emit_activity(&self, activity: RuntimeActivity) {
        self.report(RuntimeEvent::Activity(activity));
    }

    /// What the ending turn used, as an adapter that counts it reports.
    pub fn emit_usage(&self, usage: crate::runtime::TurnUsage) {
        self.report(RuntimeEvent::Usage(usage));
    }

    /// The turn is alive: a beat of a runtime that declares `heartbeat`.
    pub fn emit_heartbeat(&self) {
        self.report(RuntimeEvent::Heartbeat);
    }

    /// The terminal shows `prompt`, as an adapter that watches for it says.
    pub fn emit_terminal_prompt(&self, prompt: crate::runtime::TerminalPrompt) {
        self.report(RuntimeEvent::TerminalPrompt(prompt));
    }

    /// A tool of the turn asks the host's permission (S13.1).
    pub fn ask_permission(&self, request: ToolRequest) {
        self.report(RuntimeEvent::PermissionRequested(request));
    }

    /// The runtime no longer waits for `request_id`.
    pub fn withdraw_permission(&self, request_id: &str) {
        self.report(RuntimeEvent::PermissionWithdrawn {
            request_id: request_id.to_owned(),
        });
    }

    /// Every `set_model` so far, oldest first.
    pub fn models(&self) -> Vec<String> {
        lock(&self.state).models.clone()
    }

    /// The model each input was sent on, in the order of [`Self::inputs`].
    pub fn turn_models(&self) -> Vec<Option<String>> {
        lock(&self.state).turn_models.clone()
    }

    /// While `true`, `set_model` fails.
    pub fn fail_model_switch(&self, fail: bool) {
        lock(&self.state).failing_model_switch = fail;
    }

    /// While `true`, `interrupt` is accepted but the turn goes on: a runtime
    /// too slow to stop, which only `stop` ends.
    pub fn ignore_interrupts(&self, ignore: bool) {
        lock(&self.state).ignoring_interrupts = ignore;
    }

    /// The interrupts the session accepted so far.
    pub fn interrupts(&self) -> usize {
        lock(&self.state).interrupts
    }

    /// Every answer to a permission request so far, oldest first.
    pub fn permission_answers(&self) -> Vec<(String, PermissionAnswer)> {
        lock(&self.state).answers.clone()
    }

    /// Waits up to `timeout` for `count` answers; returns them.
    pub fn wait_permission_answers(
        &self,
        count: usize,
        timeout: Duration,
    ) -> Vec<(String, PermissionAnswer)> {
        let process = lock(&self.state);
        let (process, _) = self
            .changed
            .wait_timeout_while(process, timeout, |process| process.answers.len() < count)
            .unwrap_or_else(PoisonError::into_inner);
        process.answers.clone()
    }

    /// Ends the held turn as completed, with `result`. Does nothing when no
    /// turn runs.
    pub fn complete_turn(&self, result: &str) {
        if lock(&self.state).turn.take().is_some() {
            self.changed.notify_all();
            self.end_turn(TurnOutcome::Completed {
                result: Some(result.to_owned()),
            });
        }
    }

    /// Ends the session once and reports it outside the lock, like the
    /// Process Manager does before `stop` returns. A per-turn session's
    /// running turn ends with it, unreported: the session is over.
    fn end(&self, exit: Option<ProcessExit>) -> Option<ProcessExit> {
        let exit = {
            let mut process = lock(&self.state);
            if let Some(ended) = process.ended {
                return ended;
            }
            process.turn = None;
            process.ended = Some(exit);
            exit
        };
        self.changed.notify_all();
        self.report(RuntimeEvent::Exited(exit));
        exit
    }

    fn end_turn(&self, outcome: TurnOutcome) {
        self.report(RuntimeEvent::TurnEnded(outcome));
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
    fn process_id(&self) -> Option<ProcessId> {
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

    fn send_in(
        &self,
        input: &str,
        working_dir: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.0.send_in(input, working_dir, correlation_id)
    }

    fn interrupt(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.0.interrupt(correlation_id)
    }

    fn set_model(
        &self,
        model: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Option<String>, CortexError> {
        self.0.set_model(model, correlation_id)
    }

    fn answer_permission(
        &self,
        request_id: &str,
        answer: &PermissionAnswer,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.0.answer_permission(request_id, answer, correlation_id)
    }

    fn terminal(&self) -> Option<&dyn RuntimeTerminal> {
        self.0.terminal()
    }

    fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.0.stop(correlation_id)
    }

    fn abort(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.0.abort(correlation_id)
    }
}

impl RuntimeSession for FakeRuntimeSession {
    fn process_id(&self) -> Option<ProcessId> {
        if self.per_turn() {
            lock(&self.state).turn.clone()
        } else {
            Some(self.process_id.clone())
        }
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
        let crashed = || {
            Some(ProcessExit {
                state: ProcessState::Crashed,
                exit_code: Some(1),
            })
        };
        // A terminal session is ready once it printed its first bytes.
        if self.interaction == InteractionMode::Terminal
            && matches!(self.start, FakeStart::Ready | FakeStart::ExitAfterReady)
        {
            self.emit_terminal(TERMINAL_BANNER);
        }
        match self.start {
            FakeStart::PanicDuringStartup => panic!("the fake runtime's startup panicked"),
            FakeStart::Ready | FakeStart::FailToLaunch => Ok(()),
            FakeStart::ExitAfterReady => {
                self.end(crashed());
                Ok(())
            }
            FakeStart::ExitDuringStartup => {
                self.end(crashed());
                Err(start_failed(
                    "The runtime exited during startup with code 1",
                ))
            }
            FakeStart::Hang => {
                let mut process = lock(&self.state);
                process.awaiting_ready = true;
                let (process, waited) = self
                    .changed
                    .wait_timeout_while(process, timeout, |process| process.ended.is_none())
                    .unwrap_or_else(PoisonError::into_inner);
                Err(start_failed(
                    if waited.timed_out() && process.ended.is_none() {
                        "The runtime did not become ready in time"
                    } else {
                        "The runtime exited before it was ready"
                    },
                ))
            }
        }
    }

    /// Echoes the input. With `turn_completion` the input is a turn, which
    /// ends as [`FakeTurns`] says; a second input while one runs is refused.
    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let dir = lock(&self.state).next_dir.take();
        if self.interaction == InteractionMode::Terminal {
            return Err(unsupported_in_terminal_mode(correlation_id));
        }
        let (delay, panicking) = {
            let process = lock(&self.state);
            (process.send_delay, process.panicking_sends)
        };
        assert!(!panicking, "the fake runtime's send panicked");
        thread::sleep(delay);
        {
            let mut process = lock(&self.state);
            if process.ended.is_some() || process.failing_sends {
                return Err(CortexError::new(
                    "runtime.send_failed",
                    ErrorCategory::Integration,
                    "The runtime session has ended",
                    correlation_id,
                ));
            }
            if self.capabilities.turn_completion {
                if process.turn.is_some() && !self.capabilities.interactive_input {
                    return Err(turn_in_progress(correlation_id));
                }
                process.turns += 1;
                process.turn = Some(ProcessId::from_string(format!(
                    "{}-turn-{}",
                    self.process_id, process.turns
                )));
            }
            process.inputs.push(input.to_owned());
            process.dirs.push(dir);
            let model = process.model.clone();
            process.turn_models.push(model);
        }
        let echo = format!("echo: {input}");
        self.emit_output(OutputStream::Stdout, &echo);
        if self.capabilities.turn_completion {
            let turns = lock(&self.turns).clone();
            match &turns {
                FakeTurns::Complete => self.complete_turn(&echo),
                FakeTurns::Answer(result) => self.complete_turn(result),
                FakeTurns::Fail(message) => {
                    if lock(&self.state).turn.take().is_some() {
                        self.end_turn(TurnOutcome::Failed {
                            cause: TurnFailure {
                                kind: TurnFailureKind::RuntimeError,
                                message: message.clone(),
                            },
                        });
                    }
                }
                FakeTurns::Hold => {}
            }
        }
        Ok(())
    }

    /// `send`, recording `working_dir` as the folder of the turn; refused
    /// without `workspace_isolation`.
    fn send_in(
        &self,
        input: &str,
        working_dir: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if !self.capabilities.workspace_isolation {
            return Err(capability_missing(
                "fake",
                WORKSPACE_ISOLATION,
                correlation_id,
            ));
        }
        lock(&self.state).next_dir = Some(working_dir.to_path_buf());
        self.send(input, correlation_id)
    }

    /// Records the model the next turns run on; refused without
    /// `model_switching`, or while [`Self::fail_model_switch`] says so.
    fn set_model(
        &self,
        model: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Option<String>, CortexError> {
        if !self.capabilities.model_switching {
            return Err(capability_missing("fake", MODEL_SWITCHING, correlation_id));
        }
        let mut process = lock(&self.state);
        if process.failing_model_switch {
            return Err(CortexError::new(
                "runtime.set_model_failed",
                ErrorCategory::Integration,
                "The fake runtime refused the model",
                correlation_id,
            ));
        }
        process.model = Some(model.to_owned());
        process.models.push(model.to_owned());
        Ok(Some(format!("fake-{model}")))
    }

    /// Records the answer; refused without `permission_prompts`.
    fn answer_permission(
        &self,
        request_id: &str,
        answer: &PermissionAnswer,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if !self.capabilities.permission_prompts {
            return Err(capability_missing(
                "fake",
                PERMISSION_PROMPTS,
                correlation_id,
            ));
        }
        lock(&self.state)
            .answers
            .push((request_id.to_owned(), answer.clone()));
        self.changed.notify_all();
        Ok(())
    }

    fn interrupt(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if !self.capabilities.interrupt {
            return Err(capability_missing("fake", "interrupt", correlation_id));
        }
        if self.interaction == InteractionMode::Terminal {
            return Err(unsupported_in_terminal_mode(correlation_id));
        }
        let mut process = lock(&self.state);
        process.interrupts += 1;
        if process.ignoring_interrupts {
            return Ok(());
        }
        if process.turn.take().is_some() {
            drop(process);
            self.changed.notify_all();
            self.end_turn(TurnOutcome::Failed {
                cause: TurnFailure {
                    kind: TurnFailureKind::Interrupted,
                    message: "Interrupted".to_owned(),
                },
            });
        }
        Ok(())
    }

    fn terminal(&self) -> Option<&dyn RuntimeTerminal> {
        (self.interaction == InteractionMode::Terminal).then_some(self as &dyn RuntimeTerminal)
    }

    /// Ends the session: a persistent one's process exits with code 0; a
    /// per-turn one's running turn process is killed, and between turns there
    /// is nothing to end.
    fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        let (turn_running, failing, panicking) = {
            let mut process = lock(&self.state);
            process.stops += 1;
            (
                process.turn.is_some(),
                process.failing_stops,
                process.panicking_stops,
            )
        };
        thread::sleep(self.stop_delay);
        assert!(!panicking, "the fake runtime's stop panicked");
        if failing {
            return Err(CortexError::new(
                "process.kill_failed",
                ErrorCategory::Integration,
                "The fake process could not be ended",
                correlation_id,
            ));
        }
        let exit = if !self.per_turn() {
            Some(ProcessExit {
                state: ProcessState::Exited,
                exit_code: Some(0),
            })
        } else if turn_running {
            Some(ProcessExit {
                state: ProcessState::Killed,
                exit_code: None,
            })
        } else {
            None
        };
        Ok(self.end(exit))
    }

    /// A stop, counted apart in [`FakeRuntimeSession::aborts`].
    fn abort(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        lock(&self.state).aborts += 1;
        self.stop(correlation_id)
    }
}

impl RuntimeTerminal for FakeRuntimeSession {
    /// Records the bytes and echoes them, like a CLI that shows what is typed.
    fn write(&self, bytes: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.while_running(correlation_id, |process| {
            process.writes.push(bytes.to_vec())
        })?;
        self.emit_terminal(bytes);
        Ok(())
    }

    fn resize(
        &self,
        size: TerminalSize,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.while_running(correlation_id, |process| {
            process.size = size;
            process.resizes += 1;
        })
    }
}

impl FakeRuntimeSession {
    /// Applies `change` to the pretend process, or fails once it ended.
    fn while_running(
        &self,
        correlation_id: &CorrelationId,
        change: impl FnOnce(&mut FakeProcess),
    ) -> Result<(), CortexError> {
        let mut process = lock(&self.state);
        if process.ended.is_some() {
            return Err(CortexError::new(
                "runtime.terminal_failed",
                ErrorCategory::Integration,
                "The runtime process has ended",
                correlation_id,
            ));
        }
        change(&mut process);
        Ok(())
    }
}

/// A [`ProcessPort`] that lists the snapshots it is given and reconciles the
/// orphans it is told about. What it "launches" (a verification, ADR 0020)
/// prints the lines it is given and ends as [`FakeExit`] says, at once or
/// when stopped; no OS process exists. One launched in a pseudoconsole
/// ([`ProcessIo::PseudoConsole`]) that does not end at once draws a first
/// screen, shows back what is written to it and remembers its size, like a CLI
/// in a console; one that ends at once ends before drawing anything.
#[derive(Default)]
pub struct FakeProcessPort {
    snapshots: Mutex<Vec<ProcessSnapshot>>,
    orphans: Mutex<OrphanReconciliation>,
    fail_reconcile: AtomicBool,
    reconciliations: AtomicUsize,
    launches: Mutex<Vec<ProcessSpec>>,
    exit: Mutex<FakeExit>,
    output: Mutex<Vec<(OutputStream, String)>>,
    /// Every process launched so far, oldest first, for the tests that act on
    /// one (a console's size, a crash).
    processes: Mutex<Vec<Weak<FakeLaunched>>>,
    /// Launched and neither exited nor stopped.
    alive: Arc<AtomicUsize>,
}

/// How a process the [`FakeProcessPort`] launches ends; by default at once,
/// with code 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeExit {
    /// At once, with this code.
    Code(i32),
    /// Not until it is stopped (or its handle dropped): `KILLED`.
    Hang,
}

impl Default for FakeExit {
    fn default() -> Self {
        Self::Code(0)
    }
}

/// Prepares a verification as it is written: the first element as the
/// executable, the rest as its arguments, no environment; or refuses with
/// `verification.not_run` while told to.
#[derive(Default)]
pub struct FakeVerificationCommands {
    refusal: Mutex<Option<String>>,
    secrets: Mutex<Vec<String>>,
}

impl FakeVerificationCommands {
    /// While `Some`, `prepare` refuses with that reason.
    pub fn refuse(&self, reason: Option<&str>) {
        *lock(&self.refusal) = reason.map(str::to_owned);
    }

    /// The values `secret_values` reports.
    pub fn set_secrets(&self, secrets: &[&str]) {
        *lock(&self.secrets) = secrets.iter().map(|secret| (*secret).to_owned()).collect();
    }
}

impl crate::ports::VerificationCommandPort for FakeVerificationCommands {
    fn prepare(
        &self,
        spec: &crate::verification::VerificationSpec,
        _working_dir: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<crate::ports::PreparedCommand, CortexError> {
        if let Some(reason) = lock(&self.refusal).clone() {
            return Err(CortexError::new(
                "verification.not_run",
                ErrorCategory::User,
                reason,
                correlation_id,
            ));
        }
        Ok(crate::ports::PreparedCommand {
            executable: PathBuf::from(&spec.command[0]),
            args: spec.command[1..].to_vec(),
            raw_arguments: None,
            environment: Vec::new(),
        })
    }

    fn secret_values(&self) -> Vec<crate::secret::Secret> {
        lock(&self.secrets)
            .iter()
            .cloned()
            .map(crate::secret::Secret::new)
            .collect()
    }
}

impl FakeProcessPort {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_processes(&self, snapshots: Vec<ProcessSnapshot>) {
        *lock(&self.snapshots) = snapshots;
    }

    /// What the next reconciliations report.
    pub fn set_orphans(&self, orphans: OrphanReconciliation) {
        *lock(&self.orphans) = orphans;
    }

    /// While `true`, `reconcile_orphans` fails like an unreadable record.
    pub fn fail_reconcile(&self, fail: bool) {
        self.fail_reconcile.store(fail, Ordering::SeqCst);
    }

    /// How many times `reconcile_orphans` ran.
    pub fn reconciliations(&self) -> usize {
        self.reconciliations.load(Ordering::SeqCst)
    }

    /// How the next launched processes end.
    pub fn set_exit(&self, exit: FakeExit) {
        *lock(&self.exit) = exit;
    }

    /// What the next launched processes print before they end.
    pub fn set_output(&self, output: Vec<(OutputStream, String)>) {
        *lock(&self.output) = output;
    }

    /// Every spec launched so far, oldest first.
    pub fn launches(&self) -> Vec<ProcessSpec> {
        lock(&self.launches).clone()
    }

    /// Launched processes that neither exited nor were stopped.
    pub fn alive(&self) -> usize {
        self.alive.load(Ordering::SeqCst)
    }

    /// The size of the console of the latest process launched in one.
    pub fn console_size(&self) -> Option<TerminalSize> {
        let process = lock(&self.processes).last()?.upgrade()?;
        let size = *lock(process.console.as_ref()?);
        Some(size)
    }

    /// Ends the latest process launched, as if it crashed with `exit_code`.
    pub fn crash_latest(&self, exit_code: i32) {
        let process = lock(&self.processes).last().and_then(Weak::upgrade);
        if let Some(process) = process {
            process.end(ProcessExit {
                state: ProcessState::Crashed,
                exit_code: Some(exit_code),
            });
        }
    }
}

/// What a process in a console of the [`FakeProcessPort`] draws when it is up.
const CONSOLE_SCREEN: &[u8] = b"\x1b[2J> ";

/// The handle of a process the [`FakeProcessPort`] launched.
struct FakeLaunched {
    process_id: ProcessId,
    observer: Arc<dyn ProcessObserver>,
    ended: Mutex<Option<ProcessExit>>,
    alive: Arc<AtomicUsize>,
    /// The size of the console of a `PseudoConsole` process.
    console: Option<Mutex<TerminalSize>>,
}

impl FakeLaunched {
    fn end(&self, exit: ProcessExit) -> ProcessExit {
        let mut ended = lock(&self.ended);
        if let Some(exit) = *ended {
            return exit;
        }
        *ended = Some(exit);
        drop(ended);
        self.alive.fetch_sub(1, Ordering::SeqCst);
        self.observer.on_exit(&exit);
        exit
    }
}

impl ProcessHandle for Arc<FakeLaunched> {
    fn process_id(&self) -> &ProcessId {
        &self.process_id
    }

    fn write_stdin(&self, data: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if self.console.is_none() {
            return Ok(());
        }
        if lock(&self.ended).is_some() {
            return Err(CortexError::new(
                "process.write_failed",
                ErrorCategory::Integration,
                "The console is closed",
                correlation_id,
            ));
        }
        // A console shows what is typed.
        self.observer.on_terminal_output(data);
        Ok(())
    }

    fn close_stdin(&self, _correlation_id: &CorrelationId) -> Result<(), CortexError> {
        Ok(())
    }

    fn resize_terminal(
        &self,
        size: TerminalSize,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let Some(console) = &self.console else {
            return Err(CortexError::new(
                "process.not_a_terminal",
                ErrorCategory::Internal,
                "a fake process has no console",
                correlation_id,
            ));
        };
        if lock(&self.ended).is_some() {
            return Err(CortexError::new(
                "process.resize_failed",
                ErrorCategory::Integration,
                "The console is closed",
                correlation_id,
            ));
        }
        *lock(console) = size;
        Ok(())
    }

    fn stop(
        &self,
        _grace: Duration,
        _correlation_id: &CorrelationId,
    ) -> Result<ProcessExit, CortexError> {
        Ok(self.end(ProcessExit {
            state: ProcessState::Killed,
            exit_code: Some(1),
        }))
    }
}

impl Drop for FakeLaunched {
    fn drop(&mut self) {
        self.end(ProcessExit {
            state: ProcessState::Killed,
            exit_code: Some(1),
        });
    }
}

impl ProcessPort for FakeProcessPort {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        _correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        let console = match spec.io {
            ProcessIo::Pipes => None,
            ProcessIo::PseudoConsole(size) => Some(Mutex::new(size)),
        };
        let number = {
            let mut launches = lock(&self.launches);
            launches.push(spec);
            launches.len()
        };
        for (stream, line) in lock(&self.output).iter() {
            observer.on_output(*stream, line);
        }
        self.alive.fetch_add(1, Ordering::SeqCst);
        let drawn = console.is_some();
        let process = Arc::new(FakeLaunched {
            process_id: ProcessId::from_string(format!("fake-process-{number}")),
            observer,
            ended: Mutex::new(None),
            alive: Arc::clone(&self.alive),
            console,
        });
        lock(&self.processes).push(Arc::downgrade(&process));
        match *lock(&self.exit) {
            FakeExit::Code(code) => {
                process.end(ProcessExit {
                    state: if code == 0 {
                        ProcessState::Exited
                    } else {
                        ProcessState::Crashed
                    },
                    exit_code: Some(code),
                });
            }
            // A CLI in a console draws its interface as soon as it is up.
            FakeExit::Hang if drawn => process.observer.on_terminal_output(CONSOLE_SCREEN),
            FakeExit::Hang => {}
        }
        Ok(Box::new(process))
    }

    fn processes(&self) -> Vec<ProcessSnapshot> {
        lock(&self.snapshots).clone()
    }

    fn reconcile_orphans(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<OrphanReconciliation, CortexError> {
        self.reconciliations.fetch_add(1, Ordering::SeqCst);
        if self.fail_reconcile.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "storage.corrupt_record",
                ErrorCategory::Integration,
                "Injected unreadable process record",
                correlation_id,
            ));
        }
        Ok(*lock(&self.orphans))
    }
}

/// What a [`FakeCommands`] answers to one command: the lines it writes, then
/// how it ends.
pub type FakeAnswer = (Vec<String>, Result<CommandOutcome, CortexError>);

type Responder = Box<dyn FnMut(&CommandSpec) -> FakeAnswer + Send>;

/// Runs no process: every command is recorded and answered by the
/// responder the test sets (by default, exit code 0 and no output). An
/// install command is `<method kind>-installer` with the method's source as
/// its argument, unless the tools are said to be missing.
/// Graphify without a process (WIT-58): an update answers what the test set
/// (by default 3 nodes and 2 edges), statuses stay in memory, and a held
/// update waits for its cancel like a slow one.
pub struct FakeCodeGraph {
    updates: Mutex<Vec<PathBuf>>,
    failure: Mutex<Option<&'static str>>,
    hold: AtomicBool,
    statuses: Mutex<BTreeMap<PathBuf, GraphStatus>>,
    asks: Mutex<Vec<(PathBuf, GraphQuestion)>>,
    /// While set, a question finds no graph (`graph.not_built`).
    not_built: AtomicBool,
}

impl Default for FakeCodeGraph {
    fn default() -> Self {
        Self {
            updates: Mutex::default(),
            failure: Mutex::new(None),
            hold: AtomicBool::new(false),
            statuses: Mutex::default(),
            asks: Mutex::default(),
            not_built: AtomicBool::new(false),
        }
    }
}

impl FakeCodeGraph {
    /// Updates fail with this code from now on; `None` lets them succeed.
    pub fn fail_updates(&self, code: Option<&'static str>) {
        *lock(&self.failure) = code;
    }

    pub fn set_not_built(&self, not_built: bool) {
        self.not_built.store(not_built, Ordering::SeqCst);
    }

    pub fn hold_updates(&self, hold: bool) {
        self.hold.store(hold, Ordering::SeqCst);
    }

    /// The project roots updated, in order.
    pub fn updates(&self) -> Vec<PathBuf> {
        lock(&self.updates).clone()
    }

    pub fn asks(&self) -> Vec<(PathBuf, GraphQuestion)> {
        lock(&self.asks).clone()
    }

    pub fn set_status(&self, root: &Path, status: GraphStatus) {
        lock(&self.statuses).insert(root.to_path_buf(), status);
    }

    pub fn status(&self, root: &Path) -> Option<GraphStatus> {
        lock(&self.statuses).get(root).cloned()
    }
}

impl CodeGraphPort for FakeCodeGraph {
    fn probe(&self, _correlation_id: &CorrelationId) -> Result<String, CortexError> {
        Ok("0.9.106".to_owned())
    }

    fn update(
        &self,
        root: &Path,
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<GraphBuild, CortexError> {
        lock(&self.updates).push(root.to_path_buf());
        while self.hold.load(Ordering::SeqCst) {
            if cancel.load(Ordering::SeqCst) {
                return Err(CortexError::new(
                    "graph.cancelled",
                    ErrorCategory::Integration,
                    "cancelled",
                    correlation_id,
                ));
            }
            thread::sleep(Duration::from_millis(2));
        }
        match *lock(&self.failure) {
            Some(code) => Err(CortexError::new(
                code,
                ErrorCategory::Integration,
                format!("the fake update failed with {code}"),
                correlation_id,
            )),
            None => Ok(GraphBuild {
                nodes: Some(3),
                edges: Some(2),
                ..GraphBuild::default()
            }),
        }
    }

    fn ask(
        &self,
        root: &Path,
        question: &GraphQuestion,
        _correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        lock(&self.asks).push((root.to_path_buf(), question.clone()));
        if self.not_built.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "graph.not_built",
                ErrorCategory::User,
                "no graph",
                _correlation_id,
            ));
        }
        Ok(format!("NODE answer for {question:?}"))
    }

    fn read_status(&self, root: &Path) -> Option<GraphStatus> {
        self.status(root)
    }

    fn write_status(
        &self,
        root: &Path,
        status: &GraphStatus,
        _correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.set_status(root, status.clone());
        Ok(())
    }
}

pub struct FakeCommands {
    runs: Mutex<Vec<CommandSpec>>,
    responder: Mutex<Responder>,
    tools_missing: AtomicBool,
    /// While set, an install command waits for its cancel, like a slow one.
    hold_installs: AtomicBool,
}

impl Default for FakeCommands {
    fn default() -> Self {
        Self {
            runs: Mutex::default(),
            responder: Mutex::new(Box::new(|_| {
                (
                    Vec::new(),
                    Ok(CommandOutcome {
                        exit_code: Some(0),
                        ..CommandOutcome::default()
                    }),
                )
            })),
            tools_missing: AtomicBool::new(false),
            hold_installs: AtomicBool::new(false),
        }
    }
}

impl FakeCommands {
    pub fn respond(&self, responder: impl FnMut(&CommandSpec) -> FakeAnswer + Send + 'static) {
        *lock(&self.responder) = Box::new(responder);
    }

    pub fn set_tools_missing(&self, missing: bool) {
        self.tools_missing.store(missing, Ordering::SeqCst);
    }

    pub fn hold_installs(&self, hold: bool) {
        self.hold_installs.store(hold, Ordering::SeqCst);
    }

    /// Every command run so far, oldest first.
    pub fn runs(&self) -> Vec<CommandSpec> {
        lock(&self.runs).clone()
    }

    /// The install commands run so far.
    pub fn installs(&self) -> Vec<CommandSpec> {
        self.runs()
            .into_iter()
            .filter(|spec| spec.executable.to_string_lossy().ends_with("-installer"))
            .collect()
    }
}

impl CommandPort for FakeCommands {
    fn run(
        &self,
        spec: &CommandSpec,
        on_line: &mut dyn FnMut(&str),
        cancel: &AtomicBool,
        _: &CorrelationId,
    ) -> Result<CommandOutcome, CortexError> {
        lock(&self.runs).push(spec.clone());
        let install = spec.executable.to_string_lossy().ends_with("-installer");
        while install && self.hold_installs.load(Ordering::SeqCst) {
            if cancel.load(Ordering::SeqCst) {
                return Ok(CommandOutcome {
                    cancelled: true,
                    ..CommandOutcome::default()
                });
            }
            thread::sleep(Duration::from_millis(5));
        }
        let (lines, outcome) = (lock(&self.responder))(spec);
        for line in &lines {
            on_line(line);
        }
        outcome
    }

    fn install_command(
        &self,
        method: &InstallMethod,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<CommandSpec, CortexError> {
        if self.tools_missing.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "setup.tool_missing",
                ErrorCategory::Integration,
                format!("The tool for {} was not found", method.kind()),
                correlation_id,
            )
            .with_remediation("Install the tool, or the CLI by hand."));
        }
        Ok(CommandSpec {
            executable: PathBuf::from(format!("{}-installer", method.kind())),
            args: vec![method.source()],
            environment: Vec::new(),
            timeout,
            stdin: Vec::new(),
        })
    }
}

/// The setup record in memory; `set_unreadable` makes reads fail like a
/// corrupt file.
#[derive(Default)]
pub struct InMemorySetupRecord(Mutex<Option<Timestamp>>, AtomicBool);

impl InMemorySetupRecord {
    pub fn set_unreadable(&self, unreadable: bool) {
        self.1.store(unreadable, Ordering::SeqCst);
    }
}

impl SetupRecordRepository for InMemorySetupRecord {
    fn finished_at(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Timestamp>, CortexError> {
        if self.1.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "storage.corrupt_record",
                ErrorCategory::Integration,
                "Injected unreadable setup record",
                correlation_id,
            ));
        }
        Ok(*lock(&self.0))
    }

    fn finish(&self, at: Timestamp, _: &CorrelationId) -> Result<(), CortexError> {
        lock(&self.0).get_or_insert(at);
        Ok(())
    }
}

/// A locator with a fixed search path and fixed known folders, so adapter
/// tests never depend on the machine's `PATH` or profile (ADR 0015).
#[derive(Debug, Clone, Default)]
pub struct FixedLocator {
    pub dirs: Vec<PathBuf>,
    pub folders: Vec<(KnownFolder, PathBuf)>,
}

impl FixedLocator {
    pub fn searching(dirs: impl IntoIterator<Item = impl Into<PathBuf>>) -> Self {
        Self {
            dirs: dirs.into_iter().map(Into::into).collect(),
            folders: Vec::new(),
        }
    }

    pub fn with_folder(mut self, folder: KnownFolder, path: impl Into<PathBuf>) -> Self {
        self.folders.push((folder, path.into()));
        self
    }
}

impl ExecutableLocator for FixedLocator {
    fn search_path(&self) -> Vec<PathBuf> {
        self.dirs.clone()
    }

    fn known_folder(&self, folder: KnownFolder) -> Option<PathBuf> {
        self.folders
            .iter()
            .find(|(known, _)| *known == folder)
            .map(|(_, path)| path.clone())
    }
}

/// The `settings` record in memory; `set_unreadable` makes `load` fail like a
/// corrupt file.
#[derive(Default)]
pub struct InMemorySettings {
    saved: Mutex<Option<CoreSettings>>,
    unreadable: AtomicBool,
    saves: AtomicUsize,
}

impl InMemorySettings {
    pub fn with(settings: CoreSettings) -> Self {
        let store = Self::default();
        *lock(&store.saved) = Some(settings);
        store
    }

    pub fn set_unreadable(&self, unreadable: bool) {
        self.unreadable.store(unreadable, Ordering::SeqCst);
    }

    pub fn saved(&self) -> Option<CoreSettings> {
        lock(&self.saved).clone()
    }

    pub fn saves(&self) -> usize {
        self.saves.load(Ordering::SeqCst)
    }
}

impl SettingsRepository for InMemorySettings {
    fn load(&self, correlation_id: &CorrelationId) -> Result<Option<CoreSettings>, CortexError> {
        if self.unreadable.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "storage.corrupt_record",
                ErrorCategory::Integration,
                "Injected unreadable settings",
                correlation_id,
            ));
        }
        Ok(lock(&self.saved).clone())
    }

    fn save(&self, settings: &CoreSettings, _: &CorrelationId) -> Result<(), CortexError> {
        *lock(&self.saved) = Some(settings.clone());
        self.saves.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// How the [`FakeRouter`] answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeRoute {
    /// Answers this text after `delay`.
    Answer(String, Duration),
    /// Fails with this code (`router.unavailable`, `router.not_configured`).
    Fail(&'static str),
}

/// A model router that answers as told and counts its calls and requests.
pub struct FakeRouter {
    route: Mutex<FakeRoute>,
    timeout: Duration,
    requests: Mutex<Vec<serde_json::Value>>,
}

impl FakeRouter {
    pub fn answering(answer: &str) -> Self {
        Self {
            route: Mutex::new(FakeRoute::Answer(answer.to_owned(), Duration::ZERO)),
            timeout: Duration::from_millis(500),
            requests: Mutex::default(),
        }
    }

    pub fn set_route(&self, route: FakeRoute) {
        *lock(&self.route) = route;
    }

    /// Every request it was asked, oldest first.
    pub fn requests(&self) -> Vec<serde_json::Value> {
        lock(&self.requests).clone()
    }
}

impl ModelRouterPort for FakeRouter {
    fn route(
        &self,
        request: &serde_json::Value,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        lock(&self.requests).push(request.clone());
        let route = lock(&self.route).clone();
        match route {
            FakeRoute::Answer(answer, delay) => {
                thread::sleep(delay);
                Ok(answer)
            }
            FakeRoute::Fail(code) => Err(CortexError::new(
                code,
                ErrorCategory::Integration,
                "Injected router failure",
                correlation_id,
            )),
        }
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    fn status(&self) -> RouterStatus {
        RouterStatus {
            name: Some("Fake router".to_owned()),
            state: "ready",
            detail: None,
        }
    }
}

// ------------------------------------------------- GitHub (session 06) --

/// `GitHubLinkRepository` in memory.
#[derive(Default)]
pub struct InMemoryGitHubLinks {
    links: Mutex<BTreeMap<String, crate::github::GitHubLink>>,
}

impl crate::github::GitHubLinkRepository for InMemoryGitHubLinks {
    fn get(
        &self,
        project_id: &ProjectId,
        _correlation_id: &CorrelationId,
    ) -> Result<Option<crate::github::GitHubLink>, CortexError> {
        Ok(lock(&self.links).get(project_id.as_str()).cloned())
    }

    fn set(
        &self,
        project_id: &ProjectId,
        link: &crate::github::GitHubLink,
        _correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        lock(&self.links).insert(project_id.as_str().to_owned(), link.clone());
        Ok(())
    }

    fn remove(
        &self,
        project_id: &ProjectId,
        _correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        lock(&self.links).remove(project_id.as_str());
        Ok(())
    }
}

/// `GitHubTokenStore` in memory. `refuse_saves` makes it behave as a system that cannot seal anything.
#[derive(Default)]
pub struct InMemoryGitHubTokens {
    kept: Mutex<Option<crate::github::GitHubAuthorization>>,
    refuse: AtomicBool,
}

impl InMemoryGitHubTokens {
    pub fn refuse_saves(&self) {
        self.refuse.store(true, Ordering::SeqCst);
    }

    /// What is kept now (a test reads it to see a rotation or a clear).
    pub fn kept(&self) -> Option<crate::github::GitHubAuthorization> {
        lock(&self.kept).clone()
    }

    /// Puts an authorization there as a previous run would have left it.
    pub fn put(&self, authorization: crate::github::GitHubAuthorization) {
        *lock(&self.kept) = Some(authorization);
    }
}

impl crate::github::GitHubTokenStore for InMemoryGitHubTokens {
    fn load(
        &self,
        _correlation_id: &CorrelationId,
    ) -> Result<Option<crate::github::GitHubAuthorization>, CortexError> {
        Ok(self.kept())
    }

    fn save(
        &self,
        authorization: &crate::github::GitHubAuthorization,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if self.refuse.load(Ordering::SeqCst) {
            return Err(crate::github::error(
                crate::github::VAULT_UNAVAILABLE,
                correlation_id,
            ));
        }
        *lock(&self.kept) = Some(authorization.clone());
        Ok(())
    }

    fn clear(&self, _correlation_id: &CorrelationId) -> Result<(), CortexError> {
        *lock(&self.kept) = None;
        Ok(())
    }
}

/// What a `FakeGitHub` was asked, to see which token reached it and how often.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubCall {
    pub operation: &'static str,
    /// The access (or refresh) token the call carried.
    pub token: String,
}

/// A scripted GitHub: queues of answers for the device flow and the refresh, lists for the REST calls, and error
/// codes to fail the next calls with.
pub struct FakeGitHub {
    state: Mutex<FakeGitHubState>,
}

struct FakeGitHubState {
    device_error: Option<&'static str>,
    polls: std::collections::VecDeque<Result<crate::github::PollOutcome, &'static str>>,
    refreshes: std::collections::VecDeque<Result<crate::github::GitHubGrant, &'static str>>,
    login: Result<String, &'static str>,
    installations: Vec<crate::github::Installation>,
    repositories: BTreeMap<u64, Vec<crate::github::RemoteRepository>>,
    branches: BTreeMap<String, Vec<crate::github::RemoteBranch>>,
    /// Fails the next REST calls, one code each.
    failures: std::collections::VecDeque<&'static str>,
    page_size: usize,
    calls: Vec<GitHubCall>,
    /// Runs when the login is asked (a test uses it to act "while the login is read").
    on_login: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for FakeGitHub {
    fn default() -> Self {
        Self {
            state: Mutex::new(FakeGitHubState {
                device_error: None,
                polls: std::collections::VecDeque::new(),
                refreshes: std::collections::VecDeque::new(),
                login: Ok("octocat".to_owned()),
                installations: Vec::new(),
                repositories: BTreeMap::new(),
                branches: BTreeMap::new(),
                failures: std::collections::VecDeque::new(),
                page_size: crate::github::PAGE_SIZE,
                calls: Vec::new(),
                on_login: None,
            }),
        }
    }
}

impl FakeGitHub {
    pub fn grant(access: &str, refresh: Option<&str>) -> crate::github::GitHubGrant {
        crate::github::GitHubGrant {
            access_token: crate::secret::Secret::new(access),
            refresh_token: refresh.map(crate::secret::Secret::new),
            expires_in_secs: refresh.map(|_| 28_800),
            refresh_expires_in_secs: refresh.map(|_| 15_897_600),
        }
    }

    pub fn fail_device_code(&self, code: &'static str) {
        lock(&self.state).device_error = Some(code);
    }

    pub fn push_poll(&self, answer: Result<crate::github::PollOutcome, &'static str>) {
        lock(&self.state).polls.push_back(answer);
    }

    pub fn push_refresh(&self, answer: Result<crate::github::GitHubGrant, &'static str>) {
        lock(&self.state).refreshes.push_back(answer);
    }

    pub fn set_login(&self, login: Result<&str, &'static str>) {
        lock(&self.state).login = login.map(str::to_owned);
    }

    /// An installation of the App with `permissions` holding `repositories`.
    pub fn add_installation(
        &self,
        id: u64,
        permissions: &[(&str, &str)],
        repositories: Vec<crate::github::RemoteRepository>,
    ) {
        let mut state = lock(&self.state);
        state.installations.push(crate::github::Installation {
            id,
            permissions: permissions
                .iter()
                .map(|(name, level)| ((*name).to_owned(), (*level).to_owned()))
                .collect(),
        });
        state.repositories.insert(id, repositories);
    }

    pub fn set_branches(&self, full_name: &str, branches: Vec<crate::github::RemoteBranch>) {
        lock(&self.state)
            .branches
            .insert(full_name.to_owned(), branches);
    }

    /// The next REST call (not the device flow, not the refresh) fails with `code`.
    pub fn fail_next(&self, code: &'static str) {
        lock(&self.state).failures.push_back(code);
    }

    pub fn on_login(&self, action: impl Fn() + Send + Sync + 'static) {
        lock(&self.state).on_login = Some(Arc::new(action));
    }

    pub fn set_page_size(&self, size: usize) {
        lock(&self.state).page_size = size;
    }

    pub fn calls(&self) -> Vec<GitHubCall> {
        lock(&self.state).calls.clone()
    }

    pub fn calls_of(&self, operation: &str) -> usize {
        lock(&self.state)
            .calls
            .iter()
            .filter(|call| call.operation == operation)
            .count()
    }

    fn rest(
        &self,
        operation: &'static str,
        token: &crate::secret::Secret,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let mut state = lock(&self.state);
        state.calls.push(GitHubCall {
            operation,
            token: token.expose().to_owned(),
        });
        match state.failures.pop_front() {
            Some(code) => Err(crate::github::error(code, correlation_id)),
            None => Ok(()),
        }
    }
}

fn fake_page<T: Clone>(items: &[T], page: usize, size: usize) -> crate::github::Page<T> {
    let from = page.max(1).saturating_sub(1) * size;
    crate::github::Page {
        items: items.iter().skip(from).take(size).cloned().collect(),
        has_next: items.len() > from + size,
    }
}

impl crate::github::GitHubPort for FakeGitHub {
    fn device_code(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<crate::github::DeviceCode, CortexError> {
        if let Some(code) = lock(&self.state).device_error {
            return Err(crate::github::error(code, correlation_id));
        }
        Ok(crate::github::DeviceCode {
            device_code: crate::secret::Secret::new("fake-device-code-0123456789"),
            user_code: "WDJB-MJHT".to_owned(),
            verification_uri: "https://github.com/login/device".to_owned(),
            interval: Duration::from_secs(5),
            expires_in: Duration::from_secs(900),
        })
    }

    fn poll(
        &self,
        device_code: &crate::secret::Secret,
        correlation_id: &CorrelationId,
    ) -> Result<crate::github::PollOutcome, CortexError> {
        let mut state = lock(&self.state);
        state.calls.push(GitHubCall {
            operation: "poll",
            token: device_code.expose().to_owned(),
        });
        match state.polls.pop_front() {
            Some(Ok(outcome)) => Ok(outcome),
            Some(Err(code)) => Err(crate::github::error(code, correlation_id)),
            None => Ok(crate::github::PollOutcome::Pending),
        }
    }

    fn refresh(
        &self,
        refresh_token: &crate::secret::Secret,
        correlation_id: &CorrelationId,
    ) -> Result<crate::github::GitHubGrant, CortexError> {
        let mut state = lock(&self.state);
        state.calls.push(GitHubCall {
            operation: "refresh",
            token: refresh_token.expose().to_owned(),
        });
        match state.refreshes.pop_front() {
            Some(Ok(grant)) => Ok(grant),
            Some(Err(code)) => Err(crate::github::error(code, correlation_id)),
            None => Err(crate::github::error(
                crate::github::AUTHORIZATION_EXPIRED,
                correlation_id,
            )),
        }
    }

    fn login(
        &self,
        access_token: &crate::secret::Secret,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        self.rest("login", access_token, correlation_id)?;
        let action = lock(&self.state).on_login.clone();
        if let Some(action) = action {
            action();
        }
        lock(&self.state)
            .login
            .clone()
            .map_err(|code| crate::github::error(code, correlation_id))
    }

    fn installations(
        &self,
        access_token: &crate::secret::Secret,
        page: usize,
        correlation_id: &CorrelationId,
    ) -> Result<crate::github::Page<crate::github::Installation>, CortexError> {
        self.rest("installations", access_token, correlation_id)?;
        let state = lock(&self.state);
        Ok(fake_page(&state.installations, page, state.page_size))
    }

    fn installation_repositories(
        &self,
        access_token: &crate::secret::Secret,
        installation_id: u64,
        page: usize,
        correlation_id: &CorrelationId,
    ) -> Result<crate::github::Page<crate::github::RemoteRepository>, CortexError> {
        self.rest("installation_repositories", access_token, correlation_id)?;
        let state = lock(&self.state);
        let repositories = state
            .repositories
            .get(&installation_id)
            .cloned()
            .unwrap_or_default();
        Ok(fake_page(&repositories, page, state.page_size))
    }

    fn branches(
        &self,
        access_token: &crate::secret::Secret,
        full_name: &str,
        page: usize,
        correlation_id: &CorrelationId,
    ) -> Result<crate::github::Page<crate::github::RemoteBranch>, CortexError> {
        self.rest("branches", access_token, correlation_id)?;
        let state = lock(&self.state);
        match state.branches.get(full_name) {
            Some(branches) => Ok(fake_page(branches, page, state.page_size)),
            None => Err(crate::github::error(
                crate::github::REPOSITORY_NOT_ACCESSIBLE,
                correlation_id,
            )),
        }
    }

    fn branch(
        &self,
        access_token: &crate::secret::Secret,
        full_name: &str,
        branch: &str,
        correlation_id: &CorrelationId,
    ) -> Result<crate::github::RemoteBranch, CortexError> {
        self.rest("branch", access_token, correlation_id)?;
        let state = lock(&self.state);
        match state.branches.get(full_name) {
            None => Err(crate::github::error(
                crate::github::REPOSITORY_NOT_ACCESSIBLE,
                correlation_id,
            )),
            Some(branches) => branches
                .iter()
                .find(|candidate| candidate.name == branch)
                .cloned()
                .ok_or_else(|| {
                    crate::github::error(crate::github::BRANCH_NOT_FOUND, correlation_id)
                }),
        }
    }
}

/// What a `FakeLocalRepository` answers for one folder.
#[derive(Default, Clone)]
pub struct FakeRepo {
    pub changes: crate::local_repository::RepositoryChanges,
    pub history: Vec<crate::local_repository::CommitSummary>,
    pub diffs: BTreeMap<String, crate::local_repository::FileDiff>,
    pub remotes: Vec<crate::local_repository::LocalGitHubRemote>,
    /// Every call fails with this `repository.*` code.
    pub error: Option<&'static str>,
}

/// `LocalRepositoryPort` that answers what a test set for a folder, and `repository.not_a_repository` otherwise.
#[derive(Default)]
pub struct FakeLocalRepository {
    repos: Mutex<Vec<(PathBuf, FakeRepo)>>,
}

impl FakeLocalRepository {
    pub fn set(&self, root: impl Into<PathBuf>, repo: FakeRepo) {
        let root = root.into();
        let mut repos = lock(&self.repos);
        repos.retain(|(stored, _)| *stored != root);
        repos.push((root, repo));
    }

    fn of(&self, root: &Path, correlation_id: &CorrelationId) -> Result<FakeRepo, CortexError> {
        let repo = lock(&self.repos)
            .iter()
            .find(|(stored, _)| stored == root)
            .map(|(_, repo)| repo.clone());
        match repo {
            None => Err(crate::local_repository::error(
                crate::local_repository::NOT_A_REPOSITORY,
                correlation_id,
            )),
            Some(FakeRepo {
                error: Some(code), ..
            }) => Err(crate::local_repository::error(code, correlation_id)),
            Some(repo) => Ok(repo),
        }
    }
}

impl crate::local_repository::LocalRepositoryPort for FakeLocalRepository {
    fn changes(
        &self,
        root: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<crate::local_repository::RepositoryChanges, CortexError> {
        Ok(self.of(root, correlation_id)?.changes)
    }

    fn history(
        &self,
        root: &Path,
        limit: usize,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<crate::local_repository::CommitSummary>, CortexError> {
        let mut history = self.of(root, correlation_id)?.history;
        history.truncate(limit);
        Ok(history)
    }

    fn diff(
        &self,
        root: &Path,
        path: &str,
        correlation_id: &CorrelationId,
    ) -> Result<crate::local_repository::FileDiff, CortexError> {
        let repo = self.of(root, correlation_id)?;
        if repo.changes.file(path).is_none() {
            return Err(crate::local_repository::error(
                crate::local_repository::PATH_NOT_CHANGED,
                correlation_id,
            ));
        }
        Ok(repo
            .diffs
            .get(path)
            .cloned()
            .unwrap_or_else(|| crate::local_repository::FileDiff {
                path: path.to_owned(),
                lines: Vec::new(),
                truncated: false,
                binary: false,
                secrets_masked: false,
            }))
    }

    fn github_remotes(
        &self,
        root: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<crate::local_repository::LocalGitHubRemote>, CortexError> {
        Ok(self.of(root, correlation_id)?.remotes)
    }
}

/// Snapshots kept in memory: `take` records the Project and the reason (or
/// refuses, while `fail` is set), `list` answers them newest first and
/// `restore` records the id it was asked for.
#[derive(Default)]
pub struct FakeSnapshots {
    kept: Mutex<Vec<SnapshotInfo>>,
    restored: Mutex<Vec<String>>,
    fail: AtomicBool,
}

impl FakeSnapshots {
    /// From now on `take` fails with `snapshot.too_large`.
    pub fn fail_take(&self, fail: bool) {
        self.fail.store(fail, Ordering::SeqCst);
    }

    /// Every snapshot taken, oldest first, as `(project, reason)`.
    pub fn taken(&self) -> Vec<(ProjectId, SnapshotReason)> {
        lock(&self.kept)
            .iter()
            .map(|info| (info.project_id.clone(), info.reason))
            .collect()
    }

    /// The ids `restore` was asked for, in order.
    pub fn restored(&self) -> Vec<String> {
        lock(&self.restored).clone()
    }
}

impl SnapshotPort for FakeSnapshots {
    fn take(
        &self,
        project: &Project,
        reason: SnapshotReason,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<SnapshotInfo, CortexError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(CortexError::new(
                "snapshot.too_large",
                ErrorCategory::User,
                "The folder is too large to snapshot",
                correlation_id,
            ));
        }
        let mut kept = lock(&self.kept);
        let info = SnapshotInfo {
            snapshot_id: format!("{}-{}", kept.len() + 1, reason.as_str()),
            project_id: project.project_id().clone(),
            taken_at: now,
            reason,
            files: 1,
            bytes: 1,
        };
        kept.push(info.clone());
        Ok(info)
    }

    fn list(
        &self,
        project_id: &ProjectId,
        _correlation_id: &CorrelationId,
    ) -> Result<Vec<SnapshotInfo>, CortexError> {
        Ok(lock(&self.kept)
            .iter()
            .rev()
            .filter(|info| &info.project_id == project_id)
            .cloned()
            .collect())
    }

    fn restore(
        &self,
        snapshot: &SnapshotInfo,
        _project: &Project,
        _correlation_id: &CorrelationId,
    ) -> Result<RestoreReport, CortexError> {
        lock(&self.restored).push(snapshot.snapshot_id.clone());
        Ok(RestoreReport {
            restored: snapshot.files,
            ..RestoreReport::default()
        })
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

/// A [`StoragePort`](crate::ports::StoragePort) kept in memory: records by key,
/// each with the `schema_version` it was written with.
#[derive(Default)]
pub struct InMemoryStorage {
    records: Mutex<BTreeMap<String, (u32, serde_json::Value)>>,
}

impl crate::ports::StoragePort for InMemoryStorage {
    fn read_record(
        &self,
        key: &str,
        schema_version: u32,
        correlation_id: &CorrelationId,
    ) -> Result<Option<serde_json::Value>, CortexError> {
        let records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        match records.get(key) {
            None => Ok(None),
            Some((version, fields)) if *version == schema_version => Ok(Some(fields.clone())),
            Some((version, _)) => Err(CortexError::new(
                "storage.schema_mismatch",
                ErrorCategory::Internal,
                format!("record {key} has schema_version {version}, not {schema_version}"),
                correlation_id,
            )),
        }
    }

    fn write_record(
        &self,
        key: &str,
        schema_version: u32,
        fields: &serde_json::Value,
        _correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned(), (schema_version, fields.clone()));
        Ok(())
    }
}
