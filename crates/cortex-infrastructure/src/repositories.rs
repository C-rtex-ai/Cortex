use std::collections::{BTreeMap, HashSet};
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::agent::Agent;
use cortex_domain::collaboration::CollaborationLog;
use cortex_domain::conversation::Conversation;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::github::{GitHubLink, GitHubLinkRepository};
use cortex_domain::ids::{AgentId, CorrelationId, ObjectiveId, ProjectId};
use cortex_domain::message::MessageLog;
use cortex_domain::ports::{
    AgentRepository, CollaborationRepository, ConversationRepository, FilesystemPort,
    MessageRepository, ObjectiveRepository, ProjectContextRepository, ProjectRepository,
    ProposalRepository, SettingsRepository, SetupRecordRepository, SkillApprovalRepository,
    StoragePort,
};
use cortex_domain::project::Project;
use cortex_domain::project_context::{InstructionDecision, ProjectContext};
use cortex_domain::proposal::ProposalLog;
use cortex_domain::settings::{CoreSettings, SETTINGS_RECORD, SETTINGS_SCHEMA_VERSION};
use cortex_domain::skill::SkillApproval;
use cortex_domain::task::Objective;
use cortex_domain::time::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::storage::{CORRUPT_RECORD, FileStorage, UNSUPPORTED_SCHEMA_VERSION};

const PROJECTS_RECORD: &str = "projects";
const AGENTS_RECORD: &str = "agents";
const OBJECTIVES_RECORD: &str = "objectives";
const CONVERSATIONS_RECORD: &str = "conversations";
const SKILLS_RECORD: &str = "skills";
const PROJECT_CONTEXT_RECORD: &str = "project_context";
const SETUP_RECORD: &str = "setup";
const MESSAGES_RECORD: &str = "messages";
const PROPOSALS_RECORD: &str = "proposals";
const COLLABORATION_RECORD: &str = "collaboration";
const GITHUB_LINKS_RECORD: &str = "github_links";
const SCHEMA_VERSION: u32 = 1;
/// `objectives.json` since sprint S06: the Executions of the Tasks are the
/// Objective's `executions`, beside its `tasks`. Every other record stays 1.
pub const OBJECTIVES_SCHEMA_VERSION: u32 = 3;
/// The schema `objectives.json` had before ADR 0020.
const OBJECTIVES_V1: u32 = 1;
/// The schema of ADR 0020: Tasks may be `BLOCKED` and their attempts, inside
/// them, carry verification records; Tasks carry evidence and decisions.
const OBJECTIVES_V2: u32 = 2;
/// The copies the migration keeps of a v1 or a v2 file, in the data
/// directory.
pub const OBJECTIVES_V1_BACKUP: &str = "objectives.v1.json.bak";
pub const OBJECTIVES_V2_BACKUP: &str = "objectives.v2.json.bak";

/// Projects stored as the `projects` record.
pub struct FileProjectRepository {
    projects: Collection<Project>,
}

impl FileProjectRepository {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self {
            projects: Collection::new(storage, PROJECTS_RECORD, |project| {
                project.project_id().as_str()
            }),
        }
    }
}

impl ProjectRepository for FileProjectRepository {
    fn insert(&self, project: &Project, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.projects.modify(correlation_id, |projects| {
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
        })
    }

    fn get(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Project>, CortexError> {
        Ok(self
            .projects
            .load(correlation_id)?
            .into_iter()
            .find(|stored| stored.project_id() == project_id))
    }

    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Project>, CortexError> {
        self.projects.load(correlation_id)
    }

    fn remove(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        let mut removed = false;
        self.projects.modify(correlation_id, |projects| {
            let before = projects.len();
            projects.retain(|stored| stored.project_id() != project_id);
            removed = projects.len() < before;
            Ok(())
        })?;
        Ok(removed)
    }
}

/// Agents stored as the `agents` record.
pub struct FileAgentRepository {
    agents: Collection<Agent>,
}

impl FileAgentRepository {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self {
            agents: Collection::new(storage, AGENTS_RECORD, |agent| agent.agent_id().as_str()),
        }
    }
}

impl AgentRepository for FileAgentRepository {
    fn insert(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.agents.modify(correlation_id, |agents| {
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
        })
    }

    fn update(&self, agent: &Agent, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.agents.modify(correlation_id, |agents| {
            let stored = agents
                .iter_mut()
                .find(|stored| stored.agent_id() == agent.agent_id())
                .ok_or_else(|| Agent::not_found_error(agent.agent_id(), correlation_id))?;
            *stored = agent.clone();
            Ok(())
        })
    }

    fn remove(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.agents.modify(correlation_id, |agents| {
            let index = agents
                .iter()
                .position(|stored| stored.agent_id() == agent_id)
                .ok_or_else(|| Agent::not_found_error(agent_id, correlation_id))?;
            agents.remove(index);
            Ok(())
        })
    }

    fn get(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Agent>, CortexError> {
        Ok(self
            .agents
            .load(correlation_id)?
            .into_iter()
            .find(|stored| stored.agent_id() == agent_id))
    }

    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Agent>, CortexError> {
        self.agents.load(correlation_id)
    }
}

/// What the boot migration of `objectives.json` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectivesMigration {
    /// Missing, already v3, or of a version this Cortex does not migrate
    /// (the repository then refuses it with `storage.unsupported_schema_version`).
    NotNeeded,
    /// It was v`from`: the copy is at `backup` and the record is v3 now.
    Migrated { from: u32, backup: PathBuf },
}

/// Moves `objectives.json` to schema 3, at boot, before the recovery reads
/// it: from 2 (sprint S06), or from 1 in the same step, since every v1
/// record is a valid v2 one (ADR 0020). The attempts of each Task leave it
/// and become Executions of its Objective (see [`executions_out_of_tasks`]);
/// nothing else changes, so no attempt, field or state is lost. The result
/// must read as Objectives, with at most one running Execution per Task,
/// before anything is written: otherwise the file is not touched and the
/// error is returned. The file is then copied, byte for byte, to the backup
/// of its version (a copy that already exists is kept) and written again
/// atomically as v3. Idempotent.
pub fn migrate_objectives(
    storage: &FileStorage,
    filesystem: &dyn FilesystemPort,
    correlation_id: &CorrelationId,
) -> Result<ObjectivesMigration, CortexError> {
    let path = storage.record_path(OBJECTIVES_RECORD);
    let Some(original) = filesystem.read_file(&path, correlation_id)? else {
        return Ok(ObjectivesMigration::NotNeeded);
    };
    for (from, backup) in [
        (OBJECTIVES_V1, OBJECTIVES_V1_BACKUP),
        (OBJECTIVES_V2, OBJECTIVES_V2_BACKUP),
    ] {
        let mut fields = match storage.read_record(OBJECTIVES_RECORD, from, correlation_id) {
            Ok(Some(fields)) => fields,
            Ok(None) => return Ok(ObjectivesMigration::NotNeeded),
            Err(error) if error.code() == UNSUPPORTED_SCHEMA_VERSION => continue,
            Err(error) => return Err(error),
        };
        let not_migrated = |problem: String| {
            CortexError::new(
                CORRUPT_RECORD,
                ErrorCategory::Integration,
                format!(
                    "Record \"{OBJECTIVES_RECORD}\" (schema_version {from}) is not valid and was not migrated: {problem}"
                ),
                correlation_id,
            )
            .with_remediation("Fix the record by hand or restore it from a backup.")
        };
        executions_out_of_tasks(&mut fields).map_err(not_migrated)?;
        let readable: BTreeMap<String, Vec<Objective>> =
            serde_path_to_error::deserialize(fields.clone())
                .map_err(|error| not_migrated(format!("{}: {}", error.path(), error.inner())))?;
        for objective in readable.values().flatten() {
            if let Some(task) = objective.tasks().iter().find(|task| {
                objective
                    .executions_of(task.task_id())
                    .iter()
                    .filter(|execution| execution.is_running())
                    .count()
                    > 1
            }) {
                return Err(not_migrated(format!(
                    "task {} has more than one running attempt",
                    task.task_id()
                )));
            }
        }
        let backup = path.with_file_name(backup);
        if filesystem.read_file(&backup, correlation_id)?.is_none() {
            filesystem.write_file_atomic(&backup, &original, correlation_id)?;
        }
        storage.write_record(
            OBJECTIVES_RECORD,
            OBJECTIVES_SCHEMA_VERSION,
            &fields,
            correlation_id,
        )?;
        return Ok(ObjectivesMigration::Migrated { from, backup });
    }
    Ok(ObjectivesMigration::NotNeeded)
}

/// Schema 1 or 2 → 3, on the record as JSON: the `attempts` of each Task
/// leave it and become the Objective's `executions`, in the order of its
/// Tasks, then of their attempts. Each gains its `task_id`, its
/// `objective_id`, its `parent_execution_id` (the attempt of the Task before
/// it) and its `state` in place of its `outcome` (`RUNNING` without one); a
/// `COMPLETED` one that the Task's result names gains that result. Every
/// other field, known or not, is kept as it was. `Err` names what is
/// missing.
fn executions_out_of_tasks(fields: &mut Value) -> Result<(), String> {
    let objectives = fields
        .get_mut(OBJECTIVES_RECORD)
        .and_then(Value::as_array_mut)
        .ok_or("the collection is missing")?;
    for (o, objective) in objectives.iter_mut().enumerate() {
        let objective = objective
            .as_object_mut()
            .ok_or_else(|| format!("objectives[{o}] is not an object"))?;
        if objective.contains_key("executions") {
            return Err(format!("objectives[{o}] already has executions"));
        }
        let objective_id = objective
            .get("objective_id")
            .cloned()
            .ok_or_else(|| format!("objectives[{o}].objective_id is missing"))?;
        let mut executions = Vec::new();
        let tasks = objective
            .get_mut("tasks")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| format!("objectives[{o}].tasks is missing"))?;
        for (t, task) in tasks.iter_mut().enumerate() {
            let at = format!("objectives[{o}].tasks[{t}]");
            let task = task
                .as_object_mut()
                .ok_or_else(|| format!("{at} is not an object"))?;
            let task_id = task
                .get("task_id")
                .cloned()
                .ok_or_else(|| format!("{at}.task_id is missing"))?;
            let Some(Value::Array(attempts)) = task.remove("attempts") else {
                return Err(format!("{at}.attempts is missing"));
            };
            let result = task.get("result").filter(|result| result.is_object());
            let mut parent = Value::Null;
            for (a, attempt) in attempts.into_iter().enumerate() {
                let Value::Object(mut execution) = attempt else {
                    return Err(format!("{at}.attempts[{a}] is not an object"));
                };
                let state = match execution.remove("outcome") {
                    None | Some(Value::Null) => Value::from("RUNNING"),
                    Some(outcome) => outcome,
                };
                let id = execution.get("execution_id").cloned().unwrap_or_default();
                if let Some(result) =
                    result.filter(|result| state == "COMPLETED" && result["execution_id"] == id)
                {
                    execution.entry("result").or_insert_with(
                        || json!({"text": result["text"], "truncated": result["truncated"]}),
                    );
                }
                execution.insert("task_id".to_owned(), task_id.clone());
                execution.insert("objective_id".to_owned(), objective_id.clone());
                execution.insert(
                    "parent_execution_id".to_owned(),
                    std::mem::replace(&mut parent, id),
                );
                execution.insert("state".to_owned(), state);
                executions.push(Value::Object(execution));
            }
        }
        objective.insert("executions".to_owned(), Value::Array(executions));
    }
    Ok(())
}

/// The conversations with the orchestrator, stored as the `conversations`
/// record in creation order: the last one is the current chat.
pub struct FileConversationRepository {
    conversations: Collection<Conversation>,
}

