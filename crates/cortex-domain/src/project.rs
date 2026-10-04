use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ids::ProjectId;
use crate::name::DisplayName;
use crate::time::Timestamp;

/// A workspace folder that agents belong to. Whether `root_path` exists and is
/// absolute is checked when the Project is created (it needs I/O) and is not
/// re-checked when one is loaded: the folder may legitimately be gone by then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    project_id: ProjectId,
    name: DisplayName,
    root_path: PathBuf,
    created_at: Timestamp,
}

impl Project {
    pub fn new(
        project_id: ProjectId,
        name: DisplayName,
        root_path: PathBuf,
        created_at: Timestamp,
    ) -> Self {
        Self {
            project_id,
            name,
            root_path,
            created_at,
        }
    }

    pub fn project_id(&self) -> &ProjectId {
        &self.project_id
    }

    pub fn name(&self) -> &DisplayName {
        &self.name
    }

    pub fn root_path(&self) -> &Path {
        &self.root_path
    }

    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json_keeping_a_path_with_spaces() {
        let project = Project::new(
            ProjectId::from_string("p-1"),
            DisplayName::try_from("Meu Projeto".to_owned()).unwrap(),
            PathBuf::from(r"C:\Users\Ana Maria\My Projects\app"),
            Timestamp::from_unix_millis(1_791_070_931_047),
        );

        let json = serde_json::to_string(&project).unwrap();
        let loaded: Project = serde_json::from_str(&json).unwrap();

        assert_eq!(loaded, project);
        assert_eq!(
            loaded.root_path(),
            Path::new(r"C:\Users\Ana Maria\My Projects\app")
        );
    }

    #[test]
    fn loading_does_not_revalidate_the_root_path() {
        let json = r#"{"project_id":"p-1","name":"X","root_path":"relative\\gone","created_at":1}"#;

        let project: Project = serde_json::from_str(json).unwrap();

        assert_eq!(project.root_path(), Path::new(r"relative\gone"));
    }
}
