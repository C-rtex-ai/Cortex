//! The workspaces the user opened (ADR 0017). A workspace is a data
//! directory (see `CortexDirs`): each keeps its own Agents, Projects and
//! configuration, so switching between them never moves or copies anything.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{FilesystemPort, StoragePort};
use serde::{Deserialize, Serialize};

use crate::config::CONFIG_RECORD;
use crate::instance_lock::InstanceLock;
use crate::storage::{CORRUPT_RECORD, FileStorage};

/// Storage key of `workspaces.json`.
pub const WORKSPACES_RECORD: &str = "workspaces";
const SCHEMA_VERSION: u32 = 1;
/// How many workspaces the history keeps.
const MAX_RECENT: usize = 8;

/// The workspaces the user opened, most recent first: the first one is the
/// one the next start opens. It is kept in the default data directory, as a
/// record of its own beside that workspace's records, and written without
/// that directory's instance lock: each write is atomic and the last one wins.
pub struct WorkspaceHistory {
    dir: PathBuf,
    filesystem: Arc<dyn FilesystemPort>,
    storage: FileStorage,
    writer: Mutex<()>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryFields {
    recent: Vec<PathBuf>,
}

impl WorkspaceHistory {
    /// The history kept in `dir` (the default data directory, outside tests).
    pub fn new(dir: PathBuf, filesystem: Arc<dyn FilesystemPort>) -> Self {
        Self {
            storage: FileStorage::new(dir.clone(), Arc::clone(&filesystem)),
            dir,
            filesystem,
            writer: Mutex::new(()),
        }
    }

    /// The folder the history is kept in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Most recent first; empty before the first switch.
    pub fn recent(&self, correlation_id: &CorrelationId) -> Result<Vec<PathBuf>, CortexError> {
        let Some(fields) =
            self.storage
                .read_record(WORKSPACES_RECORD, SCHEMA_VERSION, correlation_id)?
        else {
            return Ok(Vec::new());
        };
        let fields: HistoryFields = serde_path_to_error::deserialize(fields).map_err(|error| {
            CortexError::new(
                CORRUPT_RECORD,
                ErrorCategory::Integration,
                format!(
                    "Record \"{WORKSPACES_RECORD}\" is not valid: {}: {}",
                    error.path(),
                    error.inner()
                ),
                correlation_id,
            )
            .with_remediation(
                "Delete workspaces.json: Cortex then opens the default workspace and lists \
                 no recent ones until the next switch.",
            )
        })?;
        Ok(fields.recent)
    }

    /// Puts `data_dir` first. Its older entry and those past the limit go;
    /// an unreadable record is replaced, since it holds nothing that the
    /// workspaces themselves do not.
    pub fn remember(
        &self,
        data_dir: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let _writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let mut recent = self.recent(correlation_id).unwrap_or_default();
        recent.retain(|path| !same_workspace(path, data_dir));
        recent.insert(0, data_dir.to_path_buf());
        recent.truncate(MAX_RECENT);
        let fields = serde_json::to_value(HistoryFields { recent }).map_err(|error| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{WORKSPACES_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(error)
        })?;
        // The default workspace may never have been opened on this machine.
        self.filesystem.create_dir_all(&self.dir, correlation_id)?;
        self.storage
            .write_record(WORKSPACES_RECORD, SCHEMA_VERSION, &fields, correlation_id)
    }
}

/// Whether two paths name the same workspace as written: on Windows without
/// regard to case, and a trailing separator or a `.` changes nothing.
pub fn same_workspace(a: &Path, b: &Path) -> bool {
    fn parts(path: &Path) -> Vec<String> {
        path.components()
            .filter(|part| !matches!(part, Component::CurDir))
            .map(|part| {
                let part = part.as_os_str().to_string_lossy();
                if cfg!(windows) {
                    part.to_lowercase()
                } else {
                    part.into_owned()
                }
            })
            .collect()
    }
    parts(a) == parts(b)
}

/// Refuses, while the Core of `current` still runs, a target the switch would
/// fail on or must not fill with its records: a relative path, the current
/// workspace, a file, a folder with other content (a project, say) and a
/// workspace another Cortex is using. A folder that does not exist yet is a
/// new workspace: the start creates it.
pub fn check_switch_target(
    current: &Path,
    target: &Path,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let refused = |code, message: String, remediation: &str| {
        Err(
            CortexError::new(code, ErrorCategory::User, message, correlation_id)
                .with_remediation(remediation),
        )
    };
    if !target.is_absolute() {
        return refused(
            "workspace.invalid_path",
            format!(
                "The workspace must be an absolute path (got \"{}\")",
                target.display()
            ),
            "Write the full path of the folder, e.g. D:\\Cortex\\client-a.",
        );
    }
    if same_workspace(current, target) {
        return refused(
            "workspace.already_open",
            format!("{} is already the current workspace", target.display()),
            "Choose another folder.",
        );
    }
    let mut entries = match fs::read_dir(target) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(_) if target.exists() && !target.is_dir() => {
            return refused(
                "workspace.invalid_path",
                format!("{} is a file, not a folder", target.display()),
                "Choose a folder.",
            );
        }
        Err(error) => {
            return Err(CortexError::new(
                "workspace.unreadable",
                ErrorCategory::Integration,
                format!("Could not read the folder {}", target.display()),
                correlation_id,
            )
            .with_remediation("Check that the folder exists and that you can read it.")
            .with_cause(error));
        }
    };
    if entries.next().is_none() {
        return Ok(());
    }
    if !target.join(format!("{CONFIG_RECORD}.json")).is_file() {
        return refused(
            "workspace.not_a_workspace",
            format!(
                "{} is not empty and is not a Cortex workspace",
                target.display()
            ),
            "Choose an empty folder, or a folder Cortex already uses as a workspace.",
        );
    }
    // Found now rather than after the current Core has stopped its Agents.
    InstanceLock::acquire(target, correlation_id).map(drop)
}