impl FileConversationRepository {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self {
            conversations: Collection::new(storage, CONVERSATIONS_RECORD, |conversation| {
                conversation.conversation_id().as_str()
            }),
        }
    }
}

impl ConversationRepository for FileConversationRepository {
    fn insert(
        &self,
        conversation: &Conversation,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.conversations.modify(correlation_id, |conversations| {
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
        })
    }

    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Conversation>, CortexError> {
        self.conversations.load(correlation_id)
    }
}

/// Objectives, each with its Tasks and their Executions, stored as the
/// `objectives` record (ADR 0011), `schema_version` 3 since sprint S06.
pub struct FileObjectiveRepository {
    objectives: Collection<Objective>,
}

impl FileObjectiveRepository {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self {
            objectives: Collection::with_version(
                storage,
                OBJECTIVES_RECORD,
                |objective| objective.objective_id().as_str(),
                OBJECTIVES_SCHEMA_VERSION,
            ),
        }
    }
}

impl ObjectiveRepository for FileObjectiveRepository {
    fn insert(
        &self,
        objective: &Objective,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.objectives.modify(correlation_id, |objectives| {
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
        })
    }

    fn update(
        &self,
        objective: &Objective,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.objectives.modify(correlation_id, |objectives| {
            let stored = objectives
                .iter_mut()
                .find(|stored| stored.objective_id() == objective.objective_id())
                .ok_or_else(|| {
                    Objective::not_found_error(objective.objective_id(), correlation_id)
                })?;
            *stored = objective.clone();
            Ok(())
        })
    }

    fn get(
        &self,
        objective_id: &ObjectiveId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Objective>, CortexError> {
        Ok(self
            .objectives
            .load(correlation_id)?
            .into_iter()
            .find(|stored| stored.objective_id() == objective_id))
    }

    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<Objective>, CortexError> {
        self.objectives.load(correlation_id)
    }
}

/// The user's decisions about skills, one per skill, stored as the `skills`
/// record (ADR 0014).
pub struct FileSkillApprovals {
    approvals: Collection<SkillApproval>,
}

impl FileSkillApprovals {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self {
            approvals: Collection::new(storage, SKILLS_RECORD, |approval| {
                approval.skill_id.as_str()
            }),
        }
    }
}

impl SkillApprovalRepository for FileSkillApprovals {
    fn list(&self, correlation_id: &CorrelationId) -> Result<Vec<SkillApproval>, CortexError> {
        self.approvals.load(correlation_id)
    }

    fn save(
        &self,
        approval: &SkillApproval,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.approvals.modify(correlation_id, |approvals| {
            match approvals
                .iter_mut()
                .find(|stored| stored.skill_id == approval.skill_id)
            {
                Some(stored) => *stored = approval.clone(),
                None => approvals.push(approval.clone()),
            }
            Ok(())
        })
    }
}

/// What Cortex keeps for each Project besides the Project: the user's
/// decisions about its instruction files, one entry per Project, stored as the
/// `project_context` record (ADR 0039). An entry holds one Project's decisions
/// only, so no Project reads another's. The text a user approved is kept as a
/// copy under `snapshots` (`<snapshots>/<project id>/<fingerprint>.md`), the
/// file an Agent is handed to read.
pub struct FileProjectContext {
    contexts: Collection<ProjectContext>,
    snapshots: PathBuf,
}

impl FileProjectContext {
    pub fn new(storage: Arc<dyn StoragePort>, snapshots: PathBuf) -> Self {
        Self {
            contexts: Collection::new(storage, PROJECT_CONTEXT_RECORD, |context| {
                context.project_id.as_str()
            }),
            snapshots,
        }
    }

    /// The folder of a Project's copies. A name that could climb out of the
    /// snapshots folder (an id is Cortex's own, but a record can be edited)
    /// is written with `_` for every character that is not a letter, digit,
    /// `-` or `_`.
    fn snapshot_dir(&self, project_id: &ProjectId) -> PathBuf {
        let name: String = project_id
            .as_str()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.snapshots.join(name)
    }
}

impl ProjectContextRepository for FileProjectContext {
    fn snapshot_path(&self, project_id: &ProjectId, fingerprint: &str) -> PathBuf {
        // A fingerprint is a SHA-256 in hex; anything else names no copy.
        let name = if !fingerprint.is_empty() && fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
        {
            fingerprint
        } else {
            "invalid"
        };
        self.snapshot_dir(project_id).join(format!("{name}.md"))
    }

