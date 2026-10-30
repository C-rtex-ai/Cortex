use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, RuntimeId};
use cortex_domain::ports::{LogLevel, StoragePort};
use cortex_domain::verification::{DEFAULT_TIMEOUT_SECS, VerificationSpec};
use serde::{Deserialize, Serialize};

use crate::storage;

/// Storage key of the configuration record (`config.json` in the data directory).
pub const CONFIG_RECORD: &str = "config";
const CONFIG_SCHEMA_VERSION: u32 = 1;

const MAX_FILE_BYTES_RANGE: (u64, u64) = (64 * 1024, 1024 * 1024 * 1024);
const MAX_FILES_RANGE: (u32, u32) = (1, 20);
const MAX_ACTIVE_PROCESSES_RANGE: (u32, u32) = (1, 32);
const MAX_PARALLEL_TASKS_RANGE: (u32, u32) = (1, 32);
const ROUTER_TIMEOUT_RANGE: (u32, u32) = (100, 120_000);
/// Lowest port the MCP server may be given besides `0` (the privileged ports
/// are not for a per-user app).
const MCP_MIN_PORT: u16 = 1024;

/// Cortex configuration (Plan §6.6). Every field has a conservative default;
/// unknown fields are rejected so that typos are reported instead of ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CortexConfig {
    pub logging: LoggingConfig,
    pub resources: ResourcesConfig,
    pub orchestrator: OrchestratorConfig,
    pub mcp: McpConfig,
    /// How to reach each runtime on this machine, by runtime id. Runtime
    /// configuration, distinct from the per-Agent `config`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub runtimes: BTreeMap<String, RuntimeConfig>,
    /// The command each project's Tasks must pass to complete (ADR 0020).
    /// Absent by default: then every Task waits for a person's approval.
    #[serde(skip_serializing_if = "VerificationConfig::is_empty")]
    pub verification: VerificationConfig,
    /// The local model router Cortex launches (S13.1, ADR 0030). Absent by
    /// default: Automatic Decisions then falls back to the Default Model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub router: Option<RouterConfig>,
}

impl CortexConfig {
    /// The executable configured for `runtime_id`, if any.
    pub fn runtime_executable(&self, runtime_id: &str) -> Option<&Path> {
        self.runtimes.get(runtime_id)?.executable.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourcesConfig {
    /// Runtime process trees alive at once (Plan §13.5); a start above it is
    /// refused with `resource.limit_reached`.
    pub max_active_processes: u32,
}

impl Default for ResourcesConfig {
    fn default() -> Self {
        Self {
            max_active_processes: 6,
        }
    }
}

/// The Orchestrator (ADR 0011).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OrchestratorConfig {
    /// Tasks running at once, each on its own Agent (TODO 8.5); the others
    /// wait `READY`.
    pub max_parallel_tasks: u32,
    /// Tasks of one project running at once (ADR 0024); absent: only
    /// `max_parallel_tasks`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_parallel_tasks_per_project: Option<u32>,
    /// Tasks on one runtime running at once (ADR 0024); absent: only
    /// `max_parallel_tasks`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_parallel_tasks_per_runtime: Option<u32>,
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self {
            max_parallel_tasks: 2,
            max_parallel_tasks_per_project: None,
            max_parallel_tasks_per_runtime: None,
        }
    }
}

/// The MCP server the Core hosts for external clients (ADR 0008).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct McpConfig {
    /// Whether the composition root starts the MCP server. Turning it off
    /// also stops handing the Sessions their credential.
    pub enabled: bool,
    /// TCP port on `127.0.0.1`. `0` lets the system pick a free one (for
    /// tests); otherwise 1024 to 65535.
    pub port: u16,
    /// The HTTPS origin that reaches this Cortex from outside, such as a
    /// tunnel (`https://host[:port]`, no path; a final `/` is dropped). With it,
    /// the MCP server also accepts that `Host` and it is the base of the OAuth
    /// endpoints (ADR 0010); without it, only local clients reach the MCP.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            port: 47821,
            public_url: None,
        }
    }
}

/// Verification by evidence (ADR 0020), by project id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VerificationConfig {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, ProjectVerificationConfig>,
}

impl VerificationConfig {
    pub fn is_empty(&self) -> bool {
        self.projects.is_empty()
    }
}

