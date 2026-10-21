//! What a project's verification launches (ADR 0020): the executable found in
//! `PATH`, the batch-file layer for `.cmd` and `.bat`, and the environment
//! of the allow-list. The process is launched by the Process Manager like any
//! other; this only prepares it.

use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{PreparedCommand, VerificationCommandPort};
use cortex_domain::process::EnvVar;
use cortex_domain::secret::Secret;
use cortex_domain::setup::ExecutableLocator;
use cortex_domain::verification::{VerificationSpec, is_secret_name};

use crate::windows_cmd;

/// Copied from the Cortex environment when present (ADR 0020, Decisão 4):
/// each one is needed by common build and test tools, and none names a
/// secret. Everything else stays out unless a project names it in
/// `env_allow`.
pub const COPIED_VARIABLES: [&str; 17] = [
    "SystemRoot",
    "windir",
    "SystemDrive",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
];

/// Toolchain homes copied when the user set them: the tool does not find its
/// installation without them.
pub const TOOLCHAIN_VARIABLES: [&str; 5] =
    ["CARGO_HOME", "RUSTUP_HOME", "JAVA_HOME", "GOPATH", "GOROOT"];

/// Set by Cortex instead of copied: the extensions children resolve with.
const FIXED_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";
/// The kinds of file a verification runs, in the order of [`FIXED_PATHEXT`].
const RUNNABLE_EXTENSIONS: [&str; 4] = ["com", "exe", "bat", "cmd"];

/// Prepares verifications with the directories of `locator`, the same ones
/// the runtimes are found in.
pub struct SystemVerificationCommands {
    locator: Arc<dyn ExecutableLocator>,
}

impl SystemVerificationCommands {
    pub fn new(locator: Arc<dyn ExecutableLocator>) -> Self {
        Self { locator }
    }
}

impl VerificationCommandPort for SystemVerificationCommands {
    fn prepare(
        &self,
        spec: &VerificationSpec,
        working_dir: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<PreparedCommand, CortexError> {
        let not_run = |reason: String| not_run(reason, correlation_id);
        if !working_dir.is_dir() {
            return Err(not_run(format!(
                "the project folder {} does not exist",
                working_dir.display()
            )));
        }
        let name = spec
            .command
            .first()
            .ok_or_else(|| not_run("the command is empty".to_owned()))?;
        let search = self.locator.search_path();
        let executable = resolve(name, working_dir, &search).map_err(not_run)?;
        let arguments = spec.command[1..].to_vec();
        let interpreter = windows_cmd::system_cmd().ok();
        let environment = environment(spec, &search, interpreter.as_deref());
        if windows_cmd::is_batch_file(&executable) {
            let interpreter = interpreter.ok_or_else(|| {
                not_run("the system's cmd.exe, which runs batch files, was not found".to_owned())
            })?;
            let line = windows_cmd::command_line(&executable, &arguments).map_err(not_run)?;
            return Ok(PreparedCommand {
                executable: interpreter,
                args: Vec::new(),
                raw_arguments: Some(line),
                environment,
            });
        }
        Ok(PreparedCommand {
            executable,
            args: arguments,
            raw_arguments: None,
            environment,
        })
    }

    fn secret_values(&self) -> Vec<Secret> {
        env::vars_os()
            .filter(|(name, _)| name.to_str().is_some_and(is_secret_name))
            .filter_map(|(_, value)| value.into_string().ok())
            .filter(|value| value.chars().count() >= 8)
            .map(Secret::new)
            .collect()
    }
}

/// The file `name` names: an absolute path, a path inside the project, or a
/// name looked up in `search`, directory by directory, as written when it has
/// a runnable extension, else with each extension in order (so an `.exe`
/// wins over a `.cmd` of the same name). The project folder itself is not
/// searched for a bare name, so a repository cannot plant `npm.cmd`.
fn resolve(name: &str, working_dir: &Path, search: &[PathBuf]) -> Result<PathBuf, String> {
    let path = Path::new(name);
    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase);
    if let Some(extension) = &extension
        && !RUNNABLE_EXTENSIONS.contains(&extension.as_str())
        && path.components().count() > 1
    {
        return Err(format!(
            "`{name}` is a .{extension} file; a verification runs .exe, .com, .cmd and .bat files"
        ));
    }
    let candidates = |base: PathBuf| -> Vec<PathBuf> {
        match &extension {
            Some(extension) if RUNNABLE_EXTENSIONS.contains(&extension.as_str()) => vec![base],
            _ => RUNNABLE_EXTENSIONS
                .iter()
                .map(|extension| {
                    let mut with = base.clone().into_os_string();
                    with.push(".");
                    with.push(extension);
                    PathBuf::from(with)
                })
                .collect(),
        }
    };
    let found = if path.is_absolute() {
        candidates(path.to_path_buf())
            .into_iter()
            .find(|c| c.is_file())
    } else if path.components().count() > 1 {
        candidates(working_dir.join(path))
            .into_iter()
            .find(|c| c.is_file())
    } else {
        search
            .iter()
            .flat_map(|dir| candidates(dir.join(name)))
            .find(|candidate| candidate.is_file())
    };
    found.ok_or_else(|| {
        format!(
            "`{name}` was not found (looked in PATH with the extensions .com, .exe, .bat, .cmd)"
        )
    })
}