    fn decisions(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<InstructionDecision>, CortexError> {
        Ok(self
            .contexts
            .load(correlation_id)?
            .into_iter()
            .find(|context| &context.project_id == project_id)
            .map(|context| context.decisions)
            .unwrap_or_default())
    }

    fn decide(
        &self,
        project_id: &ProjectId,
        decision: &InstructionDecision,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.contexts.modify(correlation_id, |contexts| {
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
        })
    }

    fn forget(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.contexts.modify(correlation_id, |contexts| {
            contexts.retain(|context| &context.project_id != project_id);
            Ok(())
        })?;
        // The copies go with the decisions. A folder that is already gone is
        // what was asked for.
        match std::fs::remove_dir_all(self.snapshot_dir(project_id)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(CortexError::new(
                "storage.write_failed",
                ErrorCategory::Integration,
                format!("The copies kept for project {project_id} could not be removed: {error}"),
                correlation_id,
            )
            .with_cause(error)),
        }
    }
}

/// The repository and branch each Project follows on GitHub, one entry per Project, stored as the `github_links`
/// record (ADR 0041). It holds names only, never a token.
pub struct FileGitHubLinks {
    links: Collection<StoredGitHubLink>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredGitHubLink {
    project_id: String,
    repository_id: u64,
    full_name: String,
    branch: String,
}

impl FileGitHubLinks {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self {
            links: Collection::new(storage, GITHUB_LINKS_RECORD, |link| {
                link.project_id.as_str()
            }),
        }
    }
}

impl GitHubLinkRepository for FileGitHubLinks {
    fn get(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<GitHubLink>, CortexError> {
        Ok(self
            .links
            .load(correlation_id)?
            .into_iter()
            .find(|link| link.project_id == project_id.as_str())
            .map(|link| GitHubLink {
                repository_id: link.repository_id,
                full_name: link.full_name,
                branch: link.branch,
            }))
    }

    fn set(
        &self,
        project_id: &ProjectId,
        link: &GitHubLink,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let stored = StoredGitHubLink {
            project_id: project_id.as_str().to_owned(),
            repository_id: link.repository_id,
            full_name: link.full_name.clone(),
            branch: link.branch.clone(),
        };
        self.links.modify(correlation_id, |links| {
            match links.iter_mut().find(|l| l.project_id == stored.project_id) {
                Some(existing) => *existing = stored,
                None => links.push(stored),
            }
            Ok(())
        })
    }

    fn remove(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.links.modify(correlation_id, |links| {
            links.retain(|link| link.project_id != project_id.as_str());
            Ok(())
        })
    }
}

/// The first-run runtime setup (ADR 0015), stored as the `setup` record
/// `{"finished_at": <unix ms>}`.
pub struct FileSetupRecord {
    storage: Arc<dyn StoragePort>,
    writer: Mutex<()>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupFields {
    finished_at: Timestamp,
}

impl FileSetupRecord {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self {
            storage,
            writer: Mutex::new(()),
        }
    }
}

impl SetupRecordRepository for FileSetupRecord {
    fn finished_at(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Timestamp>, CortexError> {
        let Some(fields) =
            self.storage
                .read_record(SETUP_RECORD, SCHEMA_VERSION, correlation_id)?
        else {
            return Ok(None);
        };
        let fields: SetupFields = serde_path_to_error::deserialize(fields).map_err(|error| {
            CortexError::new(
                CORRUPT_RECORD,
                ErrorCategory::Integration,
                format!(
                    "Record \"{SETUP_RECORD}\" is not valid: {}: {}",
                    error.path(),
                    error.inner()
                ),
                correlation_id,
            )
            .with_remediation("Delete setup.json to see the first-run setup again.")
        })?;
        Ok(Some(fields.finished_at))
    }

    fn finish(&self, at: Timestamp, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let _writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        // An unreadable record is replaced: it holds nothing but this flag.
        if let Ok(Some(_)) = self.finished_at(correlation_id) {
            return Ok(());
        }
        let fields = serde_json::to_value(SetupFields { finished_at: at }).map_err(|error| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{SETUP_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.storage
            .write_record(SETUP_RECORD, SCHEMA_VERSION, &fields, correlation_id)
    }
}

/// The settings the Core reads while it runs (S13.1, ADR 0030), stored as the
/// `settings` record `{"automatic_decisions": bool, "default_model": "..."}`
/// with `schema_version` 1. A field it does not know, a missing one or another
/// version is an unreadable record, never a silent default.
pub struct FileSettings {
    storage: Arc<dyn StoragePort>,
}

impl FileSettings {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self { storage }
    }
}

impl SettingsRepository for FileSettings {
    fn load(&self, correlation_id: &CorrelationId) -> Result<Option<CoreSettings>, CortexError> {
        let Some(fields) =
            self.storage
                .read_record(SETTINGS_RECORD, SETTINGS_SCHEMA_VERSION, correlation_id)?
        else {
            return Ok(None);
        };
        serde_path_to_error::deserialize(fields)
            .map(Some)
            .map_err(|error| {
                CortexError::new(
                    CORRUPT_RECORD,
                    ErrorCategory::Integration,
                    format!(
                        "Record \"{SETTINGS_RECORD}\" is not valid: {}: {}",
                        error.path(),
                        error.inner()
                    ),
                    correlation_id,
                )
                .with_remediation("Save the settings again in Settings, or delete settings.json.")
            })
    }

    fn save(
        &self,
        settings: &CoreSettings,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let fields = serde_json::to_value(settings).map_err(|error| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{SETTINGS_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.storage.write_record(
            SETTINGS_RECORD,
            SETTINGS_SCHEMA_VERSION,
            &fields,
            correlation_id,
        )
    }
}

/// The Message Bus's log (ADR 0025), stored as the `messages` record
/// `{"next_sequence": n, "messages": [...]}` with `schema_version` 1. Its
/// size is bounded by the bus: the pending messages of each inbox and the
/// newest finished ones.
pub struct FileMessageRepository {
    storage: Arc<dyn StoragePort>,
}

impl FileMessageRepository {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self { storage }
    }

    fn corrupt(problem: &str, correlation_id: &CorrelationId) -> CortexError {
        CortexError::new(
            CORRUPT_RECORD,
            ErrorCategory::Integration,
            format!("Record \"{MESSAGES_RECORD}\" is not valid: {problem}"),
            correlation_id,
        )
        .with_remediation(
            "Fix messages.json by hand or delete it: only messages between agents are lost.",
        )
    }
}

impl MessageRepository for FileMessageRepository {
    fn load(&self, correlation_id: &CorrelationId) -> Result<MessageLog, CortexError> {
        let Some(fields) =
            self.storage
                .read_record(MESSAGES_RECORD, SCHEMA_VERSION, correlation_id)?
        else {
            return Ok(MessageLog::default());
        };
        let log: MessageLog = serde_path_to_error::deserialize(fields).map_err(|error| {
            Self::corrupt(
                &format!("{}: {}", error.path(), error.inner()),
                correlation_id,
            )
            .with_cause(error)
        })?;
        log.check()
            .map_err(|problem| Self::corrupt(&problem, correlation_id))?;
        Ok(log)
    }

    fn save(&self, log: &MessageLog, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let fields = serde_json::to_value(log).map_err(|error| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{MESSAGES_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.storage
            .write_record(MESSAGES_RECORD, SCHEMA_VERSION, &fields, correlation_id)
    }
}

/// The plan proposals (ADR 0031), stored as the `proposals` record
/// `{"proposals": [...]}` with `schema_version` 1. Its size is bounded by the
/// log: the pending proposals and the newest decided ones.
pub struct FileProposalRepository {
    storage: Arc<dyn StoragePort>,
}

impl FileProposalRepository {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self { storage }
    }

    fn corrupt(problem: &str, correlation_id: &CorrelationId) -> CortexError {
        CortexError::new(
            CORRUPT_RECORD,
            ErrorCategory::Integration,
            format!("Record \"{PROPOSALS_RECORD}\" is not valid: {problem}"),
            correlation_id,
        )
        .with_remediation(
            "Fix proposals.json by hand or delete it: only the plan proposals are lost.",
        )
    }
}

impl ProposalRepository for FileProposalRepository {
    fn load(&self, correlation_id: &CorrelationId) -> Result<ProposalLog, CortexError> {
        let Some(fields) =
            self.storage
                .read_record(PROPOSALS_RECORD, SCHEMA_VERSION, correlation_id)?
        else {
            return Ok(ProposalLog::default());
        };
        let log: ProposalLog = serde_path_to_error::deserialize(fields).map_err(|error| {
            Self::corrupt(
                &format!("{}: {}", error.path(), error.inner()),
                correlation_id,
            )
            .with_cause(error)
        })?;
        log.check()
            .map_err(|problem| Self::corrupt(&problem, correlation_id))?;
        Ok(log)
    }

    fn save(&self, log: &ProposalLog, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let fields = serde_json::to_value(log).map_err(|error| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{PROPOSALS_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.storage
            .write_record(PROPOSALS_RECORD, SCHEMA_VERSION, &fields, correlation_id)
    }
}

/// The collaboration (WIT-22, ADR 0037), stored as the `collaboration` record
/// `{"enabled": [project ids], "delegations": [...]}` with `schema_version` 1.
/// Its size is bounded by the log: the open delegations and the newest ones
/// whose outcome was delivered.
pub struct FileCollaborationRepository {
    storage: Arc<dyn StoragePort>,
}

impl FileCollaborationRepository {
    pub fn new(storage: Arc<dyn StoragePort>) -> Self {
        Self { storage }
    }

    fn corrupt(problem: &str, correlation_id: &CorrelationId) -> CortexError {
        CortexError::new(
            CORRUPT_RECORD,
            ErrorCategory::Integration,
            format!("Record \"{COLLABORATION_RECORD}\" is not valid: {problem}"),
            correlation_id,
        )
        .with_remediation(
            "Fix collaboration.json by hand or delete it: collaboration turns off for every project and the delegations are forgotten.",
        )
    }
}

impl CollaborationRepository for FileCollaborationRepository {
    fn load(&self, correlation_id: &CorrelationId) -> Result<CollaborationLog, CortexError> {
        let Some(fields) =
            self.storage
                .read_record(COLLABORATION_RECORD, SCHEMA_VERSION, correlation_id)?
        else {
            return Ok(CollaborationLog::default());
        };
        let log: CollaborationLog = serde_path_to_error::deserialize(fields).map_err(|error| {
            Self::corrupt(
                &format!("{}: {}", error.path(), error.inner()),
                correlation_id,
            )
            .with_cause(error)
        })?;
        log.check()
            .map_err(|problem| Self::corrupt(&problem, correlation_id))?;
        Ok(log)
    }

    fn save(
        &self,
        log: &CollaborationLog,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let fields = serde_json::to_value(log).map_err(|error| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{COLLABORATION_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.storage.write_record(
            COLLABORATION_RECORD,
            SCHEMA_VERSION,
            &fields,
            correlation_id,
        )
    }
}

/// Every item of one kind (an aggregate, or the record of a launched
/// process), in creation order, as the single record
/// `{"<key>": [...]}`. A write reads the whole collection, changes it and
/// replaces the record atomically, one writer at a time so none is lost.
/// Readers take no lock: they see the record before or after a write. Ids
/// are unique: a record that repeats one (edited by hand) is corrupt.
pub(crate) struct Collection<T> {
    storage: Arc<dyn StoragePort>,
    key: &'static str,
    id_of: fn(&T) -> &str,
    /// The `schema_version` it reads and writes; only that one.
    version: u32,
    writer: Mutex<()>,
    items: PhantomData<fn() -> T>,
}

impl<T: Serialize + DeserializeOwned> Collection<T> {
    pub(crate) fn new(
        storage: Arc<dyn StoragePort>,
        key: &'static str,
        id_of: fn(&T) -> &str,
    ) -> Self {
        Self::with_version(storage, key, id_of, SCHEMA_VERSION)
    }

    pub(crate) fn with_version(
        storage: Arc<dyn StoragePort>,
        key: &'static str,
        id_of: fn(&T) -> &str,
        version: u32,
    ) -> Self {
        Self {
            storage,
            key,
            id_of,
            version,
            writer: Mutex::new(()),
            items: PhantomData,
        }
    }

    pub(crate) fn load(&self, correlation_id: &CorrelationId) -> Result<Vec<T>, CortexError> {
        let Some(fields) = self
            .storage
            .read_record(self.key, self.version, correlation_id)?
        else {
            return Ok(Vec::new());
        };
        let mut collections: BTreeMap<String, Vec<T>> = serde_path_to_error::deserialize(fields)
            .map_err(|error| {
                self.corrupt(
                    &format!("{}: {}", error.path(), error.inner()),
                    correlation_id,
                )
                .with_cause(error)
            })?;
        let items = collections
            .remove(self.key)
            .ok_or_else(|| self.corrupt("the collection is missing", correlation_id))?;
        let mut ids = HashSet::new();
        if let Some(repeated) = items.iter().map(self.id_of).find(|id| !ids.insert(*id)) {
            return Err(self.corrupt(
                &format!("id \"{repeated}\" appears more than once"),
                correlation_id,
            ));
        }
        Ok(items)
    }

    /// Applies `change` to the stored collection and writes it back, unless
    /// `change` fails.
    pub(crate) fn modify(
        &self,
        correlation_id: &CorrelationId,
        change: impl FnOnce(&mut Vec<T>) -> Result<(), CortexError>,
    ) -> Result<(), CortexError> {
        let _writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let mut items = self.load(correlation_id)?;
        change(&mut items)?;
        let fields =
            serde_json::to_value(BTreeMap::from([(self.key, &items)])).map_err(|error| {
                CortexError::new(
                    "storage.serialize_failed",
                    ErrorCategory::Internal,
                    format!("Record \"{}\" could not be serialized", self.key),
                    correlation_id,
                )
                .with_cause(error)
            })?;
        self.storage
            .write_record(self.key, self.version, &fields, correlation_id)
    }

    fn corrupt(&self, problem: &str, correlation_id: &CorrelationId) -> CortexError {
        CortexError::new(
            CORRUPT_RECORD,
            ErrorCategory::Integration,
            format!("Record \"{}\" is not valid: {problem}", self.key),
            correlation_id,
        )
        .with_remediation("Fix the record by hand or restore it from a backup.")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::error::Error as _;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    use cortex_domain::agent::{AgentConfig, AgentDraft, InteractionMode};
    use cortex_domain::ids::RuntimeId;
    use cortex_domain::name::DisplayName;
    use cortex_domain::testing::SequentialIds;
    use cortex_domain::time::Timestamp;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;
    use crate::filesystem::LocalFilesystem;
    use crate::storage::{FileStorage, UNSUPPORTED_SCHEMA_VERSION};

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn data_dir() -> TempDir {
        tempfile::Builder::new()
            .prefix("cortex data ")
            .tempdir()
            .unwrap()
    }

    fn repositories(dir: &Path) -> (FileProjectRepository, FileAgentRepository) {
        let storage: Arc<dyn StoragePort> = Arc::new(FileStorage::new(
            dir.to_path_buf(),
            Arc::new(LocalFilesystem),
        ));
        (
            FileProjectRepository::new(storage.clone()),
            FileAgentRepository::new(storage),
        )
    }

    fn name(raw: &str) -> DisplayName {
        DisplayName::parse(raw, "name", &cid()).unwrap()
    }

    fn project(id: &str, project_name: &str) -> Project {
        Project::new(
            ProjectId::from_string(id),
            name(project_name),
            PathBuf::from(r"C:\Users\Ana Maria\My Projects\app"),
            Timestamp::from_unix_millis(1_000),
        )
    }

    fn agent_at(id: &str, display_name: &str, created_at: i64) -> Agent {
        Agent::create(
            AgentId::from_string(id),
            AgentDraft {
                display_name: name(display_name),
                project_id: ProjectId::from_string("project-1"),
                runtime_id: RuntimeId::parse("test-runtime", &cid()).unwrap(),
                config: AgentConfig::parse(
                    BTreeMap::from([("model".to_owned(), "fast".to_owned())]),
                    &cid(),
                )
                .unwrap(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            },
            Timestamp::from_unix_millis(created_at),
        )
    }

    fn agent(id: &str, display_name: &str) -> Agent {
        agent_at(id, display_name, 1_000)
    }

    fn ids(agents: &[Agent]) -> Vec<&str> {
        agents
            .iter()
            .map(|agent| agent.agent_id().as_str())
            .collect()
    }

    fn write_record_file(dir: &Path, key: &str, contents: &str) -> PathBuf {
        let path = dir.join(format!("{key}.json"));
        fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn nothing_is_stored_until_the_first_insert() {
        let dir = data_dir();
        let (projects, agents) = repositories(dir.path());

        assert!(projects.list(&cid()).unwrap().is_empty());
        assert!(agents.list(&cid()).unwrap().is_empty());
        assert_eq!(
            agents.get(&AgentId::from_string("a-1"), &cid()).unwrap(),
            None
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn conversations_survive_a_restart_oldest_first_and_an_id_is_stored_once() {
        let dir = data_dir();
        let storage: Arc<dyn StoragePort> = Arc::new(FileStorage::new(
            dir.path().to_path_buf(),
            Arc::new(LocalFilesystem),
        ));
        let conversation = |id: &str, at: i64| {
            Conversation::new(
                cortex_domain::ids::ConversationId::from_string(id),
                Timestamp::from_unix_millis(at),
            )
        };
        let repository = FileConversationRepository::new(storage.clone());
        repository
            .insert(&conversation("conversation-1", 1_000), &cid())
            .unwrap();
        repository
            .insert(&conversation("conversation-2", 2_000), &cid())
            .unwrap();
        let repeated = repository
            .insert(&conversation("conversation-1", 3_000), &cid())
            .unwrap_err();
        assert_eq!(repeated.code(), "conversation.duplicate_id");

        let listed = FileConversationRepository::new(storage)
            .list(&cid())
            .unwrap();
        let ids: Vec<&str> = listed
            .iter()
            .map(|stored| stored.conversation_id().as_str())
            .collect();
        assert_eq!(ids, ["conversation-1", "conversation-2"]);
        let stored: Value = serde_json::from_str(
            &fs::read_to_string(dir.path().join("conversations.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(stored["schema_version"], 1);
    }

    #[test]
    fn projects_and_agents_survive_rebuilding_the_repositories_on_the_same_directory() {
        let dir = data_dir();
        let (projects, agents) = repositories(dir.path());
        let first = project("p-1", "Meu Projeto");
        let second = project("p-2", "Outro");
        projects.insert(&first, &cid()).unwrap();
        projects.insert(&second, &cid()).unwrap();
        let one = agent("a-1", "Reviewer");
        let two = agent("a-2", "Builder");
        agents.insert(&one, &cid()).unwrap();
        agents.insert(&two, &cid()).unwrap();
        drop((projects, agents));

        let (projects, agents) = repositories(dir.path());

        assert_eq!(projects.list(&cid()).unwrap(), [first.clone(), second]);
        assert_eq!(
            projects.get(first.project_id(), &cid()).unwrap(),
            Some(first)
        );
        assert_eq!(agents.list(&cid()).unwrap(), [one.clone(), two]);
        assert_eq!(agents.get(one.agent_id(), &cid()).unwrap(), Some(one));
        assert_eq!(
            projects
                .get(&ProjectId::from_string("unknown"), &cid())
                .unwrap(),
            None
        );
    }

    #[test]
    fn a_duplicate_id_is_rejected_and_keeps_the_stored_entry() {
        let dir = data_dir();
        let (projects, agents) = repositories(dir.path());
        projects
            .insert(&project("p-1", "Original"), &cid())
            .unwrap();
        agents.insert(&agent("a-1", "Original"), &cid()).unwrap();

        let project_error = projects
            .insert(&project("p-1", "Impostor"), &cid())
            .unwrap_err();
        let agent_error = agents
            .insert(&agent("a-1", "Impostor"), &cid())
            .unwrap_err();

        assert_eq!(project_error.code(), "project.duplicate_id");
        assert_eq!(project_error.category(), ErrorCategory::Internal);
        assert_eq!(agent_error.code(), "agent.duplicate_id");
        assert_eq!(agent_error.category(), ErrorCategory::Internal);
        assert_eq!(projects.list(&cid()).unwrap(), [project("p-1", "Original")]);
        assert_eq!(agents.list(&cid()).unwrap(), [agent("a-1", "Original")]);
    }

    #[test]
    fn update_replaces_in_place_and_remove_keeps_the_order_of_the_rest() {
        let dir = data_dir();
        let (_, agents) = repositories(dir.path());
        for id in ["a-1", "a-2", "a-3"] {
            agents.insert(&agent(id, id), &cid()).unwrap();
        }
        let renamed = agent_at("a-1", "Renamed", 2_000);

        agents.update(&renamed, &cid()).unwrap();

        let stored = agents.list(&cid()).unwrap();
        assert_eq!(ids(&stored), ["a-1", "a-2", "a-3"]);
        assert_eq!(stored[0], renamed);

        agents.remove(&AgentId::from_string("a-2"), &cid()).unwrap();

        let stored = agents.list(&cid()).unwrap();
        assert_eq!(ids(&stored), ["a-1", "a-3"]);
        assert_eq!(
            agents.get(&AgentId::from_string("a-2"), &cid()).unwrap(),
            None
        );
    }

    #[test]
    fn updating_or_removing_a_missing_agent_is_agent_not_found_and_changes_nothing() {
        let dir = data_dir();
        let (_, agents) = repositories(dir.path());
        agents.insert(&agent("a-1", "Kept"), &cid()).unwrap();
        let missing = AgentId::from_string("missing");

        let errors = [
            agents
                .update(&agent("missing", "Ghost"), &cid())
                .unwrap_err(),
            agents.remove(&missing, &cid()).unwrap_err(),
        ];

        for error in errors {
            assert_eq!(error.code(), "agent.not_found");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.message().contains("missing"));
            assert_eq!(
                error.remediation(),
                Some("Refresh the agent list; the agent may have been removed.")
            );
        }
        assert_eq!(agents.list(&cid()).unwrap(), [agent("a-1", "Kept")]);
    }

    #[test]
    fn records_are_stored_as_a_versioned_collection_per_aggregate() {
        let dir = data_dir();
        let (projects, agents) = repositories(dir.path());
        projects.insert(&project("p-1", "Proj"), &cid()).unwrap();
        agents.insert(&agent("a-1", "Agent"), &cid()).unwrap();

        let read = |key: &str| -> Value {
            serde_json::from_slice(&fs::read(dir.path().join(format!("{key}.json"))).unwrap())
                .unwrap()
        };

        let stored_projects = read("projects");
        assert_eq!(stored_projects["schema_version"], 1);
        assert_eq!(stored_projects["projects"][0]["project_id"], "p-1");
        let stored_agents = read("agents");
        assert_eq!(stored_agents["schema_version"], 1);
        assert_eq!(stored_agents["agents"][0]["agent_id"], "a-1");
        assert_eq!(stored_agents["agents"][0]["state"], "CREATED");
    }

    #[test]
    fn an_unknown_state_is_a_corrupt_record_naming_the_key_and_the_path() {
        let dir = data_dir();
        let (_, agents) = repositories(dir.path());
        let mut record = json!({
            "schema_version": 1,
            "agents": [serde_json::to_value(agent("a-1", "Idle")).unwrap()],
        });
        record["agents"][0]["state"] = json!("IDLE");
        let contents = serde_json::to_string(&record).unwrap();
        let path = write_record_file(dir.path(), "agents", &contents);

        let list_error = agents.list(&cid()).unwrap_err();
        let insert_error = agents.insert(&agent("a-2", "Other"), &cid()).unwrap_err();

        for error in [list_error, insert_error] {
            assert_eq!(error.code(), CORRUPT_RECORD);
            assert_eq!(error.category(), ErrorCategory::Integration);
            assert!(error.message().contains("\"agents\""), "{error}");
            assert!(error.message().contains("agents[0].state"), "{error}");
            assert!(error.message().contains("IDLE"), "{error}");
            assert!(error.remediation().is_some());
            assert!(error.source().is_some());
        }
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            contents,
            "a corrupt record is never overwritten"
        );
    }

    #[test]
    fn an_invalid_project_entry_is_a_corrupt_record_naming_the_key_and_the_path() {
        let dir = data_dir();
        let (projects, _) = repositories(dir.path());
        write_record_file(
            dir.path(),
            "projects",
            r#"{"schema_version": 1, "projects": [{"project_id": "p-1", "name": " ", "root_path": "x", "created_at": 1}]}"#,
        );

        let error = projects.list(&cid()).unwrap_err();

        assert_eq!(error.code(), CORRUPT_RECORD);
        assert!(error.message().contains("projects[0].name"), "{error}");
        assert!(error.source().is_some());
    }

    #[test]
    fn a_record_that_is_not_json_or_lacks_the_collection_is_corrupt() {
        let dir = data_dir();
        let (_, agents) = repositories(dir.path());
        let path = write_record_file(dir.path(), "agents", r#"{"schema_version": 1, "agents": ["#);

        let truncated = agents.list(&cid()).unwrap_err();
        fs::write(&path, r#"{"schema_version": 1}"#).unwrap();
        let missing = agents.list(&cid()).unwrap_err();

        assert_eq!(truncated.code(), CORRUPT_RECORD);
        assert!(truncated.remediation().is_some());
        assert_eq!(missing.code(), CORRUPT_RECORD);
        assert!(missing.message().contains("\"agents\""), "{missing}");
    }

    /// Otherwise removing the id would drop one copy and report success while
    /// the Agent is still listed.
    #[test]
    fn a_record_that_repeats_an_id_is_corrupt_and_never_overwritten() {
        let dir = data_dir();
        let (_, agents) = repositories(dir.path());
        let copy = serde_json::to_value(agent("a-1", "Copy")).unwrap();
        let contents =
            serde_json::to_string(&json!({"schema_version": 1, "agents": [copy, copy]})).unwrap();
        let path = write_record_file(dir.path(), "agents", &contents);

        let list_error = agents.list(&cid()).unwrap_err();
        let remove_error = agents
            .remove(&AgentId::from_string("a-1"), &cid())
            .unwrap_err();

        for error in [list_error, remove_error] {
            assert_eq!(error.code(), CORRUPT_RECORD);
            assert!(error.message().contains("\"a-1\""), "{error}");
            assert!(error.remediation().is_some());
        }
        assert_eq!(fs::read_to_string(path).unwrap(), contents);
    }

    #[test]
    fn a_record_with_another_schema_version_is_refused() {
        let dir = data_dir();
        let (projects, agents) = repositories(dir.path());
        write_record_file(
            dir.path(),
            "agents",
            r#"{"schema_version": 2, "agents": []}"#,
        );
        write_record_file(dir.path(), "projects", r#"{"projects": []}"#);

        let agents_error = agents.list(&cid()).unwrap_err();
        let projects_error = projects.list(&cid()).unwrap_err();

        assert_eq!(agents_error.code(), UNSUPPORTED_SCHEMA_VERSION);
        assert_eq!(projects_error.code(), UNSUPPORTED_SCHEMA_VERSION);
        assert!(agents_error.message().contains("schema_version 2"));
    }

    #[test]
    fn concurrent_inserts_lose_nothing_while_readers_always_see_a_valid_collection() {
        const WRITERS: usize = 6;
        const PER_WRITER: usize = 6;
        let dir = data_dir();
        let (_, agents) = repositories(dir.path());
        let writing = AtomicBool::new(true);

        thread::scope(|scope| {
            let reader = scope.spawn(|| {
                loop {
                    agents
                        .list(&cid())
                        .expect("a reader never sees a partial write");
                    if !writing.load(Ordering::SeqCst) {
                        break;
                    }
                }
            });
            let writers: Vec<_> = (0..WRITERS)
                .map(|writer| {
                    let agents = &agents;
                    scope.spawn(move || {
                        for index in 0..PER_WRITER {
                            let id = format!("a-{writer}-{index}");
                            agents.insert(&agent(&id, &id), &cid()).unwrap();
                        }
                    })
                })
                .collect();
            for writer in writers {
                writer.join().unwrap();
            }
            writing.store(false, Ordering::SeqCst);
            reader.join().unwrap();
        });

        let stored = agents.list(&cid()).unwrap();
        let mut stored_ids = ids(&stored);
        stored_ids.sort_unstable();
        stored_ids.dedup();
        assert_eq!(stored_ids.len(), WRITERS * PER_WRITER);
    }

    /// What S8 stored (no `retry_on`, no `origin`) loads as S8 meant it:
    /// every class retried, and a Task of the user (TODO S11).
    #[test]
    fn objectives_stored_before_hooks_and_behaviors_still_load() {
        use cortex_domain::orchestrator::Orchestrator;
        use cortex_domain::task::{ObjectiveDraft, RetryOn, RetryPolicy, TaskDraft};
        use cortex_domain::testing::{FakeClock, RecordingEventBus};

        let dir = data_dir();
        let storage: Arc<dyn StoragePort> = Arc::new(FileStorage::new(
            dir.path().to_path_buf(),
            Arc::new(LocalFilesystem),
        ));
        let orchestrator = Orchestrator::new(
            Arc::new(FileObjectiveRepository::new(storage.clone())),
            Arc::new(RecordingEventBus::new()),
            Arc::new(FakeClock::new(1_000)),
            Arc::new(SequentialIds::new("id")),
        );
        orchestrator
            .create(
                ObjectiveDraft {
                    project_id: ProjectId::from_string("project-1"),
                    title: "Old".to_owned(),
                    tasks: vec![TaskDraft {
                        key: "a".to_owned(),
                        title: "Task a".to_owned(),
                        description: String::new(),
                        task_type: Default::default(),
                        priority: Default::default(),
                        depends_on: Vec::new(),
                        assigned_agent_id: None,
                        requirements: Vec::new(),
                        outputs: Vec::new(),
                        paths: Vec::new(),
                        timeout_secs: None,
                        model: None,
                        retry_policy: RetryPolicy::default(),
                    }],
                    origin: None,
                },
                &cortex_domain::ids::ConversationId::from_string("conversation-1"),
                &cid(),
            )
            .unwrap();
        let path = dir.path().join("objectives.json");
        let mut stored: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut found = 0;
        for objective in stored["objectives"].as_array_mut().unwrap() {
            for task in objective["tasks"].as_array_mut().unwrap() {
                let policy = task["retry_policy"].as_object_mut().unwrap();
                assert!(policy.remove("retry_on").is_some());
                assert!(
                    task.get("origin").is_none(),
                    "a user's Task stores no origin"
                );
                found += 1;
            }
        }
        assert_eq!(found, 1);
        std::fs::write(&path, serde_json::to_string(&stored).unwrap()).unwrap();

        let reloaded = FileObjectiveRepository::new(storage).list(&cid()).unwrap();

        let task = &reloaded[0].tasks()[0];
        assert_eq!(task.retry_policy().retry_on, RetryOn::default());
        assert_eq!(task.origin(), None);
    }

    #[test]
    fn objectives_with_their_tasks_and_attempts_survive_rebuilding_the_repository() {
        use cortex_domain::ids::{ExecutionId, ProcessId, SessionId};
        use cortex_domain::orchestrator::Orchestrator;
        use cortex_domain::task::{
            AttemptStart, ObjectiveDraft, ResultText, RetryPolicy, TaskDraft, TaskPriority,
            TaskState, TaskType,
        };
        use cortex_domain::testing::{FakeClock, RecordingEventBus};
        use cortex_domain::verification::{SpecSnapshot, VerificationOutcome, VerificationStatus};

        let dir = data_dir();
        let storage: Arc<dyn StoragePort> = Arc::new(FileStorage::new(
            dir.path().to_path_buf(),
            Arc::new(LocalFilesystem),
        ));
        let orchestrator = Orchestrator::new(
            Arc::new(FileObjectiveRepository::new(storage.clone())),
            Arc::new(RecordingEventBus::new()),
            Arc::new(FakeClock::new(1_000)),
            Arc::new(SequentialIds::new("id")),
        );
        let draft = |key: &str, depends_on: &[&str]| TaskDraft {
            key: key.to_owned(),
            title: format!("Task {key}"),
            description: "Line one
line two"
                .to_owned(),
            task_type: TaskType::Review,
            priority: TaskPriority::High,
            depends_on: depends_on.iter().map(|d| (*d).to_owned()).collect(),
            assigned_agent_id: Some(AgentId::from_string("agent-1")),
            requirements: vec!["interrupt".to_owned()],
            outputs: Vec::new(),
            paths: Vec::new(),
            timeout_secs: Some(900),
            model: None,
            retry_policy: RetryPolicy::default(),
        };
        let created = orchestrator
            .create(
                ObjectiveDraft {
                    project_id: ProjectId::from_string("project-1"),
                    title: "Persisted".to_owned(),
                    tasks: vec![draft("a", &[]), draft("b", &["a"])],
                    origin: None,
                },
                &cortex_domain::ids::ConversationId::from_string("conversation-1"),
                &cid(),
            )
            .unwrap();
        let a = created.tasks()[0].task_id().clone();
        let execution = ExecutionId::from_string("exec-1");
        orchestrator
            .start_attempt(
                &a,
                AttemptStart {
                    execution_id: execution.clone(),
                    agent_id: AgentId::from_string("agent-1"),
                    runtime_id: RuntimeId::parse("claude-code", &cid()).unwrap(),
                    session_id: SessionId::from_string("session-1"),
                    process_refs: vec![ProcessId::from_string("process-1")],
                    routing: Some(
                        serde_json::from_value(serde_json::json!({
                            "decision_id": "decision-1",
                            "task_id": a.as_str(),
                            "decided_at": 1_000,
                            "correlation_id": "corr-1",
                            "mode": "auto",
                            "considered": [{"agent_id": "agent-1", "runtime_id": "claude-code"}],
                            "excluded": [],
                            "selected": {"agent_id": "agent-1", "runtime_id": "claude-code"},
                            "fallbacks": [],
                            "reasons": ["mode auto"]
                        }))
                        .unwrap(),
                    ),
                },
                &cid(),
            )
            .unwrap()
            .unwrap();
        orchestrator
            .begin_verification(
                &execution,
                SpecSnapshot {
                    command: vec!["npm".to_owned(), "test".to_owned()],
                    expected_exit_code: 0,
                    timeout_secs: 60,
                    env_allow: Vec::new(),
                    fingerprint: "sha256:x".to_owned(),
                },
                ResultText {
                    text: Some("done".to_owned()),
                    truncated: false,
                },
                &cid(),
            )
            .unwrap();
        let finished = orchestrator
            .finish_verification(
                &execution,
                VerificationOutcome {
                    status: VerificationStatus::Passed,
                    exit_code: Some(0),
                    duration_ms: Some(10),
                    process_id: None,
                    stdout: None,
                    stderr: None,
                    cause: None,
                },
                &cid(),
            )
            .unwrap()
            .unwrap();

        let reloaded = FileObjectiveRepository::new(Arc::new(FileStorage::new(
            dir.path().to_path_buf(),
            Arc::new(LocalFilesystem),
        )))
        .list(&cid())
        .unwrap();

        assert_eq!(reloaded, std::slice::from_ref(&finished));
        let tasks = reloaded[0].tasks();
        assert_eq!(tasks[0].status(), TaskState::Completed);
        assert_eq!(tasks[1].status(), TaskState::Ready);
        let executions = reloaded[0].executions();
        assert_eq!(executions[0].process_refs().len(), 1);
        assert_eq!(
            executions[0]
                .routing()
                .map(|decision| decision.decision_id.as_str()),
            Some("decision-1"),
            "the Router's decision is kept with its attempt (TODO 12.5)"
        );
        let stored: Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join("objectives.json")).unwrap())
                .unwrap();
        assert_eq!(stored["schema_version"], OBJECTIVES_SCHEMA_VERSION);
        assert_eq!(stored["objectives"][0]["tasks"][0]["status"], "COMPLETED");
        let task = &stored["objectives"][0]["tasks"][0];
        assert_eq!(task["result"]["evidence"]["kind"], "verification");
        assert_eq!(
            task["timeout_secs"], 900,
            "the declared timeout is kept (S12)"
        );
        assert_eq!(tasks[0].timeout_secs(), Some(900));
        assert!(task.get("attempts").is_none(), "a Task keeps no attempts");
        let execution = &stored["objectives"][0]["executions"][0];
        assert_eq!(execution["task_id"], a.as_str());
        assert_eq!(execution["state"], "COMPLETED");
        assert_eq!(execution["result"]["text"], "done");
        assert_eq!(execution["verification"]["status"], "PASSED");
        assert_eq!(execution["routing"]["selected"]["agent_id"], "agent-1");
        assert_eq!(
            stored["objectives"][0]["executions"]
                .as_array()
                .map(Vec::len),
            Some(1),
            "a Task never routed has no Execution"
        );
    }

    #[test]
    fn a_pause_and_a_reassignment_survive_a_reload_and_an_objective_nobody_controlled_writes_neither()
     {
        use cortex_domain::flow::PausePolicy;
        use cortex_domain::ids::{ExecutionId, ProcessId, SessionId};
        use cortex_domain::orchestrator::Orchestrator;
        use cortex_domain::task::{
            AttemptStart, ObjectiveDraft, ObjectiveStatus, RetryPolicy, TaskDraft, TaskPriority,
            TaskState, TaskType,
        };
        use cortex_domain::testing::{FakeClock, RecordingEventBus};
        use cortex_domain::verification::Approver;

        let dir = data_dir();
        let boot = || {
            let storage: Arc<dyn StoragePort> = Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            ));
            Orchestrator::new(
                Arc::new(FileObjectiveRepository::new(storage)),
                Arc::new(RecordingEventBus::new()),
                Arc::new(FakeClock::new(1_000)),
                Arc::new(SequentialIds::new("id")),
            )
        };
        let draft = |key: &str| TaskDraft {
            key: key.to_owned(),
            title: format!("Task {key}"),
            description: String::new(),
            task_type: TaskType::default(),
            priority: TaskPriority::default(),
            depends_on: Vec::new(),
            assigned_agent_id: Some(AgentId::from_string("agent-1")),
            requirements: Vec::new(),
            outputs: Vec::new(),
            paths: Vec::new(),
            timeout_secs: None,
            model: None,
            retry_policy: RetryPolicy::default(),
        };
        let objective_of = |orchestrator: &Orchestrator, key: &str| {
            orchestrator
                .create(
                    ObjectiveDraft {
                        project_id: ProjectId::from_string("project-1"),
                        title: key.to_owned(),
                        tasks: vec![draft(key)],
                        origin: None,
                    },
                    &cortex_domain::ids::ConversationId::from_string("conversation-1"),
                    &cid(),
                )
                .unwrap()
        };
        let person = Approver {
            origin: "desktop".to_owned(),
            caller: "user".to_owned(),
        };
        let orchestrator = boot();
        let controlled = objective_of(&orchestrator, "controlled");
        let quiet = objective_of(&orchestrator, "quiet");
        let a = controlled.tasks()[0].task_id().clone();
        let execution = ExecutionId::from_string("exec-1");
        let start = |execution_id: &ExecutionId| AttemptStart {
            execution_id: execution_id.clone(),
            agent_id: AgentId::from_string("agent-1"),
            runtime_id: RuntimeId::parse("claude-code", &cid()).unwrap(),
            session_id: SessionId::from_string("session-1"),
            process_refs: vec![ProcessId::from_string("process-1")],
            routing: None,
        };
        orchestrator
            .start_attempt(&a, start(&execution), &cid())
            .unwrap()
            .unwrap();
        orchestrator
            .pause_objective(
                controlled.objective_id(),
                PausePolicy::Interrupt,
                Some("lunch".to_owned()),
                &person,
                &cid(),
            )
            .unwrap();
        let moved = orchestrator
            .reassign_task(
                &a,
                Some(AgentId::from_string("agent-2")),
                Some(&execution),
                Some("agent-1 is slow".to_owned()),
                &person,
                &cid(),
            )
            .unwrap();

        // A new Core on the same directory finds the decision as it was made.
        let rebooted = boot();
        let reloaded = rebooted.get(controlled.objective_id(), &cid()).unwrap();
        assert_eq!(reloaded, moved);
        let flow = reloaded.flow();
        assert!(flow.is_paused());
        assert_eq!(
            (flow.generation(), flow.policy()),
            (1, Some(PausePolicy::Interrupt))
        );
        assert_eq!(flow.reason(), Some("lunch"));
        assert_eq!(reloaded.status(), ObjectiveStatus::Paused);
        assert_eq!(reloaded.tasks()[0].status(), TaskState::Ready);
        assert_eq!(reloaded.tasks()[0].reassignments().len(), 1);

        // The boot recovery finds nothing to end, and the pause still holds.
        assert!(rebooted.reconcile_after_restart(&cid()).unwrap().is_empty());
        let refused = rebooted
            .start_attempt(&a, start(&ExecutionId::from_string("exec-2")), &cid())
            .unwrap();
        assert_eq!(refused, None);

        let stored: Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join("objectives.json")).unwrap())
                .unwrap();
        assert_eq!(
            stored["schema_version"], OBJECTIVES_SCHEMA_VERSION,
            "no new schema"
        );
        let (controlled_json, quiet_json) = (&stored["objectives"][0], &stored["objectives"][1]);
        assert_eq!(controlled_json["flow"]["state"], "PAUSED");
        assert_eq!(controlled_json["flow"]["policy"], "interrupt");
        assert_eq!(
            controlled_json["tasks"][0]["reassignments"][0]["to"],
            "agent-2"
        );
        assert!(
            quiet_json.get("flow").is_none(),
            "an objective nobody controlled keeps its record as it was"
        );
        assert!(quiet_json["tasks"][0].get("reassignments").is_none());
        assert_eq!(quiet.objective_id().as_str(), quiet_json["objective_id"]);
    }

    #[test]
    fn a_v1_objectives_file_is_migrated_once_with_a_backup_and_its_data_kept() {
        let dir = data_dir();
        let filesystem = LocalFilesystem;
        let storage = FileStorage::new(dir.path().to_path_buf(), Arc::new(LocalFilesystem));
        let path = dir.path().join("objectives.json");
        let v1 = serde_json::json!({
            "schema_version": 1,
            "objectives": [{
                "objective_id": "o-1",
                "project_id": "p-1",
                "title": "Old",
                "created_at": 1_000,
                "correlation_id": "c-1",
                "tasks": [{
                    "task_id": "t-1", "objective_id": "o-1", "project_id": "p-1",
                    "title": "Done long ago", "description": "", "type": "implementation",
                    "status": "COMPLETED", "priority": "normal", "dependencies": [],
                    "requirements": [], "owner": "user", "parent_task_id": null,
                    "assigned_agent_id": null,
                    "retry_policy": {"max_retries": 1, "backoff_ms": 5000, "max_backoff_ms": 60000},
                    "result": {"execution_id": "e-1", "text": "ok", "truncated": false},
                    "attempts": [], "not_before": null, "cause": null,
                    "created_at": 1_000, "updated_at": 1_000, "started_at": null,
                    "finished_at": 2_000, "correlation_id": "c-1"
                }]
            }]
        });
        let original = serde_json::to_vec_pretty(&v1).unwrap();
        fs::write(&path, &original).unwrap();

        let migrated = migrate_objectives(&storage, &filesystem, &cid()).unwrap();

        let backup = dir.path().join(OBJECTIVES_V1_BACKUP);
        assert_eq!(
            migrated,
            ObjectivesMigration::Migrated {
                from: 1,
                backup: backup.clone()
            }
        );
        assert_eq!(
            fs::read(&backup).unwrap(),
            original,
            "the backup is the v1 file, byte for byte"
        );
        let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["schema_version"], OBJECTIVES_SCHEMA_VERSION);
        let mut expected = v1.clone();
        expected["schema_version"] = OBJECTIVES_SCHEMA_VERSION.into();
        expected["objectives"][0]["tasks"][0]
            .as_object_mut()
            .unwrap()
            .remove("attempts");
        expected["objectives"][0]["executions"] = json!([]);
        assert_eq!(
            stored, expected,
            "only the version and where the attempts live changed"
        );
        let objectives = FileObjectiveRepository::new(Arc::new(FileStorage::new(
            dir.path().to_path_buf(),
            Arc::new(LocalFilesystem),
        )))
        .list(&cid())
        .unwrap();
        let task = &objectives[0].tasks()[0];
        assert!(
            task.result().unwrap().evidence.is_none(),
            "an old completion has no evidence"
        );

        assert_eq!(
            migrate_objectives(&storage, &filesystem, &cid()).unwrap(),
            ObjectivesMigration::NotNeeded,
            "a v3 file is not migrated again"
        );
        let mut unknown = v1;
        unknown["schema_version"] = 9.into();
        fs::write(&path, serde_json::to_vec(&unknown).unwrap()).unwrap();
        assert_eq!(
            migrate_objectives(&storage, &filesystem, &cid()).unwrap(),
            ObjectivesMigration::NotNeeded
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            serde_json::to_vec(&unknown).unwrap(),
            "untouched"
        );
    }

    /// `objectives.json` as Cortex wrote it before sprint S06 (schema 2):
    /// "t-1" completed on its second attempt, whose verification passed, the
    /// first one's having failed; "t-2" runs its first attempt; "t-3" never
    /// ran. The first attempt and the Objective carry fields this Cortex does
    /// not know.
    fn objectives_v2() -> Value {
        let task = |id: &str, status: &str, attempts: Value, result: Value| {
            json!({
                "task_id": id, "objective_id": "o-1", "project_id": "p-1",
                "title": format!("Task {id}"), "description": "", "type": "implementation",
                "status": status, "priority": "normal", "dependencies": [],
                "requirements": [], "owner": "user", "parent_task_id": null,
                "assigned_agent_id": null,
                "retry_policy": {"max_retries": 1, "backoff_ms": 5000, "max_backoff_ms": 60000},
                "result": result, "attempts": attempts, "not_before": null, "cause": null,
                "created_at": 1_000, "updated_at": 4_000, "started_at": 2_000,
                "finished_at": null, "correlation_id": "c-1"
            })
        };
        let verification = |status: &str, exit_code: i32, text: &str| {
            json!({
                "status": status,
                "spec": {"command": ["npm", "test"], "expected_exit_code": 0,
                         "timeout_secs": 60, "env_allow": [], "fingerprint": "sha256:x"},
                "candidate_result": {"text": text, "truncated": false},
                "started_at": 2_500, "finished_at": 3_000, "duration_ms": 500,
                "exit_code": exit_code, "process_id": "verify-1",
                "stdout": null, "stderr": {"text": "1 failing", "truncated": false, "total_bytes": 9},
                "cause": null
            })
        };
        let attempt = |id: &str, number: u32, outcome: Value| {
            json!({
                "execution_id": id, "attempt_number": number, "agent_id": "agent-1",
                "runtime_id": "claude-code", "session_id": "session-1",
                "process_refs": ["process-1"], "started_at": 2_000,
                "finished_at": if outcome.is_null() { Value::Null } else { json!(3_000) },
                "outcome": outcome, "cause": null, "failure_class": null
            })
        };
        let mut failed = attempt("e-1", 1, json!("FAILED"));
        failed["cause"] =
            json!({"code": "verification.failed", "message": "npm test exited with 1"});
        failed["failure_class"] = json!("retryable");
        failed["verification"] = verification("FAILED", 1, "first try");
        failed["field_of_a_newer_cortex"] = json!({"kept": true});
        let mut completed = attempt("e-2", 2, json!("COMPLETED"));
        completed["verification"] = verification("PASSED", 0, "ok");
        let mut done = task(
            "t-1",
            "COMPLETED",
            json!([failed, completed]),
            json!({"execution_id": "e-2", "text": "ok", "truncated": false,
                   "evidence": {"kind": "verification", "execution_id": "e-2",
                                "fingerprint": "sha256:x", "exit_code": 0}}),
        );
        done["finished_at"] = json!(4_000);
        let running = task(
            "t-2",
            "RUNNING",
            json!([attempt("e-3", 1, Value::Null)]),
            Value::Null,
        );
        let mut never = task("t-3", "READY", json!([]), Value::Null);
        never["started_at"] = Value::Null;
        json!({
            "schema_version": 2,
            "objectives": [{
                "objective_id": "o-1", "project_id": "p-1", "title": "Legacy",
                "created_at": 1_000, "correlation_id": "c-1",
                "tasks": [done, running, never],
                "field_of_a_newer_cortex": 7
            }]
        })
    }

    #[test]
    fn a_v2_objectives_file_becomes_executions_without_losing_an_attempt_or_a_field() {
        use cortex_domain::execution::ExecutionState;
        use cortex_domain::ids::{ExecutionId, TaskId};
        use cortex_domain::task::TaskState;
        use cortex_domain::verification::VerificationStatus;

        let dir = data_dir();
        let storage = FileStorage::new(dir.path().to_path_buf(), Arc::new(LocalFilesystem));
        let path = dir.path().join("objectives.json");
        let v2 = objectives_v2();
        let original = serde_json::to_vec_pretty(&v2).unwrap();
        fs::write(&path, &original).unwrap();

        let migrated = migrate_objectives(&storage, &LocalFilesystem, &cid()).unwrap();

        let backup = dir.path().join(OBJECTIVES_V2_BACKUP);
        assert_eq!(
            migrated,
            ObjectivesMigration::Migrated {
                from: 2,
                backup: backup.clone()
            }
        );
        assert_eq!(fs::read(&backup).unwrap(), original, "byte for byte");
        let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["schema_version"], 3);
        let (before, after) = (&v2["objectives"][0], &stored["objectives"][0]);
        assert_eq!(after["field_of_a_newer_cortex"], 7);
        let attempts: Vec<&Value> = before["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|task| task["attempts"].as_array().unwrap())
            .collect();
        let executions = after["executions"].as_array().unwrap();
        assert_eq!(executions.len(), attempts.len(), "no attempt disappears");
        for (attempt, execution) in attempts.iter().zip(executions) {
            for (key, value) in attempt.as_object().unwrap() {
                if key != "outcome" {
                    assert_eq!(&execution[key], value, "{key} is kept as it was");
                }
            }
        }
        let added = |field: &str| -> Vec<Value> {
            executions
                .iter()
                .map(|execution| execution[field].clone())
                .collect()
        };
        assert_eq!(added("task_id"), [json!("t-1"), json!("t-1"), json!("t-2")]);
        assert_eq!(
            added("objective_id"),
            [json!("o-1"), json!("o-1"), json!("o-1")]
        );
        assert_eq!(
            added("parent_execution_id"),
            [Value::Null, json!("e-1"), Value::Null]
        );
        assert_eq!(
            added("state"),
            [json!("FAILED"), json!("COMPLETED"), json!("RUNNING")]
        );
        assert_eq!(
            added("result"),
            [
                Value::Null,
                json!({"text": "ok", "truncated": false}),
                Value::Null
            ],
            "the completed attempt gets the result its Task reported"
        );
        for (task, migrated_task) in before["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .zip(after["tasks"].as_array().unwrap())
        {
            let mut expected = task.clone();
            expected.as_object_mut().unwrap().remove("attempts");
            assert_eq!(migrated_task, &expected, "nothing else of a Task changes");
        }

        let repository = FileObjectiveRepository::new(Arc::new(FileStorage::new(
            dir.path().to_path_buf(),
            Arc::new(LocalFilesystem),
        )));
        let objective = repository.list(&cid()).unwrap().remove(0);
        let (t1, t2, t3) = (
            TaskId::from_string("t-1"),
            TaskId::from_string("t-2"),
            TaskId::from_string("t-3"),
        );
        let states: Vec<TaskState> = objective.tasks().iter().map(|t| t.status()).collect();
        assert_eq!(
            states,
            [TaskState::Completed, TaskState::Running, TaskState::Ready],
            "every Task keeps its state"
        );
        let done = objective.task(&t1).unwrap();
        assert_eq!(done.result().unwrap().text.as_deref(), Some("ok"));
        assert_eq!(
            done.result().unwrap().evidence.as_ref().unwrap().kind(),
            "verification"
        );
        assert_eq!(objective.failures(&t1), 1);
        assert_eq!(
            objective.executions_of(&t1)[0]
                .verification()
                .unwrap()
                .status,
            VerificationStatus::Failed
        );
        assert_eq!(
            objective
                .running_execution(&t2)
                .map(|e| e.execution_id().as_str()),
            Some("e-3")
        );
        assert!(objective.executions_of(&t3).is_empty());

        let untouched = fs::read(&path).unwrap();
        assert_eq!(
            migrate_objectives(&storage, &LocalFilesystem, &cid()).unwrap(),
            ObjectivesMigration::NotNeeded
        );
        assert_eq!(fs::read(&path).unwrap(), untouched, "idempotent");

        // The boot recovery then ends the attempt no Session survived, once.
        let orchestrator = cortex_domain::orchestrator::Orchestrator::new(
            Arc::new(repository),
            Arc::new(cortex_domain::testing::RecordingEventBus::new()),
            Arc::new(cortex_domain::testing::FakeClock::new(10_000)),
            Arc::new(SequentialIds::new("id")),
        );
        assert_eq!(
            orchestrator.reconcile_after_restart(&cid()).unwrap(),
            std::slice::from_ref(&t2)
        );
        assert!(
            orchestrator
                .reconcile_after_restart(&cid())
                .unwrap()
                .is_empty()
        );
        let recovered = orchestrator.objective_of(&t2, &cid()).unwrap();
        let crashed = recovered
            .execution(&ExecutionId::from_string("e-3"))
            .unwrap();
        assert_eq!(crashed.state(), ExecutionState::Crashed);
        assert_eq!(crashed.cause().unwrap().code, "recovery.cortex_restart");
        assert_eq!(recovered.task(&t2).unwrap().status(), TaskState::Ready);
        assert_eq!(
            recovered.executions().len(),
            3,
            "no attempt is added or lost"
        );
        assert_eq!(
            recovered.executions()[..2],
            objective.executions()[..2],
            "the ended attempts never change"
        );
    }

    #[test]
    fn an_objectives_file_that_cannot_be_migrated_is_left_as_it_was() {
        let dir = data_dir();
        let storage = FileStorage::new(dir.path().to_path_buf(), Arc::new(LocalFilesystem));
        let path = dir.path().join("objectives.json");
        let unknown_outcome = {
            let mut v2 = objectives_v2();
            v2["objectives"][0]["tasks"][0]["attempts"][0]["outcome"] = json!("EXPLODED");
            v2
        };
        let two_running = {
            let mut v2 = objectives_v2();
            let mut second = v2["objectives"][0]["tasks"][1]["attempts"][0].clone();
            second["execution_id"] = json!("e-4");
            second["attempt_number"] = json!(2);
            v2["objectives"][0]["tasks"][1]["attempts"]
                .as_array_mut()
                .unwrap()
                .push(second);
            v2
        };
        let without_attempts = {
            let mut v2 = objectives_v2();
            v2["objectives"][0]["tasks"][2]
                .as_object_mut()
                .unwrap()
                .remove("attempts");
            v2
        };
        let without_objective_id = {
            let mut v2 = objectives_v2();
            v2["objectives"][0]
                .as_object_mut()
                .unwrap()
                .remove("objective_id");
            v2
        };
        for (case, contents) in [
            (
                "unknown outcome",
                serde_json::to_vec(&unknown_outcome).unwrap(),
            ),
            ("two running", serde_json::to_vec(&two_running).unwrap()),
            (
                "no attempts",
                serde_json::to_vec(&without_attempts).unwrap(),
            ),
            (
                "no objective_id",
                serde_json::to_vec(&without_objective_id).unwrap(),
            ),
            (
                "truncated",
                br#"{"schema_version": 2, "objectives": [{"#.to_vec(),
            ),
        ] {
            fs::write(&path, &contents).unwrap();

            let error = migrate_objectives(&storage, &LocalFilesystem, &cid()).unwrap_err();

            assert_eq!(error.code(), CORRUPT_RECORD, "{case}");
            assert_eq!(fs::read(&path).unwrap(), contents, "{case}: untouched");
            assert!(
                !dir.path().join(OBJECTIVES_V2_BACKUP).exists(),
                "{case}: nothing is written before the result is valid"
            );
        }
        fs::write(&path, serde_json::to_vec(&two_running).unwrap()).unwrap();
        let error = migrate_objectives(&storage, &LocalFilesystem, &cid()).unwrap_err();
        assert!(
            error.message().contains("more than one running attempt"),
            "{}",
            error.message()
        );
    }

    #[test]
    fn skill_approvals_replace_by_skill_and_survive_a_reload() {
        use cortex_domain::skill::SkillId;

        let dir = TempDir::new().unwrap();
        let storage = || {
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            ))
        };
        let approval = |id: &str, enabled: bool| SkillApproval {
            skill_id: SkillId::from_string(id),
            enabled,
            version: "1.0.0".to_owned(),
            fingerprint: "f".to_owned(),
            changed_at: Timestamp::from_unix_millis(5),
        };
        let approvals = FileSkillApprovals::new(storage());
        assert!(approvals.list(&cid()).unwrap().is_empty());

        approvals
            .save(&approval("global/review", true), &cid())
            .unwrap();
        approvals
            .save(&approval("global/style", true), &cid())
            .unwrap();
        approvals
            .save(&approval("global/review", false), &cid())
            .unwrap();

        let reloaded = FileSkillApprovals::new(storage()).list(&cid()).unwrap();
        assert_eq!(
            reloaded,
            [
                approval("global/review", false),
                approval("global/style", true)
            ]
        );
        let stored: Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join("skills.json")).unwrap())
                .unwrap();
        assert_eq!(stored["schema_version"], 1);
        assert_eq!(stored["skills"][0]["enabled"], false);
    }

    #[test]
    fn project_context_is_kept_per_project_and_survives_a_reload() {
        let dir = TempDir::new().unwrap();
        let storage = || {
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            ))
        };
        let (one, two) = (ProjectId::from_string("p1"), ProjectId::from_string("p2"));
        let decision = |path: &str, included: bool, fingerprint: &str| InstructionDecision {
            path: path.to_owned(),
            included,
            fingerprint: fingerprint.to_owned(),
            decided_at: Timestamp::from_unix_millis(5),
        };
        let context = FileProjectContext::new(storage(), dir.path().join("project-context"));
        assert!(context.decisions(&one, &cid()).unwrap().is_empty());

        context
            .decide(&one, &decision("CLAUDE.md", true, "a"), &cid())
            .unwrap();
        context
            .decide(&one, &decision("AGENTS.md", true, "b"), &cid())
            .unwrap();
        context
            .decide(&one, &decision("CLAUDE.md", false, "a"), &cid())
            .unwrap();
        context
            .decide(&two, &decision("CLAUDE.md", true, "z"), &cid())
            .unwrap();

        let reloaded = FileProjectContext::new(storage(), dir.path().join("project-context"));
        assert_eq!(
            reloaded.decisions(&one, &cid()).unwrap(),
            [
                decision("CLAUDE.md", false, "a"),
                decision("AGENTS.md", true, "b")
            ]
        );
        // Another Project's decision about the same path is its own.
        assert_eq!(
            reloaded.decisions(&two, &cid()).unwrap(),
            [decision("CLAUDE.md", true, "z")]
        );
        let stored: Value = serde_json::from_str(
            &fs::read_to_string(dir.path().join("project_context.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(stored["schema_version"], 1);

        reloaded.forget(&one, &cid()).unwrap();

        assert!(reloaded.decisions(&one, &cid()).unwrap().is_empty());
        assert_eq!(reloaded.decisions(&two, &cid()).unwrap().len(), 1);
    }

    #[test]
    fn decisions_made_at_the_same_time_are_all_kept() {
        let dir = TempDir::new().unwrap();
        let context = Arc::new(FileProjectContext::new(
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            )),
            dir.path().join("project-context"),
        ));
        let project = ProjectId::from_string("p1");

        let threads: Vec<_> = (0..8)
            .map(|index| {
                let (context, project) = (Arc::clone(&context), project.clone());
                std::thread::spawn(move || {
                    let decision = InstructionDecision {
                        path: format!("d{index}/AGENTS.md"),
                        included: index % 2 == 0,
                        fingerprint: "f".to_owned(),
                        decided_at: Timestamp::from_unix_millis(1),
                    };
                    context.decide(&project, &decision, &cid()).unwrap();
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }

        let decisions = context.decisions(&project, &cid()).unwrap();
        assert_eq!(decisions.len(), 8, "{decisions:?}");
    }

    #[test]
    fn the_copy_of_an_approved_text_has_a_path_of_cortex_that_no_name_can_bend() {
        let dir = TempDir::new().unwrap();
        let snapshots = dir.path().join("project-context");
        let context = FileProjectContext::new(
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            )),
            snapshots.clone(),
        );
        let fingerprint = "ab12".repeat(16);

        let path = context.snapshot_path(&ProjectId::from_string("p-1_x"), &fingerprint);

        assert_eq!(
            path,
            snapshots.join("p-1_x").join(format!("{fingerprint}.md"))
        );
        // A record that was edited cannot climb out of the folder.
        let climbing = context.snapshot_path(&ProjectId::from_string("../../etc"), "../evil");
        assert!(climbing.starts_with(&snapshots), "{climbing:?}");
        assert_eq!(climbing.file_name().unwrap(), "invalid.md");
        assert_eq!(climbing.parent().unwrap(), snapshots.join("______etc"));
        assert_eq!(
            context
                .snapshot_path(&ProjectId::from_string("p1"), "")
                .file_name()
                .unwrap(),
            "invalid.md"
        );
    }

    #[test]
    fn forgetting_a_project_removes_its_copies_and_only_its_own() {
        let dir = TempDir::new().unwrap();
        let snapshots = dir.path().join("project-context");
        let context = FileProjectContext::new(
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            )),
            snapshots,
        );
        let (one, two) = (ProjectId::from_string("p1"), ProjectId::from_string("p2"));
        for project in [&one, &two] {
            let copy = context.snapshot_path(project, "abc123");
            fs::create_dir_all(copy.parent().unwrap()).unwrap();
            fs::write(&copy, "approved text").unwrap();
        }

        context.forget(&one, &cid()).unwrap();
        // Nothing left to remove is not an error.
        context.forget(&one, &cid()).unwrap();

        assert!(!context.snapshot_path(&one, "abc123").exists());
        assert!(
            !context
                .snapshot_path(&one, "abc123")
                .parent()
                .unwrap()
                .exists()
        );
        assert_eq!(
            fs::read_to_string(context.snapshot_path(&two, "abc123")).unwrap(),
            "approved text"
        );
    }

    #[test]
    fn a_project_is_removed_by_id_and_only_that_one() {
        let dir = TempDir::new().unwrap();
        let storage = Arc::new(FileStorage::new(
            dir.path().to_path_buf(),
            Arc::new(LocalFilesystem),
        ));
        let projects = FileProjectRepository::new(storage);
        let project = |id: &str| {
            Project::new(
                ProjectId::from_string(id),
                cortex_domain::name::DisplayName::try_from(format!("Project {id}")).unwrap(),
                dir.path().to_path_buf(),
                Timestamp::from_unix_millis(1),
            )
        };
        projects.insert(&project("p1"), &cid()).unwrap();
        projects.insert(&project("p2"), &cid()).unwrap();

        assert!(
            projects
                .remove(&ProjectId::from_string("p1"), &cid())
                .unwrap()
        );
        assert!(
            !projects
                .remove(&ProjectId::from_string("p1"), &cid())
                .unwrap()
        );

        let left = projects.list(&cid()).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].project_id().as_str(), "p2");
        // The folder on disk is not touched.
        assert!(dir.path().is_dir());
    }

    #[test]
    fn the_settings_survive_a_restart_and_a_missing_or_broken_file_is_told_apart() {
        let dir = TempDir::new().unwrap();
        let storage = || {
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            ))
        };
        assert_eq!(FileSettings::new(storage()).load(&cid()).unwrap(), None);

        let settings = CoreSettings {
            automatic_decisions: true,
            default_model: "opus".to_owned(),
        };
        FileSettings::new(storage())
            .save(&settings, &cid())
            .unwrap();
        assert_eq!(
            FileSettings::new(storage()).load(&cid()).unwrap(),
            Some(settings)
        );
        let stored: Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(
            stored,
            json!({"schema_version": 1, "automatic_decisions": true, "default_model": "opus"})
        );

        for broken in [
            r#"{"schema_version":1,"automatic_decisions":"yes","default_model":"opus"}"#,
            r#"{"schema_version":1,"automatic_decisions":true}"#,
            r#"{"schema_version":1,"automatic_decisions":true,"default_model":"opus","theme":"light"}"#,
            "not json",
        ] {
            fs::write(dir.path().join("settings.json"), broken).unwrap();
            let error = FileSettings::new(storage()).load(&cid()).unwrap_err();
            assert_eq!(error.code(), CORRUPT_RECORD, "{broken}");
        }
        fs::write(
            dir.path().join("settings.json"),
            r#"{"schema_version":2,"automatic_decisions":true,"default_model":"opus"}"#,
        )
        .unwrap();
        let error = FileSettings::new(storage()).load(&cid()).unwrap_err();
        assert_eq!(error.code(), UNSUPPORTED_SCHEMA_VERSION);
    }

    #[test]
    fn the_setup_record_keeps_the_first_finish_and_rejects_a_broken_file() {
        let dir = TempDir::new().unwrap();
        let storage = || {
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            ))
        };
        let record = FileSetupRecord::new(storage());
        assert_eq!(record.finished_at(&cid()).unwrap(), None);