/// One project's verification. Only `command` is required.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectVerificationConfig {
    /// argv: the executable, then its arguments. Never a shell string.
    pub command: Vec<String>,
    #[serde(default)]
    pub expected_exit_code: i32,
    #[serde(default = "default_verification_timeout")]
    pub timeout_secs: u32,
    /// Variables of the Cortex environment passed on besides the allow-list.
    #[serde(default)]
    pub env_allow: Vec<String>,
}

fn default_verification_timeout() -> u32 {
    DEFAULT_TIMEOUT_SECS
}

impl ProjectVerificationConfig {
    pub fn spec(&self) -> VerificationSpec {
        VerificationSpec {
            command: self.command.clone(),
            expected_exit_code: self.expected_exit_code,
            timeout_secs: self.timeout_secs,
            env_allow: self.env_allow.clone(),
        }
    }
}

/// KEV-4B served by `kev.serve` from a checkout of `jaredpalmer/kev` (S13.1):
/// Cortex runs `uv run --extra serve python -m kev.serve --run <run> --port
/// <port>` in `kev_dir` and asks it on `127.0.0.1`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouterConfig {
    /// Absolute path of the kev checkout.
    pub kev_dir: PathBuf,
    /// The checkpoint `kev.serve --run` loads: a Hub id or a local folder.
    #[serde(default = "default_kev_run")]
    pub run: String,
    #[serde(default = "default_kev_port")]
    pub port: u16,
    /// How long a Task waits for the router before the Default Model.
    #[serde(default = "default_router_timeout")]
    pub timeout_ms: u32,
    /// `KEV_DTYPE` for the server (`bf16` halves the memory on a CPU).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dtype: Option<String>,
    /// The `uv` executable; absent: found in `PATH`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uv: Option<PathBuf>,
}

fn default_kev_run() -> String {
    "jaredpalmer/kev-4b@v1.0".to_owned()
}

fn default_kev_port() -> u16 {
    8008
}

fn default_router_timeout() -> u32 {
    15_000
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuntimeConfig {
    /// Absolute path of the runtime's executable, used instead of a lookup
    /// in `PATH`, which a desktop app may see differently (Plan §47.4).
    pub executable: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingConfig {
    /// Least severe level written to the log.
    pub level: LogLevel,
    /// Size at which `cortex.log` is rotated.
    pub max_file_bytes: u64,
    /// Log files kept, including the active one.
    pub max_files: u32,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
            max_file_bytes: 5 * 1024 * 1024,
            max_files: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSource {
    File,
    CreatedWithDefaults,
}

impl ConfigSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::CreatedWithDefaults => "created_with_defaults",
        }
    }
}

#[derive(Debug)]
pub struct LoadedConfig {
    pub config: CortexConfig,
    pub source: ConfigSource,
}

/// Loads and validates the configuration record. When it does not exist, the
/// defaults are persisted so the operator has a file to edit. Every failure is
/// a `config.invalid` error naming the offending field and how to fix it.
pub fn load_or_create(
    storage: &dyn StoragePort,
    config_file: &Path,
    correlation_id: &CorrelationId,
) -> Result<LoadedConfig, CortexError> {
    let fields = match storage.read_record(CONFIG_RECORD, CONFIG_SCHEMA_VERSION, correlation_id) {
        Ok(Some(fields)) => fields,
        Ok(None) => {
            let config = CortexConfig::default();
            let fields = serde_json::to_value(&config).map_err(|error| {
                CortexError::new(
                    "config.serialize_failed",
                    ErrorCategory::Internal,
                    "The default configuration could not be serialized",
                    correlation_id,
                )
                .with_cause(error)
            })?;
            storage.write_record(
                CONFIG_RECORD,
                CONFIG_SCHEMA_VERSION,
                &fields,
                correlation_id,
            )?;
            return Ok(LoadedConfig {
                config,
                source: ConfigSource::CreatedWithDefaults,
            });
        }
        Err(error)
            if error.code() == storage::CORRUPT_RECORD
                || error.code() == storage::UNSUPPORTED_SCHEMA_VERSION =>
        {
            // The storage names the file first; the message names it once.
            let prefix = format!("{} ", config_file.display());
            let reason = error
                .message()
                .strip_prefix(&prefix)
                .map_or_else(|| error.message().to_owned(), |rest| format!("it {rest}"));
            return Err(invalid(config_file, &reason, None, correlation_id).with_cause(error));
        }
        Err(error) => return Err(error),
    };
    let mut config: CortexConfig = serde_path_to_error::deserialize(fields).map_err(|error| {
        let field = error.path().to_string();
        let reason = plain_reason(&error.inner().to_string());
        let field = (field != ".").then_some(field);
        invalid(config_file, &reason, field.as_deref(), correlation_id).with_cause(error)
    })?;
    validate(&mut config, config_file, correlation_id)?;
    Ok(LoadedConfig {
        config,
        source: ConfigSource::File,
    })
}

