use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;

/// Environment variable that overrides the data directory.
pub const DATA_DIR_ENV: &str = "CORTEX_DATA_DIR";

const APP_DIR_NAME: &str = "Cortex";
const LOGS_DIR_NAME: &str = "logs";
const SKILLS_DIR_NAME: &str = "skills";

/// Single source of the Cortex directory layout (Plan §6.4, §47.14). Everything
/// Cortex persists lives under one per-user data directory owned by a single
/// instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CortexDirs {
    data_dir: PathBuf,
}

impl CortexDirs {
    /// Resolves the data directory, in order: `explicit`, then
    /// `CORTEX_DATA_DIR`, then the per-user default (`%LOCALAPPDATA%\Cortex`
    /// on Windows).
    pub fn discover(
        explicit: Option<PathBuf>,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        Self::resolve(explicit, |name| std::env::var_os(name), correlation_id)
    }

    fn resolve(
        explicit: Option<PathBuf>,
        env: impl Fn(&str) -> Option<OsString>,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        let (data_dir, origin) = match (explicit, env(DATA_DIR_ENV)) {
            (Some(path), _) => (path, "the explicit data directory"),
            (None, Some(value)) => (PathBuf::from(value), DATA_DIR_ENV),
            (None, None) => (
                default_base_dir(&env, correlation_id)?.join(APP_DIR_NAME),
                "the default data directory",
            ),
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
        Ok(Self { data_dir })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join(LOGS_DIR_NAME)
    }

    /// The global skills (ADR 0014), one folder per skill.
    pub fn skills_dir(&self) -> PathBuf {
        self.data_dir.join(SKILLS_DIR_NAME)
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
        CortexDirs::resolve(
            explicit.map(PathBuf::from),
            env_with(vars),
            &CorrelationId::generate(&FixedId),
        )
    }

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