        record
            .finish(Timestamp::from_unix_millis(7), &cid())
            .unwrap();
        record
            .finish(Timestamp::from_unix_millis(9), &cid())
            .unwrap();
        assert_eq!(
            FileSetupRecord::new(storage()).finished_at(&cid()).unwrap(),
            Some(Timestamp::from_unix_millis(7))
        );
        let stored: Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join("setup.json")).unwrap())
                .unwrap();
        assert_eq!(stored, json!({"schema_version": 1, "finished_at": 7}));

        fs::write(
            dir.path().join("setup.json"),
            r#"{"schema_version":1,"finished_at":"soon"}"#,
        )
        .unwrap();
        let broken = FileSetupRecord::new(storage());
        assert_eq!(
            broken.finished_at(&cid()).unwrap_err().code(),
            CORRUPT_RECORD
        );
        // Finishing again replaces it: the record holds nothing else.
        broken
            .finish(Timestamp::from_unix_millis(11), &cid())
            .unwrap();
        assert_eq!(
            broken.finished_at(&cid()).unwrap(),
            Some(Timestamp::from_unix_millis(11))
        );
    }

    #[test]
    fn the_message_log_survives_a_reload_and_a_broken_or_newer_file_is_refused() {
        use cortex_domain::ids::{MessageId, SessionId};
        use cortex_domain::message::{
            Channel, Draft, MessageKind, MessageLog, MessageState, Reader, Recipient, Sender,
        };
        use cortex_domain::redaction::Redactor;

        let dir = TempDir::new().unwrap();
        let storage = || {
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            ))
        };
        let repository = FileMessageRepository::new(storage());
        assert_eq!(repository.load(&cid()).unwrap(), MessageLog::default());

        let mut log = MessageLog::default();
        for id in ["m1", "m2"] {
            let draft = Draft {
                message_id: MessageId::from_string(id),
                channel: Channel::Project {
                    project_id: ProjectId::from_string("p"),
                },
                sender: Sender::Agent {
                    agent_id: AgentId::from_string("a"),
                    session_id: SessionId::from_string("s"),
                },
                recipient: Recipient::Agent {
                    agent_id: AgentId::from_string("b"),
                },
                reader: AgentId::from_string("b"),
                kind: MessageKind::Status,
                topic: Default::default(),
                task_id: None,
                action: None,
                body: format!("body of {id}"),
                reply_to: None,
                dedupe_key: None,
                ttl_seconds: None,
            };
            log.post(
                draft,
                &Redactor::default(),
                Timestamp::from_unix_millis(5),
                &cid(),
            )
            .unwrap();
        }
        log.ack(
            &MessageId::from_string("m1"),
            &Reader::Agent(AgentId::from_string("b")),
            Timestamp::from_unix_millis(6),
            &cid(),
        )
        .unwrap();
        repository.save(&log, &cid()).unwrap();

        let reloaded = FileMessageRepository::new(storage()).load(&cid()).unwrap();
        assert_eq!(reloaded, log);
        assert_eq!(reloaded.messages()[0].state(), MessageState::Acked);
        let path = dir.path().join("messages.json");
        let stored: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(stored["schema_version"], 1);
        assert_eq!(stored["next_sequence"], 3);

        let mut repeated = stored.clone();
        repeated["messages"][1]["message_id"] = json!("m1");
        fs::write(&path, repeated.to_string()).unwrap();
        assert_eq!(repository.load(&cid()).unwrap_err().code(), CORRUPT_RECORD);
        let mut newer = stored;
        newer["schema_version"] = json!(2);
        fs::write(&path, newer.to_string()).unwrap();
        assert_eq!(
            repository.load(&cid()).unwrap_err().code(),
            UNSUPPORTED_SCHEMA_VERSION
        );
    }

    #[test]
    fn the_collaboration_survives_a_reload_and_a_broken_or_newer_file_is_refused() {
        use cortex_domain::collaboration::{Delegation, NewDelegation};
        use cortex_domain::ids::{DelegationId, TaskId};

        let dir = TempDir::new().unwrap();
        let storage = || {
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            ))
        };
        let repository = FileCollaborationRepository::new(storage());
        assert_eq!(
            repository.load(&cid()).unwrap(),
            CollaborationLog::default(),
            "nothing stored: every project is off"
        );

        let mut log = CollaborationLog::default();
        log.set_enabled(&ProjectId::from_string("p1"), true);
        log.record(Delegation::new(NewDelegation {
            delegation_id: DelegationId::from_string("d1"),
            project_id: ProjectId::from_string("p1"),
            from: AgentId::from_string("a"),
            to: AgentId::from_string("b"),
            chain: vec![AgentId::from_string("a")],
            objective_id: ObjectiveId::from_string("o1"),
            task_id: TaskId::from_string("t1"),
            title: "Review".to_owned(),
            correlation_id: cid(),
            created_at: Timestamp::from_unix_millis(5),
        }));
        repository.save(&log, &cid()).unwrap();

        let reloaded = FileCollaborationRepository::new(storage())
            .load(&cid())
            .unwrap();
        assert_eq!(reloaded, log);
        let path = dir.path().join("collaboration.json");
        let stored: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(stored["schema_version"], 1);
        assert_eq!(stored["enabled"], json!(["p1"]));
        assert_eq!(stored["delegations"][0]["delegation_id"], "d1");

        let mut repeated = stored.clone();
        repeated["delegations"] = json!([
            stored["delegations"][0].clone(),
            stored["delegations"][0].clone()
        ]);
        fs::write(&path, repeated.to_string()).unwrap();
        assert_eq!(repository.load(&cid()).unwrap_err().code(), CORRUPT_RECORD);
        let mut newer = stored;
        newer["schema_version"] = json!(2);
        fs::write(&path, newer.to_string()).unwrap();
        assert_eq!(
            repository.load(&cid()).unwrap_err().code(),
            UNSUPPORTED_SCHEMA_VERSION
        );
    }

    #[test]
    fn the_proposals_survive_a_reload_and_a_broken_or_newer_file_is_refused() {
        use cortex_domain::ids::ProposalId;
        use cortex_domain::proposal::{NewProposal, Plan, ProposalState, Source};

        let dir = TempDir::new().unwrap();
        let storage = || {
            Arc::new(FileStorage::new(
                dir.path().to_path_buf(),
                Arc::new(LocalFilesystem),
            ))
        };
        let repository = FileProposalRepository::new(storage());
        assert_eq!(repository.load(&cid()).unwrap(), ProposalLog::default());

        let plan = Plan::parse(
            r#"{"title":"Login","tasks":[
                {"key":"a","title":"A","estimate":"small"},
                {"key":"b","title":"B","depends_on":["a"]}]}"#,
            &cid(),
        )
        .unwrap();
        let mut log = ProposalLog::default();
        log.propose(
            NewProposal {
                proposal_id: ProposalId::from_string("p1"),
                project_id: ProjectId::from_string("proj"),
                goal: "add a login".to_owned(),
                plan,
                source: Source::Planner {
                    runtime: Some("claude-code".to_owned()),
                    model: None,
                },
                context: None,
                replans: None,
            },
            Timestamp::from_unix_millis(5),
            &cid(),
        )
        .unwrap();
        log.reject(
            &ProposalId::from_string("p1"),
            Some("no"),
            "user",
            Timestamp::from_unix_millis(6),
            &cid(),
        )
        .unwrap();
        repository.save(&log, &cid()).unwrap();

        let reloaded = FileProposalRepository::new(storage()).load(&cid()).unwrap();
        assert_eq!(reloaded, log);
        assert_eq!(reloaded.proposals()[0].state(), ProposalState::Rejected);
        let path = dir.path().join("proposals.json");
        let stored: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(stored["schema_version"], 1);
        assert_eq!(
            stored["proposals"][0]["plan"]["tasks"][0]["estimate"],
            "small"
        );

        let mut unknown_field = stored.clone();
        unknown_field["proposals"][0]["plan"]["tasks"][0]["paths"] = json!(["src"]);
        fs::write(&path, unknown_field.to_string()).unwrap();
        assert_eq!(repository.load(&cid()).unwrap_err().code(), CORRUPT_RECORD);
        let mut unresolved = stored.clone();
        unresolved["proposals"][0]["state"] = json!("approved");
        fs::write(&path, unresolved.to_string()).unwrap();
        assert_eq!(repository.load(&cid()).unwrap_err().code(), CORRUPT_RECORD);
        let mut newer = stored;
        newer["schema_version"] = json!(2);
        fs::write(&path, newer.to_string()).unwrap();
        assert_eq!(
            repository.load(&cid()).unwrap_err().code(),
            UNSUPPORTED_SCHEMA_VERSION
        );
    }
}