#[cfg(test)]
mod tests {
    use cortex_domain::ports::IdPort;

    use super::*;
    use crate::filesystem::LocalFilesystem;

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-workspaces".to_owned()
        }
    }

    fn correlation_id() -> CorrelationId {
        CorrelationId::generate(&FixedId)
    }

    fn history(dir: &Path) -> WorkspaceHistory {
        WorkspaceHistory::new(dir.to_path_buf(), Arc::new(LocalFilesystem))
    }

    #[test]
    fn the_history_keeps_each_workspace_once_most_recent_first() {
        let dir = tempfile::tempdir().unwrap();
        let history = history(dir.path());
        assert!(history.recent(&correlation_id()).unwrap().is_empty());

        for name in ["a", "b", "a", "c"] {
            history
                .remember(&dir.path().join(name), &correlation_id())
                .unwrap();
        }
        assert_eq!(
            history.recent(&correlation_id()).unwrap(),
            ["c", "a", "b"].map(|name| dir.path().join(name))
        );

        for index in 0..MAX_RECENT + 2 {
            history
                .remember(&dir.path().join(format!("w{index}")), &correlation_id())
                .unwrap();
        }
        let recent = history.recent(&correlation_id()).unwrap();
        assert_eq!(recent.len(), MAX_RECENT);
        assert_eq!(recent[0], dir.path().join(format!("w{}", MAX_RECENT + 1)));
    }

    #[test]
    fn the_first_switch_creates_the_folder_of_the_history() {
        let root = tempfile::tempdir().unwrap();
        let history = history(&root.path().join("Default"));

        history
            .remember(&root.path().join("Client A"), &correlation_id())
            .unwrap();
        assert_eq!(
            history.recent(&correlation_id()).unwrap(),
            [root.path().join("Client A")]
        );
    }

    #[test]
    fn an_unreadable_history_is_reported_and_replaced_by_the_next_switch() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("workspaces.json"), "{ not json").unwrap();
        let history = history(dir.path());

        let error = history.recent(&correlation_id()).unwrap_err();
        assert_eq!(error.code(), CORRUPT_RECORD);

        let workspace = dir.path().join("Client A");
        history.remember(&workspace, &correlation_id()).unwrap();
        assert_eq!(history.recent(&correlation_id()).unwrap(), [workspace]);
    }

    #[test]
    fn workspaces_compare_as_written_ignoring_a_trailing_separator() {
        let base = std::env::temp_dir();
        assert!(same_workspace(&base.join("Cortex"), &base.join("Cortex/")));
        assert!(same_workspace(
            &base.join("Cortex"),
            &base.join(".").join("Cortex")
        ));
        assert!(!same_workspace(&base.join("Cortex"), &base.join("Cortex2")));
        assert_eq!(
            same_workspace(&base.join("Cortex"), &base.join("CORTEX")),
            cfg!(windows)
        );
    }

    #[test]
    fn a_new_or_empty_folder_and_an_idle_workspace_are_valid_targets() {
        let root = tempfile::tempdir().unwrap();
        let current = root.path().join("Current");
        let check = |target: &Path| check_switch_target(&current, target, &correlation_id());

        check(&root.path().join("New Workspace")).unwrap();
        let empty = root.path().join("Empty");
        fs::create_dir(&empty).unwrap();
        check(&empty).unwrap();
        let workspace = root.path().join("Workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(workspace.join("config.json"), "{}").unwrap();
        check(&workspace).unwrap();
        // The check released the lock it took.
        InstanceLock::acquire(&workspace, &correlation_id()).unwrap();
    }

    #[test]
    fn the_targets_a_switch_must_not_open_are_refused_with_a_code() {
        let root = tempfile::tempdir().unwrap();
        let current = root.path().join("Current");
        let check = |target: &Path| {
            check_switch_target(&current, target, &correlation_id())
                .unwrap_err()
                .code()
        };

        assert_eq!(check(Path::new("relative")), "workspace.invalid_path");
        assert_eq!(
            check(&root.path().join("Current/")),
            "workspace.already_open"
        );
        let file = root.path().join("notes.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(check(&file), "workspace.invalid_path");
        let project = root.path().join("My Project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("README.md"), "x").unwrap();
        assert_eq!(check(&project), "workspace.not_a_workspace");
        assert!(!project.join("cortex.lock").exists());

        let busy = root.path().join("Busy");
        fs::create_dir(&busy).unwrap();
        fs::write(busy.join("config.json"), "{}").unwrap();
        let _owner = InstanceLock::acquire(&busy, &correlation_id()).unwrap();
        assert_eq!(check(&busy), "instance.already_running");
    }
}