/// Everything the verification's process gets (ADR 0020, Decisão 4): the
/// copied variables, the toolchain homes, `PATH` from `search`, `ComSpec`
/// and `PATHEXT` fixed by Cortex, `CI` and `NO_COLOR`, and the project's
/// `env_allow`. Nothing of Cortex itself, its MCP credential included.
fn environment(
    spec: &VerificationSpec,
    search: &[PathBuf],
    interpreter: Option<&Path>,
) -> Vec<EnvVar> {
    let mut environment: Vec<EnvVar> = Vec::new();
    let mut add = |name: &str, value: String| {
        if value.contains('\0')
            || environment
                .iter()
                .any(|var| var.name.eq_ignore_ascii_case(name))
        {
            return;
        }
        environment.push(EnvVar {
            name: name.to_owned(),
            value: Secret::new(value),
        });
    };
    for name in COPIED_VARIABLES.iter().chain(&TOOLCHAIN_VARIABLES) {
        if let Some(value) = env::var_os(name).and_then(|value| value.into_string().ok()) {
            add(name, value);
        }
    }
    let path: Vec<String> = search
        .iter()
        .filter_map(|dir| dir.to_str())
        .filter(|dir| !dir.contains(';'))
        .map(str::to_owned)
        .collect();
    add("PATH", path.join(";"));
    if let Some(interpreter) = interpreter.and_then(Path::to_str) {
        add("ComSpec", interpreter.to_owned());
    }
    add("PATHEXT", FIXED_PATHEXT.to_owned());
    add("CI", "true".to_owned());
    add("NO_COLOR", "1".to_owned());
    for name in &spec.env_allow {
        if let Some(value) = env::var_os(name).and_then(|value| value.into_string().ok()) {
            add(name, value);
        }
    }
    environment
}

fn not_run(reason: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "verification.not_run",
        ErrorCategory::User,
        format!("The verification could not run: {reason}"),
        correlation_id,
    )
    .with_remediation(
        "Fix verification.projects in config.json (or install the tool), restart Cortex, then retry the task.",
    )
}

#[cfg(test)]
mod tests {
    use std::fs;

    use cortex_domain::testing::SequentialIds;

    use super::*;

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn spec(command: &[&str]) -> VerificationSpec {
        VerificationSpec {
            command: command.iter().map(|part| (*part).to_owned()).collect(),
            expected_exit_code: 0,
            timeout_secs: 60,
            env_allow: Vec::new(),
        }
    }

    #[test]
    fn a_bare_name_is_found_in_path_preferring_an_exe_and_ignoring_extensionless_scripts() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        fs::write(first.path().join("npm"), "#!/bin/sh").unwrap();
        fs::write(first.path().join("npm.cmd"), "@echo off").unwrap();
        fs::write(second.path().join("tool.exe"), "").unwrap();
        fs::write(second.path().join("tool.cmd"), "").unwrap();
        fs::write(project.path().join("planted.cmd"), "").unwrap();
        let search = vec![first.path().to_path_buf(), second.path().to_path_buf()];