#[cfg(test)]
mod github_link_tests {
    use cortex_domain::testing::SequentialIds;
    use tempfile::TempDir;

    use super::*;
    use crate::filesystem::LocalFilesystem;

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn links(dir: &TempDir) -> FileGitHubLinks {
        FileGitHubLinks::new(Arc::new(FileStorage::new(
            dir.path().to_path_buf(),
            Arc::new(LocalFilesystem),
        )))
    }

    fn link(full_name: &str, branch: &str) -> GitHubLink {
        GitHubLink {
            repository_id: 42,
            full_name: full_name.to_owned(),
            branch: branch.to_owned(),
        }
    }

    #[test]
    fn a_link_is_kept_per_project_replaced_and_removed_without_touching_the_others() {
        let dir = TempDir::new().unwrap();
        let (one, two) = (ProjectId::from_string("p1"), ProjectId::from_string("p2"));
        let repository = links(&dir);
        assert_eq!(repository.get(&one, &cid()).unwrap(), None);

        repository
            .set(&one, &link("acme/widgets", "main"), &cid())
            .unwrap();
        repository
            .set(&two, &link("acme/other", "dev"), &cid())
            .unwrap();
        repository
            .set(&one, &link("acme/widgets", "release"), &cid())
            .unwrap();
        // Another instance reads what was written.
        assert_eq!(
            links(&dir).get(&one, &cid()).unwrap(),
            Some(link("acme/widgets", "release"))
        );
        assert_eq!(
            links(&dir).get(&two, &cid()).unwrap(),
            Some(link("acme/other", "dev"))
        );

        repository.remove(&one, &cid()).unwrap();
        repository.remove(&one, &cid()).unwrap();
        assert_eq!(repository.get(&one, &cid()).unwrap(), None);
        assert_eq!(
            repository.get(&two, &cid()).unwrap(),
            Some(link("acme/other", "dev"))
        );
    }

    #[test]
    fn the_record_holds_names_and_no_token() {
        let dir = TempDir::new().unwrap();
        links(&dir)
            .set(
                &ProjectId::from_string("p1"),
                &link("acme/widgets", "main"),
                &cid(),
            )
            .unwrap();
        let text = std::fs::read_to_string(dir.path().join("github_links.json")).unwrap();
        assert!(text.contains("acme/widgets") && !text.to_lowercase().contains("token"));
    }
}
