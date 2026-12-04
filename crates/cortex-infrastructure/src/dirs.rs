use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;

use crate::filesystem::LocalFilesystem;
use crate::workspaces::WorkspaceHistory;

/// Environment variable that overrides the data directory.
pub const DATA_DIR_ENV: &str = "CORTEX_DATA_DIR";

const APP_DIR_NAME: &str = "Cortex";
const LOGS_DIR_NAME: &str = "logs";
const SKILLS_DIR_NAME: &str = "skills";
const WORKTREES_DIR_NAME: &str = "worktrees";
const SNAPSHOTS_DIR_NAME: &str = "snapshots";
const WORKSPACE_DIR_NAME: &str = ".cortex";

/// Single source of the Cortex directory layout (Plan §6.4, §47.14). Everything
/// Cortex persists lives under one per-user data directory owned by a single
/// instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CortexDirs {
    data_dir: PathBuf,
    source: DataDirSource,
    remembered_skipped: Option<String>,
}

/// Where the data directory came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataDirSource {
    Explicit,
    Environment,
    /// The workspace the user switched to last (ADR 0017).
    Remembered,
    Default,
}

impl DataDirSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::Environment => "environment",
            Self::Remembered => "remembered",
            Self::Default => "default",
        }
    }
}

impl CortexDirs {
    /// Resolves the data directory, in order: `explicit`, then
    /// `CORTEX_DATA_DIR`, then the workspace the user switched to last (kept
    /// in the default directory, ADR 0017), then the per-user default
    /// (`%LOCALAPPDATA%\Cortex` on Windows). A remembered workspace that is
    /// not an existing folder, or a history that cannot be read, leaves the
    /// default in place: see [`CortexDirs::remembered_skipped`].
    pub fn discover(
        explicit: Option<PathBuf>,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        Self::resolve(
            explicit,
            |name| std::env::var_os(name),
            |default_dir| {
                WorkspaceHistory::new(default_dir.to_path_buf(), Arc::new(LocalFilesystem))
                    .recent(correlation_id)
                    .map(|recent| recent.into_iter().next())
            },
            correlation_id,
        )
    }

    /// The per-user default data directory, which also keeps the workspace
    /// history.
    pub fn default_data_dir(correlation_id: &CorrelationId) -> Result<PathBuf, CortexError> {
        Ok(default_base_dir(&|name| std::env::var_os(name), correlation_id)?.join(APP_DIR_NAME))
    }

