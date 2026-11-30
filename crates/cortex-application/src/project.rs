use std::path::Path;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, ProjectId};
use cortex_domain::name::DisplayName;
use cortex_domain::project::Project;
use cortex_domain::project_context::RootAccess;

use cortex_domain::permission::Action;

use crate::context::CallContext;
use crate::{Access, CortexApi};

impl CortexApi {
    /// The root must be an absolute, valid Unicode path to an existing
    /// directory (it is persisted as text).
    pub fn create_project(&self, name: &str, root_path: &Path) -> Result<Project, CortexError> {
        self.run_use_case("create_project", Access::Write, |correlation_id| {
            let name = DisplayName::parse(name, "name", correlation_id)?;
            if !root_path.is_absolute() {
                return Err(invalid_root(
                    root_path,
                    "is not an absolute path",
                    correlation_id,
                ));
            }
            if root_path.to_str().is_none() {
                return Err(invalid_root(
                    root_path,
                    "is not valid Unicode",
                    correlation_id,
                ));
            }
            if !self.filesystem.is_directory(root_path, correlation_id)? {
                return Err(invalid_root(
                    root_path,
                    "is not an existing directory",
                    correlation_id,
                ));
            }
            // A folder Cortex may not list is refused here, not later by every
            // look at it (session 04).
            match self.project_scanner.access(root_path, correlation_id) {
                RootAccess::Readable => {}
                RootAccess::Missing | RootAccess::NotAFolder => {
                    return Err(invalid_root(
                        root_path,
                        "is not an existing directory",
                        correlation_id,
                    ));
                }
                RootAccess::Denied(reason) => {
                    return Err(CortexError::new(
                        "project.unreadable_root",
                        ErrorCategory::User,
                        format!(
                            "Cortex cannot read the folder \"{}\": {reason}",
                            root_path.display()
                        ),
                        correlation_id,
                    )
                    .with_remediation(
                        "Choose a folder your account can open, or fix the folder's permissions.",
                    ));
                }
            }
            let project = Project::new(
                ProjectId::generate(self.ids.as_ref()),
                name,
                root_path.to_path_buf(),
                self.clock.now(),
            );
            self.projects.insert(&project, correlation_id)?;
            // Collaboration is always on, so a new project is set up at once.
            self.keep_collaboration_or_log(
                std::slice::from_ref(project.project_id()),
                correlation_id,
            );
            Ok(project)
        })
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, CortexError> {
        self.list_projects_as(&CallContext::DESKTOP)
    }

    /// An Agent sees its own project only (WIT-57, as SEC-001 does for the
    /// other reads): another project's name and folder are not its business.
    pub fn list_projects_as(&self, context: &CallContext) -> Result<Vec<Project>, CortexError> {
        self.run_use_case_as(context, Action::ListProjects, |correlation_id| {
            let scope = self.read_scope(context, correlation_id)?;
            let mut projects = self.projects.list(correlation_id)?;
            if let Some(project) = scope {
                projects.retain(|candidate| candidate.project_id() == &project);
            }
            Ok(projects)
        })
    }
}

fn invalid_root(root_path: &Path, problem: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "project.invalid_root",
        ErrorCategory::User,
        format!("Project root \"{}\" {problem}", root_path.display()),
        correlation_id,
    )
    .with_remediation("Choose an existing folder and give its full (absolute) path.")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cortex_domain::error::ErrorCategory;
    use cortex_domain::time::Timestamp;

    use crate::fixture::Fixture;

    #[test]
    fn creates_a_project_whose_root_path_contains_spaces() {
        let fixture = Fixture::new();
        assert!(fixture.root.to_string_lossy().contains(' '));

        let project = fixture
            .api
            .create_project("  Cortex  ", &fixture.root)
            .unwrap();

        assert_eq!(project.name().as_str(), "Cortex");
        assert_eq!(project.root_path(), fixture.root);
        assert_eq!(project.created_at(), Timestamp::from_unix_millis(1_000));
        assert_eq!(fixture.api.list_projects().unwrap(), [project]);
    }

    #[test]
    fn rejects_a_root_that_is_not_an_absolute_existing_directory() {
        let relative = PathBuf::from("relative project");
        let fixture = Fixture::with_directories(std::slice::from_ref(&relative));
        let roots = [
            fixture.root.join("missing"),
            // `is_directory` answers false for a file exactly as for a missing path.
            fixture.root.join("notes.txt"),
            // The fake reports this one as a directory: only the absolute-path rule rejects it.
            relative,
        ];

        for root in &roots {
            let error = fixture.api.create_project("Cortex", root).unwrap_err();

            assert_eq!(error.code(), "project.invalid_root", "{root:?}");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.remediation().is_some());
        }
        assert!(fixture.api.list_projects().unwrap().is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn rejects_a_root_that_is_not_valid_unicode_because_it_is_persisted_as_text() {
        use std::ffi::OsString;
        use std::os::windows::ffi::{OsStrExt, OsStringExt};

        let mut wide: Vec<u16> = std::env::temp_dir().as_os_str().encode_wide().collect();
        wide.extend("\\unpaired surrogate ".encode_utf16());
        wide.push(0xD800);
        let root = PathBuf::from(OsString::from_wide(&wide));
        assert!(root.is_absolute() && root.to_str().is_none());
        // The fake reports it as a directory: only the Unicode rule rejects it.
        let fixture = Fixture::with_directories(std::slice::from_ref(&root));

        let error = fixture.api.create_project("Cortex", &root).unwrap_err();

        assert_eq!(error.code(), "project.invalid_root");
        assert_eq!(error.category(), ErrorCategory::User);
        assert!(error.message().contains("not valid Unicode"));
        assert!(error.remediation().is_some());
        assert!(fixture.api.list_projects().unwrap().is_empty());
    }

    #[test]
    fn validates_the_name_before_the_root_and_persists_nothing() {
        let fixture = Fixture::new();

        let error = fixture
            .api
            .create_project("   ", &fixture.root.join("missing"))
            .unwrap_err();

        assert_eq!(error.code(), "validation.invalid_name");
        assert!(error.message().starts_with("name "));
        assert!(fixture.api.list_projects().unwrap().is_empty());
    }

    #[test]
    fn lists_projects_in_creation_order() {
        let second_root = std::env::temp_dir().join("Cortex Fixture second");
        let fixture = Fixture::with_directories(std::slice::from_ref(&second_root));
        let first = fixture.api.create_project("First", &fixture.root).unwrap();
        let second = fixture.api.create_project("Second", &second_root).unwrap();

        assert_eq!(fixture.api.list_projects().unwrap(), [first, second]);
    }
}