fn validate(
    config: &mut CortexConfig,
    config_file: &Path,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let logging = &config.logging;
    check_range(
        "logging.max_file_bytes",
        logging.max_file_bytes,
        MAX_FILE_BYTES_RANGE,
        config_file,
        correlation_id,
    )?;
    check_range(
        "logging.max_files",
        logging.max_files,
        MAX_FILES_RANGE,
        config_file,
        correlation_id,
    )?;
    check_range(
        "resources.max_active_processes",
        config.resources.max_active_processes,
        MAX_ACTIVE_PROCESSES_RANGE,
        config_file,
        correlation_id,
    )?;
    check_range(
        "orchestrator.max_parallel_tasks",
        config.orchestrator.max_parallel_tasks,
        MAX_PARALLEL_TASKS_RANGE,
        config_file,
        correlation_id,
    )?;
    for (field, value) in [
        (
            "orchestrator.max_parallel_tasks_per_project",
            config.orchestrator.max_parallel_tasks_per_project,
        ),
        (
            "orchestrator.max_parallel_tasks_per_runtime",
            config.orchestrator.max_parallel_tasks_per_runtime,
        ),
    ] {
        if let Some(value) = value {
            check_range(
                field,
                value,
                MAX_PARALLEL_TASKS_RANGE,
                config_file,
                correlation_id,
            )?;
        }
    }
    let port = config.mcp.port;
    if port != 0 && port < MCP_MIN_PORT {
        let reason = format!(
            "must be 0 (a free port chosen by the system) or between {MCP_MIN_PORT} and 65535 \
             (found {port})"
        );
        return Err(invalid(
            config_file,
            &reason,
            Some("mcp.port"),
            correlation_id,
        ));
    }
    if let Some(public_url) = config.mcp.public_url.take() {
        match parse_public_url(&public_url) {
            Ok(origin) => config.mcp.public_url = Some(origin),
            Err(reason) => {
                return Err(invalid(
                    config_file,
                    &reason,
                    Some("mcp.public_url"),
                    correlation_id,
                ));
            }
        }
    }
    for (runtime_id, runtime) in &config.runtimes {
        if let Err(rule) = RuntimeId::try_from(runtime_id.clone()) {
            let field = format!("runtimes.{runtime_id}");
            let reason = format!("a runtime id {rule}");
            return Err(invalid(config_file, &reason, Some(&field), correlation_id));
        }
        if runtime
            .executable
            .as_deref()
            .is_some_and(|executable| !executable.is_absolute())
        {
            let field = format!("runtimes.{runtime_id}.executable");
            return Err(invalid(
                config_file,
                "must be an absolute path",
                Some(&field),
                correlation_id,
            ));
        }
    }
    if let Some(router) = &config.router {
        let wrong = |field: &str, reason: &str| {
            Err(invalid(
                config_file,
                reason,
                Some(&format!("router.{field}")),
                correlation_id,
            ))
        };
        if !router.kev_dir.is_absolute() {
            return wrong("kev_dir", "must be an absolute path");
        }
        if router.uv.as_deref().is_some_and(|uv| !uv.is_absolute()) {
            return wrong("uv", "must be an absolute path");
        }
        if router.port < MCP_MIN_PORT {
            return wrong("port", "must be between 1024 and 65535");
        }
        if !(ROUTER_TIMEOUT_RANGE.0..=ROUTER_TIMEOUT_RANGE.1).contains(&router.timeout_ms) {
            return wrong("timeout_ms", "must be between 100 and 120000");
        }
        if router.run.trim().is_empty() {
            return wrong("run", "must name a checkpoint");
        }
        if router
            .dtype
            .as_deref()
            .is_some_and(|dtype| !["bf16", "fp16", "fp32"].contains(&dtype))
        {
            return wrong("dtype", "must be bf16, fp16 or fp32");
        }
    }
    for (project_id, entry) in &config.verification.projects {
        let valid_id = !project_id.is_empty()
            && project_id.len() <= 64
            && project_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !valid_id {
            let field = format!("verification.projects.{project_id}");
            return Err(invalid(
                config_file,
                "must be the id of a project (letters, digits, `-` and `_`)",
                Some(&field),
                correlation_id,
            ));
        }
        if let Some(problem) = entry.spec().problem() {
            let field = format!("verification.projects.{project_id}.{}", problem.field);
            return Err(invalid(
                config_file,
                &problem.reason,
                Some(&field),
                correlation_id,
            ));
        }
    }
    Ok(())
}