    /// The data directory of the workspace in `folder`: its `.cortex` folder,
    /// so the files Cortex writes stay out of the folder itself. A path that
    /// already names a `.cortex` folder is that data directory.
    pub fn workspace_data_dir(folder: &Path) -> PathBuf {
        let named_cortex = folder
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case(WORKSPACE_DIR_NAME));
        if named_cortex {
            folder.to_path_buf()
        } else {
            folder.join(WORKSPACE_DIR_NAME)
        }
    }

    fn resolve(
        explicit: Option<PathBuf>,
        env: impl Fn(&str) -> Option<OsString>,
        remembered: impl FnOnce(&Path) -> Result<Option<PathBuf>, CortexError>,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        let mut remembered_skipped = None;
        let (data_dir, source) = match (explicit, env(DATA_DIR_ENV)) {
            (Some(path), _) => (path, DataDirSource::Explicit),
            (None, Some(value)) => (PathBuf::from(value), DataDirSource::Environment),
            (None, None) => {
                let default_dir = default_base_dir(&env, correlation_id)?.join(APP_DIR_NAME);
                match remembered(&default_dir) {
                    Ok(Some(path)) if path.is_absolute() && path.is_dir() => {
                        (path, DataDirSource::Remembered)
                    }
                    Ok(Some(path)) => {
                        remembered_skipped =
                            Some(format!("{} is not an existing folder", path.display()));
                        (default_dir, DataDirSource::Default)
                    }
                    Ok(None) => (default_dir, DataDirSource::Default),
                    Err(error) => {
                        remembered_skipped = Some(error.message().to_owned());
                        (default_dir, DataDirSource::Default)
                    }
                }
            }
        };
        let origin = match source {
            DataDirSource::Explicit => "the explicit data directory",
            DataDirSource::Environment => DATA_DIR_ENV,
            DataDirSource::Remembered | DataDirSource::Default => "the default data directory",
        };
        if !data_dir.is_absolute() {
            return Err(CortexError::new(
                "dirs.invalid_data_dir",
                ErrorCategory::User,
                format!(
                    "{origin} must be an absolute path (got \"{}\")",
                    data_dir.display()
                ),
                correlation_id,
            )
            .with_remediation(format!(
                "Set {DATA_DIR_ENV} to an absolute path, e.g. C:\\Users\\<you>\\AppData\\Local\\Cortex, or unset it to use the default."
            )));
        }
        Ok(Self {
            data_dir,
            source,
            remembered_skipped,
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn source(&self) -> DataDirSource {
        self.source
    }

    /// Why the remembered workspace was not opened, when there was one.
    pub fn remembered_skipped(&self) -> Option<&str> {
        self.remembered_skipped.as_deref()
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join(LOGS_DIR_NAME)
    }

    /// The global skills (ADR 0014), one folder per skill.
    pub fn skills_dir(&self) -> PathBuf {
        self.data_dir.join(SKILLS_DIR_NAME)
    }

    /// The snapshots of the projects' folders (ADR 0043), one folder per project.
    pub fn snapshots_dir(&self) -> PathBuf {
        self.data_dir.join(SNAPSHOTS_DIR_NAME)
    }

    /// The worktrees of isolated Tasks (ADR 0027), one folder per Task.
    pub fn worktrees_dir(&self) -> PathBuf {
        self.data_dir.join(WORKTREES_DIR_NAME)
    }
}

#[cfg(windows)]
fn default_base_dir(
    env: &impl Fn(&str) -> Option<OsString>,
    correlation_id: &CorrelationId,
) -> Result<PathBuf, CortexError> {
    env("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| unresolved("%LOCALAPPDATA% is not set", correlation_id))
}

#[cfg(not(windows))]
fn default_base_dir(
    env: &impl Fn(&str) -> Option<OsString>,
    correlation_id: &CorrelationId,
) -> Result<PathBuf, CortexError> {
    env("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or_else(|| unresolved("neither $XDG_DATA_HOME nor $HOME is set", correlation_id))
}

fn unresolved(reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "dirs.unresolved",
        ErrorCategory::Integration,
        format!("Cannot determine the Cortex data directory: {reason}"),
        correlation_id,
    )
    .with_remediation(format!(
        "Set {DATA_DIR_ENV} to an absolute, user-writable directory."
    ))
}

#[cfg(test)]
mod tests {
    use cortex_domain::ports::IdPort;

    use super::*;

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-dirs".to_owned()
        }
    }

    fn env_with(
        vars: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    }

    fn resolve(
        explicit: Option<&str>,
        vars: &'static [(&'static str, &'static str)],
    ) -> Result<CortexDirs, CortexError> {
        resolve_remembering(explicit, vars, Ok(None))
    }

    fn resolve_remembering(
        explicit: Option<&str>,
        vars: &'static [(&'static str, &'static str)],
        remembered: Result<Option<PathBuf>, CortexError>,
    ) -> Result<CortexDirs, CortexError> {
        CortexDirs::resolve(
            explicit.map(PathBuf::from),
            env_with(vars),
            |_| remembered,
            &CorrelationId::generate(&FixedId),
        )
    }

    /// A default base directory on every platform.
    const DEFAULT_BASE: &[(&str, &str)] = &[
        ("LOCALAPPDATA", r"C:\Users\me\AppData\Local"),
        ("XDG_DATA_HOME", "/home/me/.local/share"),
    ];

    #[cfg(windows)]
    #[test]
    fn resolves_in_order_explicit_then_env_then_local_app_data() {
        let vars = &[
            (DATA_DIR_ENV, r"D:\Cortex Env"),
            ("LOCALAPPDATA", r"C:\Users\me\AppData\Local"),
        ];

        let explicit = resolve(Some(r"E:\My Cortex"), vars).unwrap();
        assert_eq!(explicit.data_dir(), Path::new(r"E:\My Cortex"));
        assert_eq!(explicit.logs_dir(), Path::new(r"E:\My Cortex\logs"));

        let from_env = resolve(None, vars).unwrap();
        assert_eq!(from_env.data_dir(), Path::new(r"D:\Cortex Env"));

        let default = resolve(None, &[("LOCALAPPDATA", r"C:\Users\me\AppData\Local")]).unwrap();
        assert_eq!(
            default.data_dir(),
            Path::new(r"C:\Users\me\AppData\Local\Cortex")
        );
    }

    #[test]
    fn the_remembered_workspace_comes_after_the_environment_and_before_the_default() {
        let workspace = tempfile::tempdir().unwrap();
        let remembered = || Ok(Some(workspace.path().to_path_buf()));

        let dirs = resolve_remembering(None, DEFAULT_BASE, remembered()).unwrap();
        assert_eq!(dirs.data_dir(), workspace.path());
        assert_eq!(dirs.source(), DataDirSource::Remembered);
        assert_eq!(dirs.remembered_skipped(), None);

        let env = &[(DATA_DIR_ENV, r"D:\Cortex Env"), ("XDG_DATA_HOME", "/x")];
        let pinned = resolve_remembering(None, env, remembered()).unwrap();
        assert_eq!(pinned.source(), DataDirSource::Environment);

        let default = resolve_remembering(None, DEFAULT_BASE, Ok(None)).unwrap();
        assert_eq!(default.source(), DataDirSource::Default);
        assert!(default.data_dir().ends_with(APP_DIR_NAME));
        assert_eq!(default.remembered_skipped(), None);
    }

    #[test]
    fn a_remembered_workspace_that_cannot_be_opened_leaves_the_default_and_says_why() {
        let gone = std::env::temp_dir().join("cortex-workspace-that-does-not-exist");
        let dirs = resolve_remembering(None, DEFAULT_BASE, Ok(Some(gone.clone()))).unwrap();
        assert_eq!(dirs.source(), DataDirSource::Default);
        assert!(dirs.data_dir().ends_with(APP_DIR_NAME));
        assert!(
            dirs.remembered_skipped()
                .unwrap()
                .contains(&gone.display().to_string())
        );

        let relative = resolve_remembering(None, DEFAULT_BASE, Ok(Some("rel".into()))).unwrap();
        assert_eq!(relative.source(), DataDirSource::Default);

        let unreadable = CortexError::new(
            "storage.corrupt_record",
            ErrorCategory::Integration,
            "workspaces.json is not a valid record",
            &CorrelationId::generate(&FixedId),
        );
        let dirs = resolve_remembering(None, DEFAULT_BASE, Err(unreadable)).unwrap();
        assert_eq!(dirs.source(), DataDirSource::Default);
        assert_eq!(
            dirs.remembered_skipped(),
            Some("workspaces.json is not a valid record")
        );
    }

    #[test]
    fn a_workspace_folder_keeps_its_files_in_a_cortex_folder() {
        let folder = Path::new("workspace-folder");

        assert_eq!(
            CortexDirs::workspace_data_dir(folder),
            folder.join(".cortex")
        );
        assert_eq!(
            CortexDirs::workspace_data_dir(&folder.join(".cortex")),
            folder.join(".cortex")
        );
    }

    #[test]
    fn rejects_a_relative_data_directory() {
        let error = resolve(None, &[(DATA_DIR_ENV, r"relative\cortex")]).unwrap_err();

        assert_eq!(error.code(), "dirs.invalid_data_dir");
        assert_eq!(error.category(), ErrorCategory::User);
        assert!(error.message().contains(DATA_DIR_ENV));
        assert!(error.remediation().unwrap().contains(DATA_DIR_ENV));
    }

    #[test]
    fn reports_when_no_default_location_exists() {
        let error = resolve(None, &[]).unwrap_err();

        assert_eq!(error.code(), "dirs.unresolved");
        assert!(error.remediation().unwrap().contains(DATA_DIR_ENV));
    }
}