        assert_eq!(
            resolve("npm", project.path(), &search).unwrap(),
            first.path().join("npm.cmd")
        );
        assert_eq!(
            resolve("tool", project.path(), &search).unwrap(),
            second.path().join("tool.exe")
        );
        assert_eq!(
            resolve("tool.cmd", project.path(), &search).unwrap(),
            second.path().join("tool.cmd")
        );
        assert!(
            resolve("planted", project.path(), &search).is_err(),
            "the project folder is not searched for a bare name"
        );
        assert!(
            resolve("planted.cmd", project.path(), &[project.path().join("x")])
                .unwrap_err()
                .contains("was not found")
        );
        assert_eq!(
            resolve(".\\planted.cmd", project.path(), &search).unwrap(),
            project.path().join(".\\planted.cmd")
        );
        assert!(resolve("C:\\tools\\run.ps1", project.path(), &search).is_err());
    }

    #[test]
    fn the_environment_is_the_allow_list_only() {
        let search = vec![PathBuf::from("C:\\bin"), PathBuf::from("C:\\other")];
        let environment = environment(
            &VerificationSpec {
                env_allow: vec!["PATH".to_owned()],
                ..spec(&["npm"])
            },
            &search,
            Some(Path::new("C:\\Windows\\System32\\cmd.exe")),
        );
        let names: Vec<&str> = environment.iter().map(|var| var.name.as_str()).collect();
        let value = |name: &str| {
            environment
                .iter()
                .find(|var| var.name == name)
                .map(|var| var.value.expose().to_owned())
        };
        assert_eq!(
            value("PATH").as_deref(),
            Some("C:\\bin;C:\\other"),
            "PATH comes from the search, once"
        );
        assert_eq!(value("PATHEXT").as_deref(), Some(FIXED_PATHEXT));
        assert_eq!(
            value("ComSpec").as_deref(),
            Some("C:\\Windows\\System32\\cmd.exe")
        );
        assert_eq!(value("CI").as_deref(), Some("true"));
        assert_eq!(value("NO_COLOR").as_deref(), Some("1"));
        let allowed: Vec<&str> = COPIED_VARIABLES
            .iter()
            .chain(&TOOLCHAIN_VARIABLES)
            .copied()
            .chain(["PATH", "PATHEXT", "ComSpec", "CI", "NO_COLOR"])
            .collect();
        for name in &names {
            assert!(
                allowed.iter().any(|a| a.eq_ignore_ascii_case(name)),
                "{name} is not on the list"
            );
        }
        assert!(!names.iter().any(|name| name.starts_with("CORTEX_")));
    }

    #[cfg(windows)]
    #[test]
    fn a_batch_file_is_prepared_through_the_system_cmd_with_a_raw_line() {
        let dir = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("check.cmd"), "@exit /b 0").unwrap();
        let commands =
            SystemVerificationCommands::new(Arc::new(Fixed(vec![dir.path().to_path_buf()])));
        let prepared = commands
            .prepare(&spec(&["check", "a b"]), project.path(), &cid())
            .unwrap();
        assert!(prepared.executable.ends_with("cmd.exe"));
        assert!(prepared.args.is_empty());
        let line = prepared.raw_arguments.unwrap();
        assert!(line.starts_with("/d /v:off /s /c \"\""), "{line}");
        assert!(line.ends_with(" \"a b\"\""), "{line}");

        let missing = commands
            .prepare(&spec(&["nothing-here"]), project.path(), &cid())
            .unwrap_err();
        assert_eq!(missing.code(), "verification.not_run");
        let gone = commands
            .prepare(&spec(&["check"]), &project.path().join("gone"), &cid())
            .unwrap_err();
        assert!(
            gone.message().contains("does not exist"),
            "{}",
            gone.message()
        );
    }

    struct Fixed(Vec<PathBuf>);

    impl ExecutableLocator for Fixed {
        fn search_path(&self) -> Vec<PathBuf> {
            self.0.clone()
        }

        fn known_folder(&self, _folder: cortex_domain::setup::KnownFolder) -> Option<PathBuf> {
            None
        }
    }
}