/// `https://host[:port]` and nothing else: no path, query, fragment or user
/// information. One final `/` is dropped. Returns the origin to keep, or what
/// is wrong with `value`.
fn parse_public_url(value: &str) -> Result<String, String> {
    let wrong = |problem: &str| {
        format!(
            "{problem}: it must be `https://host` or `https://host:port`, with no path, query \
             or fragment (found `{value}`)"
        )
    };
    let origin = value.strip_suffix('/').unwrap_or(value);
    let Some(authority) = origin.strip_prefix("https://") else {
        return Err(wrong("it does not start with `https://`"));
    };
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let label_ok = |label: &str| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    if host.is_empty() || !host.split('.').all(label_ok) {
        return Err(wrong("the host is missing or not a valid name"));
    }
    if let Some(port) = port {
        let valid = !port.is_empty()
            && port.len() <= 5
            && port.bytes().all(|byte| byte.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|port| port != 0);
        if !valid {
            return Err(wrong("the port must be a number from 1 to 65535"));
        }
    }
    // The canonical form clients compare the issuer and the resource with: a
    // lowercase host and no default port.
    let host = host.to_ascii_lowercase();
    Ok(match port.filter(|port| *port != "443") {
        Some(port) => format!("https://{host}:{port}"),
        None => format!("https://{host}"),
    })
}

fn check_range<T: PartialOrd + std::fmt::Display>(
    field: &str,
    value: T,
    (min, max): (T, T),
    config_file: &Path,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    if value < min || value > max {
        let reason = format!("must be between {min} and {max} (found {value})");
        return Err(invalid(config_file, &reason, Some(field), correlation_id));
    }
    Ok(())
}

/// The parser's wording of an unknown setting in words for a person
/// (QUAL-008); anything else as it is.
fn plain_reason(reason: &str) -> String {
    let Some(rest) = reason.strip_prefix("unknown field `") else {
        return reason.to_owned();
    };
    let Some((name, known)) = rest.split_once("`, expected ") else {
        return reason.to_owned();
    };
    let known = known
        .trim_start_matches("one of ")
        .trim_start_matches("a field ");
    format!("`{name}` is not a setting this version of Cortex knows (it reads {known})")
}

