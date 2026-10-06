use std::collections::{BTreeMap, HashSet};
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::agent::Agent;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{AgentId, CorrelationId, ProjectId};
use cortex_domain::ports::{AgentRepository, ProjectRepository, StoragePort};
use cortex_domain::project::Project;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::storage::CORRUPT_RECORD;

const PROJECTS_RECORD: &str = "projects";
const AGENTS_RECORD: &str = "agents";
const SCHEMA_VERSION: u32 = 1;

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
    writer: Mutex<()>,
    items: PhantomData<fn() -> T>,
}

impl<T: Serialize + DeserializeOwned> Collection<T> {
    pub(crate) fn new(
        storage: Arc<dyn StoragePort>,
        key: &'static str,
        id_of: fn(&T) -> &str,
    ) -> Self {
        Self {
            storage,
            key,
            id_of,
            writer: Mutex::new(()),
            items: PhantomData,
        }
    }

    pub(crate) fn load(&self, correlation_id: &CorrelationId) -> Result<Vec<T>, CortexError> {
        let Some(fields) = self
            .storage
            .read_record(self.key, SCHEMA_VERSION, correlation_id)?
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
            .write_record(self.key, SCHEMA_VERSION, &fields, correlation_id)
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
            "agents": [serde_json::to_value(agent("a-1", "Busy")).unwrap()],
        });
        record["agents"][0]["state"] = json!("BUSY");
        let contents = serde_json::to_string(&record).unwrap();
        let path = write_record_file(dir.path(), "agents", &contents);

        let list_error = agents.list(&cid()).unwrap_err();
        let insert_error = agents.insert(&agent("a-2", "Other"), &cid()).unwrap_err();

        for error in [list_error, insert_error] {
            assert_eq!(error.code(), CORRUPT_RECORD);
            assert_eq!(error.category(), ErrorCategory::Integration);
            assert!(error.message().contains("\"agents\""), "{error}");
            assert!(error.message().contains("agents[0].state"), "{error}");
            assert!(error.message().contains("BUSY"), "{error}");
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
}