fn invalid(
    config_file: &Path,
    reason: &str,
    field: Option<&str>,
    correlation_id: &CorrelationId,
) -> CortexError {
    let file = config_file.display();
    let (message, remediation) = match field {
        Some(field) => (
            format!("Invalid configuration in {file}: `{field}`: {reason}"),
            format!("Correct `{field}` in {file}, or remove it to use its default value."),
        ),
        // Deleting the file would lose every other setting: Reset keeps it.
        None => (
            format!("Invalid configuration in {file}: {reason}"),
            format!(
                "Correct the file, or choose Reset configuration: Cortex keeps it as \
                 config.json.invalid and starts with default values."
            ),
        ),
    };
    CortexError::new(
        "config.invalid",
        ErrorCategory::User,
        message,
        correlation_id,
    )
    .with_remediation(remediation)
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;
    use std::fs;
    use std::sync::Arc;

    use cortex_domain::ports::IdPort;
    use serde_json::{Value, json};

    use super::*;
    use crate::filesystem::LocalFilesystem;
    use crate::storage::FileStorage;

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-config".to_owned()
        }
    }

    fn load(dir: &Path) -> Result<LoadedConfig, CortexError> {
        let storage = FileStorage::new(dir.to_path_buf(), Arc::new(LocalFilesystem));
        let config_file = storage.record_path(CONFIG_RECORD);
        load_or_create(&storage, &config_file, &CorrelationId::generate(&FixedId))
    }

    fn write_config(dir: &Path, contents: Value) {
        fs::write(dir.join("config.json"), contents.to_string()).unwrap();
    }

    #[test]
    fn missing_config_uses_and_persists_the_defaults() {
        let dir = tempfile::tempdir().unwrap();

        let loaded = load(dir.path()).unwrap();

        assert_eq!(loaded.source, ConfigSource::CreatedWithDefaults);
        assert_eq!(loaded.config, CortexConfig::default());
        let on_disk: Value =
            serde_json::from_slice(&fs::read(dir.path().join("config.json")).unwrap()).unwrap();
        assert_eq!(
            on_disk,
            json!({
                "schema_version": 1,
                "logging": {"level": "info", "max_file_bytes": 5_242_880, "max_files": 3},
                "resources": {"max_active_processes": 6},
                "orchestrator": {"max_parallel_tasks": 2},
                "mcp": {"enabled": true, "port": 47821}
            })
        );
        assert_eq!(load(dir.path()).unwrap().source, ConfigSource::File);
    }

    #[test]
    fn a_project_verification_takes_defaults_and_a_bad_one_names_its_field() {
        let dir = tempfile::tempdir().unwrap();
        write_config(
            dir.path(),
            json!({"schema_version": 1, "verification": {"projects": {
                "project-1": {"command": ["npm", "test"]}
            }}}),
        );
        let entry = &load(dir.path()).unwrap().config.verification.projects["project-1"];
        assert_eq!(entry.expected_exit_code, 0);
        assert_eq!(entry.timeout_secs, DEFAULT_TIMEOUT_SECS);
        assert!(entry.env_allow.is_empty());

        for (entry, field) in [
            (
                json!({"command": ["npm", "a|b"]}),
                "verification.projects.project-1.command[1]",
            ),
            (
                json!({"command": ["npm"], "timeout_secs": 0}),
                "verification.projects.project-1.timeout_secs",
            ),
            (
                json!({"command": ["npm"], "env_allow": ["NPM_TOKEN"]}),
                "verification.projects.project-1.env_allow[0]",
            ),
        ] {
            write_config(
                dir.path(),
                json!({"schema_version": 1, "verification": {"projects": {"project-1": entry}}}),
            );
            let error = load(dir.path()).unwrap_err();
            assert_eq!(error.code(), "config.invalid");
            assert!(error.message().contains(field), "{}", error.message());
        }
        write_config(
            dir.path(),
            json!({"schema_version": 1, "verification": {"projects": {"p": {"comand": ["npm"]}}}}),
        );
        assert_eq!(
            load(dir.path()).unwrap_err().code(),
            "config.invalid",
            "a typo is refused"
        );
    }

    #[test]
    fn valid_config_is_loaded_and_missing_fields_take_defaults() {
        let dir = tempfile::tempdir().unwrap();
        write_config(
            dir.path(),
            json!({"schema_version": 1, "logging": {"level": "debug"}}),
        );

        let loaded = load(dir.path()).unwrap();

        assert_eq!(loaded.source, ConfigSource::File);
        assert_eq!(loaded.config.logging.level, LogLevel::Debug);
        assert_eq!(loaded.config.logging.max_files, 3);
    }

    #[test]
    fn invalid_value_names_the_field_and_the_fix() {
        let dir = tempfile::tempdir().unwrap();
        write_config(
            dir.path(),
            json!({"schema_version": 1, "logging": {"level": "verbose"}}),
        );

        let error = load(dir.path()).unwrap_err();

        assert_eq!(error.code(), "config.invalid");
        assert_eq!(error.category(), ErrorCategory::User);
        assert!(
            error.message().contains("`logging.level`"),
            "{}",
            error.message()
        );
        assert!(error.message().contains("verbose"));
        assert!(error.remediation().unwrap().contains("`logging.level`"));
        assert!(error.source().is_some());
    }

    #[test]
    fn out_of_range_value_names_the_field_and_the_limits() {
        let dir = tempfile::tempdir().unwrap();
        write_config(
            dir.path(),
            json!({"schema_version": 1, "logging": {"max_files": 0}}),
        );

        let error = load(dir.path()).unwrap_err();

        assert_eq!(error.code(), "config.invalid");
        assert!(error.message().contains("`logging.max_files`"));
        assert!(error.message().contains("between 1 and 20 (found 0)"));
    }

    #[test]
    fn the_process_limit_is_read_and_must_be_between_1_and_32() {
        let dir = tempfile::tempdir().unwrap();
        write_config(
            dir.path(),
            json!({"schema_version": 1, "resources": {"max_active_processes": 2}}),
        );
        assert_eq!(
            load(dir.path())
                .unwrap()
                .config
                .resources
                .max_active_processes,
            2
        );

        for found in [0, 33] {
            write_config(
                dir.path(),
                json!({"schema_version": 1, "resources": {"max_active_processes": found}}),
            );
            let error = load(dir.path()).unwrap_err();
            assert_eq!(error.code(), "config.invalid");
            assert!(error.message().contains("`resources.max_active_processes`"));
            assert!(
                error
                    .message()
                    .contains(&format!("between 1 and 32 (found {found})")),
                "{}",
                error.message()
            );
        }

        write_config(
            dir.path(),
            json!({"schema_version": 1, "resources": {"max_processes": 2}}),
        );
        let unknown = load(dir.path()).unwrap_err();
        assert!(unknown.message().contains("max_processes"));
    }

    #[test]
    fn the_ceilings_per_project_and_per_runtime_are_optional_and_between_1_and_32() {
        let dir = tempfile::tempdir().unwrap();
        write_config(dir.path(), json!({"schema_version": 1}));
        let orchestrator = load(dir.path()).unwrap().config.orchestrator;
        assert_eq!(orchestrator.max_parallel_tasks_per_project, None);
        assert_eq!(orchestrator.max_parallel_tasks_per_runtime, None);

        write_config(
            dir.path(),
            json!({"schema_version": 1, "orchestrator": {
                "max_parallel_tasks": 4,
                "max_parallel_tasks_per_project": 2,
                "max_parallel_tasks_per_runtime": 1,
            }}),
        );
        let orchestrator = load(dir.path()).unwrap().config.orchestrator;
        assert_eq!(orchestrator.max_parallel_tasks_per_project, Some(2));
        assert_eq!(orchestrator.max_parallel_tasks_per_runtime, Some(1));

        for field in [
            "max_parallel_tasks_per_project",
            "max_parallel_tasks_per_runtime",
        ] {
            for found in [0, 33] {
                write_config(
                    dir.path(),
                    json!({"schema_version": 1, "orchestrator": {field: found}}),
                );
                let error = load(dir.path()).unwrap_err();
                assert_eq!(error.code(), "config.invalid");
                assert!(
                    error.message().contains(&format!("`orchestrator.{field}`"))
                        && error
                            .message()
                            .contains(&format!("between 1 and 32 (found {found})")),
                    "{}",
                    error.message()
                );
            }
        }
    }

    #[test]
    fn the_mcp_server_is_enabled_on_47821_unless_the_file_says_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        write_config(dir.path(), json!({"schema_version": 1}));
        let defaults = load(dir.path()).unwrap().config.mcp;
        assert_eq!(
            defaults,
            McpConfig {
                enabled: true,
                port: 47821,
                public_url: None
            }
        );

        write_config(
            dir.path(),
            json!({"schema_version": 1, "mcp": {"enabled": false}}),
        );
        let disabled = load(dir.path()).unwrap().config.mcp;
        assert_eq!(
            disabled,
            McpConfig {
                enabled: false,
                port: 47821,
                public_url: None
            }
        );
    }

    #[test]
    fn the_mcp_port_is_0_or_between_1024_and_65535() {
        let dir = tempfile::tempdir().unwrap();
        for accepted in [0, 1024, 47821, 65535] {
            write_config(
                dir.path(),
                json!({"schema_version": 1, "mcp": {"port": accepted}}),
            );
            assert_eq!(load(dir.path()).unwrap().config.mcp.port, accepted);
        }

        for refused in [1, 80, 1023, 65536, 70000] {
            write_config(
                dir.path(),
                json!({"schema_version": 1, "mcp": {"port": refused}}),
            );
            let error = load(dir.path()).unwrap_err();
            assert_eq!(error.code(), "config.invalid", "{refused}");
            assert!(
                error.message().contains("`mcp.port`"),
                "{}",
                error.message()
            );
        }
        write_config(
            dir.path(),
            json!({"schema_version": 1, "mcp": {"port": 80}}),
        );
        let message = load(dir.path()).unwrap_err().message().to_owned();
        assert!(
            message.contains("between 1024 and 65535 (found 80)"),
            "{message}"
        );

        write_config(
            dir.path(),
            json!({"schema_version": 1, "mcp": {"host": "0.0.0.0"}}),
        );
        let unknown = load(dir.path()).unwrap_err();
        assert!(unknown.message().contains("host"), "{}", unknown.message());
    }

    #[test]
    fn the_public_url_is_an_https_origin_kept_in_its_canonical_form() {
        let dir = tempfile::tempdir().unwrap();
        for (written, kept) in [
            (
                "https://abc123-47821.brs.devtunnels.ms",
                "https://abc123-47821.brs.devtunnels.ms",
            ),
            (
                "https://abc123-47821.brs.devtunnels.ms/",
                "https://abc123-47821.brs.devtunnels.ms",
            ),
            (
                "https://cortex.example.dev:8443",
                "https://cortex.example.dev:8443",
            ),
            // The canonical form: no default port, a lowercase host.
            (
                "https://cortex.example.dev:443/",
                "https://cortex.example.dev",
            ),
            (
                "https://Cortex-Tunnel.Example:8443",
                "https://cortex-tunnel.example:8443",
            ),
            ("https://localhost", "https://localhost"),
        ] {
            write_config(
                dir.path(),
                json!({"schema_version": 1, "mcp": {"public_url": written}}),
            );
            assert_eq!(
                load(dir.path()).unwrap().config.mcp.public_url.as_deref(),
                Some(kept),
                "{written}"
            );
        }

        write_config(dir.path(), json!({"schema_version": 1}));
        assert_eq!(load(dir.path()).unwrap().config.mcp.public_url, None);
    }

    #[test]
    fn anything_but_an_https_origin_is_a_config_error_naming_the_field() {
        let dir = tempfile::tempdir().unwrap();
        for refused in [
            "",
            "/",
            "http://cortex.example.dev",
            "cortex.example.dev",
            "HTTPS://cortex.example.dev",
            "https://",
            "https:///",
            "https://cortex.example.dev//",
            "https://cortex.example.dev/mcp",
            "https://cortex.example.dev/mcp/",
            "https://cortex.example.dev?x=1",
            "https://cortex.example.dev#frag",
            "https://user@cortex.example.dev",
            "https://user:pw@cortex.example.dev",
            "https://cortex.example.dev:",
            "https://cortex.example.dev:0",
            "https://cortex.example.dev:65536",
            "https://cortex.example.dev:80a",
            "https://cortex..example.dev",
            "https://.cortex.example.dev",
            "https://cortex.example.dev.",
            "https://-cortex.example.dev",
            "https://cortex example.dev",
            "https://[::1]",
            "https://cortex.example.dev\\mcp",
        ] {
            write_config(
                dir.path(),
                json!({"schema_version": 1, "mcp": {"public_url": refused}}),
            );

            let error = load(dir.path()).unwrap_err();

            assert_eq!(error.code(), "config.invalid", "{refused:?}");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(
                error.message().contains("`mcp.public_url`"),
                "{refused:?}: {}",
                error.message()
            );
            assert!(error.remediation().unwrap().contains("`mcp.public_url`"));
        }

        write_config(
            dir.path(),
            json!({"schema_version": 1, "mcp": {"public_url": 5}}),
        );
        let wrong_type = load(dir.path()).unwrap_err();
        assert!(wrong_type.message().contains("mcp.public_url"));
    }

    #[test]
    fn a_public_url_is_not_written_into_the_default_config() {
        let dir = tempfile::tempdir().unwrap();

        load(dir.path()).unwrap();

        let on_disk: Value =
            serde_json::from_slice(&fs::read(dir.path().join("config.json")).unwrap()).unwrap();
        assert!(on_disk["mcp"].get("public_url").is_none());
    }

    #[test]
    fn the_router_is_absent_by_default_and_a_configured_one_takes_its_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()).unwrap().config.router, None);
        let kev = dir.path().join("kev");
        write_config(
            dir.path(),
            json!({"schema_version": 1, "router": {"kev_dir": kev}}),
        );

        let router = load(dir.path()).unwrap().config.router.unwrap();

        assert_eq!(router.kev_dir, kev);
        assert_eq!(router.run, "jaredpalmer/kev-4b@v1.0");
        assert_eq!((router.port, router.timeout_ms), (8008, 15_000));
        assert_eq!((router.dtype, router.uv), (None, None));
    }

    #[test]
    fn a_bad_router_entry_names_its_field() {
        let dir = tempfile::tempdir().unwrap();
        let kev = dir.path().join("kev");
        for (router, field) in [
            (json!({"kev_dir": "relative/kev"}), "router.kev_dir"),
            (
                json!({"kev_dir": kev, "timeout_ms": 50}),
                "router.timeout_ms",
            ),
            (json!({"kev_dir": kev, "port": 80}), "router.port"),
            (json!({"kev_dir": kev, "dtype": "int4"}), "router.dtype"),
            (json!({"kev_dir": kev, "run": " "}), "router.run"),
            (json!({"kev_dir": kev, "model": "x"}), "model"),
        ] {
            write_config(dir.path(), json!({"schema_version": 1, "router": router}));
            let error = load(dir.path()).unwrap_err();
            assert_eq!(error.code(), "config.invalid");
            assert!(
                error.message().contains(field),
                "{field}: {}",
                error.message()
            );
        }
    }

    #[test]
    fn unknown_field_is_reported_instead_of_ignored() {
        let dir = tempfile::tempdir().unwrap();
        write_config(
            dir.path(),
            json!({"schema_version": 1, "logging": {"levle": "debug"}}),
        );

        let error = load(dir.path()).unwrap_err();

        assert_eq!(error.code(), "config.invalid");
        assert!(error.message().contains("levle"), "{}", error.message());
    }

    #[test]
    fn a_runtime_executable_is_read_by_runtime_id_and_must_be_absolute() {
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("Tools").join("runtime.exe");
        write_config(
            dir.path(),
            json!({"schema_version": 1, "runtimes": {"test-runtime": {"executable": executable}}}),
        );

        let config = load(dir.path()).unwrap().config;
        assert_eq!(
            config.runtime_executable("test-runtime"),
            Some(executable.as_path())
        );
        assert_eq!(config.runtime_executable("other"), None);

        write_config(
            dir.path(),
            json!({"schema_version": 1, "runtimes": {"test-runtime": {"executable": "runtime.exe"}}}),
        );
        let relative = load(dir.path()).unwrap_err();
        assert!(
            relative
                .message()
                .contains("`runtimes.test-runtime.executable`")
        );
        assert!(relative.message().contains("absolute"));

        write_config(
            dir.path(),
            json!({"schema_version": 1, "runtimes": {"Bad Id": {}}}),
        );
        let bad_id = load(dir.path()).unwrap_err();
        assert!(
            bad_id.message().contains("`runtimes.Bad Id`"),
            "{}",
            bad_id.message()
        );
    }

    /// QUAL-008: an unknown setting is said in words, with the known ones.
    #[test]
    fn an_unknown_setting_is_named_with_the_settings_cortex_reads() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("config.json"),
            json!({"schema_version": 1, "resorces": {}}).to_string(),
        )
        .unwrap();

        let error = load(dir.path()).unwrap_err();

        assert!(
            error
                .message()
                .contains("`resorces` is not a setting this version of Cortex knows (it reads "),
            "{}",
            error.message()
        );
        assert!(
            !error.message().contains("unknown field"),
            "{}",
            error.message()
        );
    }

    #[test]
    fn malformed_file_is_a_config_error_with_the_storage_cause() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config.json"), "{ not json").unwrap();

        let error = load(dir.path()).unwrap_err();

        assert_eq!(error.code(), "config.invalid");
        // QUAL-008: the path once, and a remedy that keeps the file.
        let file = dir.path().join("config.json").display().to_string();
        assert_eq!(
            error.message().matches(&file).count(),
            1,
            "{}",
            error.message()
        );
        assert!(
            error.message().contains(": it is not a valid record: "),
            "{}",
            error.message()
        );
        let remediation = error.remediation().unwrap();
        assert!(remediation.contains("Reset configuration"), "{remediation}");
        assert!(!remediation.contains("delete"), "{remediation}");
        let cause = error
            .source()
            .and_then(|source| source.downcast_ref::<CortexError>())
            .unwrap();
        assert_eq!(cause.code(), storage::CORRUPT_RECORD);
    }
}
