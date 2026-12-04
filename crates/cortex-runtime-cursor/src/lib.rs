//! Runtime adapter for Cursor Agent (ADR 0049): the only place that knows how
//! the `agent` CLI is laid out on Windows, its flags and its stream-json
//! events. The Core sees an `AgentRuntime`; every process is launched and ended
//! by the Process Manager through `ProcessPort`, never by this crate.
//!
//! Protocol, verified against Cursor Agent 2026.10.22-27dcf5f. The runtime is
//! `ProcessStrategy::PerTurn`: each input is one `agent -p` run.
//! - the CLI is `versions\<YYYY.MM.DD-commit>\node.exe index.js` under its
//!   install folder; the `agent.cmd` launchers that pick the newest version
//!   need a shell, which Cortex never uses (Plan §47.5), so the adapter picks
//!   it itself and runs that `node.exe` with the script as first argument;
//! - readiness: `--version` (no model call), run once by `start`; its first
//!   line is the CLI's version, kept for `identity().cli_version`;
//! - a turn: `-p --trust --mode ask --output-format stream-json [--model <m>]
//!   [--resume <id>]`, in the Project root, the prompt as the whole stdin,
//!   which is closed once written. `--mode ask` is read-only: in its default
//!   mode Cursor writes files without asking, so until Cortex has its
//!   Permission System (V2) the agent neither edits nor runs commands.
//!   `--trust` stands for the trust the person gave by starting an agent in
//!   the Project: without it a folder Cursor was never told to trust fails the
//!   turn at once;
//! - the conversation is Cursor's session: `system/init` gives its id, and the
//!   next turn resumes it with `--resume`. An id with any character but
//!   `[A-Za-z0-9-]`, or starting with `-`, is not trusted as an argument and
//!   is ignored;
//! - output: one JSON event per stdout line. `assistant` carries the text of a
//!   message, which is the output for the user; `tool_call` reports a call when
//!   it starts and when it completes (`<kind>ToolCall` with `args` and a
//!   `result` of `success`, `rejected` or `error`); `result` ends the turn
//!   (`is_error`, `result`) and counts its tokens (`usage`), with no cost.
//!   A line that is not protocol JSON and every stderr line (its colours
//!   removed) pass through as `Output`;
//! - a turn's process still alive 10 s after its `result` is ended;
//! - interrupt and stop end the turn's process tree: its stdin is already
//!   closed, so there is nothing cooperative left to ask;
//! - usage (ADR 0047): the `result`'s tokens, reported just before the turn's
//!   `TurnEnded`; Cursor gives no cost, so the cost is unknown.
//!
//! A turn ends when its process is gone, with one `TurnEnded`: completed when
//! its `result` said so, interrupted if `interrupt` ended it, else a runtime
//! error with what the `result` said, else a failure for the process exiting
//! without a result.
//!
//! No `setup()` (ADR 0015): its checks run the executable with fixed
//! arguments, and the executable here is `node.exe`, whose `--version` is
//! Node's. `health` still says whether and where the CLI is installed.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use cortex_domain::agent::{AgentConfig, AgentRole, InteractionMode};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, ProcessId, RuntimeId};
use cortex_domain::ports::{ProcessHandle, ProcessObserver, ProcessPort};
use cortex_domain::process::{
    EnvVar, OutputStream, ProcessExit, ProcessIo, ProcessOwner, ProcessSpec,
};
use cortex_domain::runtime::{
    AgentRuntime, HealthReport, ModelOptions, ModelSupport, ORCHESTRATOR_CHARTER, ProcessStrategy,
    RUNTIME_CONTRACT_VERSION, RuntimeCapabilities, RuntimeEvent, RuntimeEventSink, RuntimeIdentity,
    RuntimeSession, RuntimeStartRequest, TurnFailure, TurnFailureKind, TurnOutcome, TurnUsage,
    turn_in_progress, yolo_requested,
};
use cortex_domain::setup::{
    EnvironmentLocator, ExecutableLocator, KnownFolder, RuntimeSetup, in_known_folder, strip_ansi,
};
use cortex_domain::terminal_session::{TerminalCli, start_terminal_session};
use cortex_domain::work::{RuntimeActivity, ToolDetail, ToolKind};
use serde_json::{Value, json};

pub const RUNTIME_ID: &str = "cursor";
/// The Node.js each version of the CLI ships, and the CLI's script beside it.
const NODE: &str = "node.exe";
const SCRIPT: &str = "index.js";
/// The install folder under `%LOCALAPPDATA%`, and its versions.
const INSTALL_FOLDER: &str = "cursor-agent";
const VERSIONS: &str = "versions";
/// What the installer puts in the install folder, which a `PATH` entry names.
const LAUNCHERS: [&str; 2] = ["agent.cmd", "cursor-agent.cmd"];
/// Every process of this runtime has its stdin closed from the start, so there
/// is nothing cooperative to wait for: the grace only lets one that is already
/// exiting finish.
const END_GRACE: Duration = Duration::from_millis(200);
/// How long a turn's process may outlive its `result`.
const EXIT_WATCHDOG: Duration = Duration::from_secs(10);
/// How long `stop` waits for the end of the run it cut to be reported.
const REPORT_TIMEOUT: Duration = Duration::from_secs(5);
/// What the user sees, and the failure says, for a turn ended by an interrupt.
const TURN_INTERRUPTED: &str = "Turn interrupted.";
const TURN_STOPPED: &str = "The agent was stopped during the turn.";
/// The only Agent config key this runtime understands.
const MODEL_KEY: &str = "model";
/// Characters of the last line kept to explain a failure.
const MAX_LINE_CHARS: usize = 300;
const MAX_SESSION_ID_CHARS: usize = 128;
/// Tool calls of one turn whose start is remembered, to report each once. A
/// turn past it stops reporting new calls instead of repeating known ones.
const MAX_TRACKED_CALLS: usize = 1024;
const RESTART_REMEDIATION: &str = "Start the agent again.";
const CHECK_REMEDIATION: &str = "Run `agent --version` in a terminal to check that Cursor Agent starts, then start the agent again.";
const PATH_REMEDIATION: &str = "Install Cursor Agent in a folder whose path has only valid Unicode characters, then start the agent again.";

pub struct CursorRuntime {
    runtime_id: RuntimeId,
    executable: Option<PathBuf>,
    processes: Arc<dyn ProcessPort>,
    locator: Arc<dyn ExecutableLocator>,
    /// How long a turn's process may outlive its `result`.
    exit_watchdog: Duration,
    /// What `--version` said at the last start that checked it.
    cli_version: Arc<Mutex<Option<String>>>,
}

/// One version of the CLI: its `node.exe` and the script it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Install {
    node: PathBuf,
    script: PathBuf,
}

impl CursorRuntime {
    /// `executable` is the configured `node.exe` of a version of the CLI;
    /// `None` looks for the newest version behind a launcher in `PATH`, then
    /// in `%LOCALAPPDATA%\cursor-agent`, at every start and health check,
    /// through the process environment unless `with_locator` says otherwise.
    pub fn new(processes: Arc<dyn ProcessPort>, executable: Option<PathBuf>) -> Self {
        Self {
            runtime_id: RuntimeId::try_from(RUNTIME_ID.to_owned())
                .expect("the runtime id is a valid slug"),
            executable,
            processes,
            locator: Arc::new(EnvironmentLocator),
            exit_watchdog: EXIT_WATCHDOG,
            cli_version: Arc::default(),
        }
    }

    /// Finds the CLI through `locator`: the composition root passes one that
    /// also sees the `PATH` the user has now (ADR 0015).
    pub fn with_locator(mut self, locator: Arc<dyn ExecutableLocator>) -> Self {
        self.locator = locator;
        self
    }

    fn resolve(&self, correlation_id: &CorrelationId) -> Result<Install, CortexError> {
        let Some(configured) = &self.executable else {
            return locate(self.locator.as_ref()).ok_or_else(|| {
                not_installed(
                    "Cursor Agent was not found behind an `agent` command in PATH or in its install folder"
                        .to_owned(),
                    correlation_id,
                )
            });
        };
        if !configured.is_file() {
            return Err(not_installed(
                format!(
                    "The configured Cursor Agent executable {} does not exist",
                    configured.display()
                ),
                correlation_id,
            ));
        }
        let script = configured.with_file_name(SCRIPT);
        let is_node = configured
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(NODE));
        if !is_node || !script.is_file() {
            return Err(CortexError::new(
                "runtime.invalid_config",
                ErrorCategory::User,
                format!(
                    "The configured Cursor Agent executable {} is not the {NODE} of a Cursor Agent version (with its {SCRIPT} beside it)",
                    configured.display()
                ),
                correlation_id,
            )
            .with_remediation(format!(
                "Set `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the {NODE} in a folder of \
                 `cursor-agent\\versions`, or remove it: a launcher script needs a shell, which Cortex never uses."
            )));
        }
        Ok(Install {
            node: configured.clone(),
            script,
        })
    }
}

impl AgentRuntime for CursorRuntime {
    fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    fn contract_version(&self) -> u32 {
        RUNTIME_CONTRACT_VERSION
    }

    fn identity(&self) -> RuntimeIdentity {
        RuntimeIdentity {
            runtime_id: self.runtime_id.clone(),
            display_name: "Cursor".to_owned(),
            adapter_version: env!("CARGO_PKG_VERSION").to_owned(),
            cli_version: lock(&self.cli_version).clone(),
        }
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        // One process per turn, so no input can reach a turn that runs; the
        // turn's process ends it (interrupt), and its events arrive as it goes.
        // A terminal session is Cursor Agent's own TUI, and an Orchestrator\n        // reaches Cortex through its MCP server, from a folder of its own\n        // (ADR 0052).
        RuntimeCapabilities {
            interactive_terminal: true,
            orchestrator_role: true,
            interrupt: true,
            streaming: true,
            turn_completion: true,
            process_strategy: ProcessStrategy::PerTurn,
            ..RuntimeCapabilities::default()
        }
    }

    fn models(&self) -> ModelSupport {
        ModelSupport {
            selectable: true,
            hint: Some(
                "A model `agent models` lists (auto, the default, is in the Free plan); leave it out for Cursor's default"
                    .to_owned(),
            ),
            // Listing them would run node.exe, not the CLI (see `setup`).
            options: ModelOptions::None,
        }
    }

    fn health(&self, correlation_id: &CorrelationId) -> Result<HealthReport, CortexError> {
        let install = self.resolve(correlation_id)?;
        let folder = install.node.parent().unwrap_or(&install.node);
        // The folder of a version is named as `--version` prints it: until a
        // start asked, that is the version shown (QA B-09).
        if let Some(name) = folder.file_name().and_then(|name| name.to_str()) {
            lock(&self.cli_version).get_or_insert_with(|| name.to_owned());
        }
        Ok(HealthReport {
            detail: format!("Cursor Agent found in {}", folder.display()),
            executable: Some(install.node),
        })
    }

    /// None: the setup checks run the executable with fixed arguments, and
    /// here it is `node.exe`, not the CLI (ADR 0049).
    fn setup(&self) -> Option<RuntimeSetup> {
        None
    }

    fn start(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let orchestrator = request.role == AgentRole::Orchestrator;
        if request.interaction == InteractionMode::Terminal {
            if orchestrator {
                // The TUI is the CLI's own interface, with all its tools.
                return Err(orchestrator_in_terminal(correlation_id));
            }
            return self.start_terminal(request, events, correlation_id);
        }
        let mut model_args = model_arguments(&request.config, correlation_id)?;
        let install = self.resolve(correlation_id)?;
        let script = script_argument(&install, correlation_id)?;
        let (working_dir, folder) = if orchestrator {
            let folder = SessionFolder::create(
                &request.session_id,
                &orchestrator_files(&request.environment, correlation_id)?,
                correlation_id,
            )?;
            // The folder's MCP server loads without a question (print mode
            // has nobody to answer it).
            model_args.push("--approve-mcps".to_owned());
            (folder.path().to_path_buf(), Some(folder))
        } else {
            (request.working_dir, None)
        };
        let shared = Arc::new(Shared {
            events,
            processes: Arc::clone(&self.processes),
            launch: Launch {
                node: install.node,
                script,
                working_dir,
                ask_mode: folder.is_none(),
                folder,
                model_args,
                environment: request.environment,
                owner: ProcessOwner {
                    session_id: request.session_id,
                    agent_id: request.agent_id,
                },
            },
            exit_watchdog: self.exit_watchdog,
            cli_version: Arc::clone(&self.cli_version),
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            transition: Mutex::new(()),
            stopped: Mutex::new(None),
        });
        shared.start_probe(correlation_id)?;
        Ok(Box::new(CursorSession { shared }))
    }
}

impl CursorRuntime {
    /// Cursor Agent's own TUI in a console (ADR 0052): `node index.js --trust
    /// [--model <m>] [--force]` in the Project root, readiness being the first
    /// byte it draws (the shared `cortex_domain::terminal_session`). The
    /// person answers the TUI's questions; YOLO adds `--force`, which runs
    /// what is not explicitly denied.
    fn start_terminal(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let model_args = model_arguments(&request.config, correlation_id)?;
        let install = self.resolve(correlation_id)?;
        let mut args = vec![
            script_argument(&install, correlation_id)?,
            "--trust".to_owned(),
        ];
        args.extend(model_args);
        if yolo_requested(&request.environment) {
            args.push("--force".to_owned());
        }
        start_terminal_session(
            self.processes.as_ref(),
            TERMINAL_CLI,
            ProcessSpec {
                executable: install.node,
                args,
                working_dir: request.working_dir,
                environment: request.environment,
                owner: ProcessOwner {
                    session_id: request.session_id,
                    agent_id: request.agent_id,
                },
                options: Default::default(),
                io: ProcessIo::Pipes,
            },
            request.terminal_size,
            events,
            correlation_id,
        )
    }
}

/// What Cursor calls the Cortex MCP server: its tools are `cortex:<tool>`.
const CORTEX_SERVER: &str = "cortex";

/// The files that make a folder an Orchestrator's (ADR 0035, ADR 0052): the
/// Cortex MCP server (Cursor expands `${env:…}`, so the credential stays in
/// the environment the Core gives the process), permissions that allow the
/// Cortex tools and deny reading, writing, the shell, the web and the
/// person's own MCP servers (deny wins over allow), and the charter as the
/// folder's `AGENTS.md`.
fn orchestrator_files(
    environment: &[EnvVar],
    correlation_id: &CorrelationId,
) -> Result<Vec<(&'static str, String)>, CortexError> {
    for name in ["CORTEX_MCP_URL", "CORTEX_MCP_TOKEN"] {
        if !environment.iter().any(|variable| variable.name == name) {
            return Err(start_failed(
                format!("The Orchestrator's session has no {name}"),
                "Turn the Cortex MCP server on in Settings, then start the agent again.",
                correlation_id,
            ));
        }
    }
    let servers = json!({
        "mcpServers": {
            CORTEX_SERVER: {
                "url": "${env:CORTEX_MCP_URL}",
                "headers": {"Authorization": "Bearer ${env:CORTEX_MCP_TOKEN}"},
            }
        }
    });
    let mut deny: Vec<String> = ["Read(**)", "Write(**)", "Shell(*)", "WebFetch(*)"]
        .map(str::to_owned)
        .to_vec();
    deny.extend(
        own_mcp_servers()
            .into_iter()
            .map(|name| format!("Mcp({name}:*)")),
    );
    let permissions = json!({
        "permissions": {"allow": [format!("Mcp({CORTEX_SERVER}:*)")], "deny": deny}
    });
    Ok(vec![
        (".cursor/mcp.json", servers.to_string()),
        (".cursor/cli.json", permissions.to_string()),
        ("AGENTS.md", ORCHESTRATOR_CHARTER.to_owned()),
    ])
}

/// The MCP servers of the person's own Cursor configuration
/// (`~/.cursor/mcp.json`), which also load in an Orchestrator's folder.
fn own_mcp_servers() -> Vec<String> {
    let Some(file) = std::env::home_dir().map(|home| home.join(".cursor").join("mcp.json")) else {
        return Vec::new();
    };
    fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|config| {
            config["mcpServers"].as_object().map(|servers| {
                servers
                    .keys()
                    .filter(|name| *name != CORTEX_SERVER)
                    .cloned()
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// The folder an Orchestrator's turns run in (ADR 0052): Cortex's own, one per
/// session, under the user's temporary folder, holding only what makes the
/// session an Orchestrator's. It goes with the session.
struct SessionFolder(PathBuf);

impl SessionFolder {
    fn create(
        session_id: &cortex_domain::ids::SessionId,
        files: &[(&str, String)],
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        let folder = Self(
            std::env::temp_dir()
                .join("cortex-orchestrators")
                .join(session_id.as_str()),
        );
        // What a crash left behind belongs to an ended session.
        folder.remove();
        for (name, content) in files {
            let path = folder.0.join(name);
            path.parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(&path, content))
                .map_err(|error| {
                    start_failed(
                        format!("Cortex could not write the Orchestrator's {name}: {error}"),
                        RESTART_REMEDIATION,
                        correlation_id,
                    )
                })?;
        }
        Ok(folder)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// Removes the folder and what it holds; the session is over.
    fn remove(&self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Drop for SessionFolder {
    fn drop(&mut self) {
        self.remove();
    }
}

fn orchestrator_in_terminal(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.invalid_config",
        ErrorCategory::User,
        "An orchestrator runs in the structured mode only",
        correlation_id,
    )
    .with_remediation(
        "A terminal session is the CLI's own interface, with every tool; use the structured mode.",
    )
}

/// What a terminal session says when Cursor Agent does not start.
const TERMINAL_CLI: TerminalCli = TerminalCli {
    name: "Cursor",
    remediation: CHECK_REMEDIATION,
};

/// The CLI's script as `node.exe` takes it, or why it cannot.
fn script_argument(
    install: &Install,
    correlation_id: &CorrelationId,
) -> Result<String, CortexError> {
    install.script.to_str().map(str::to_owned).ok_or_else(|| {
        start_failed(
            format!(
                "The Cursor Agent folder {} is not valid Unicode, which the CLI's script needs",
                install.script.display()
            ),
            PATH_REMEDIATION,
            correlation_id,
        )
    })
}

/// The flags of the Agent's config: only `model` is understood.
fn model_arguments(
    config: &AgentConfig,
    correlation_id: &CorrelationId,
) -> Result<Vec<String>, CortexError> {
    let mut args = Vec::new();
    for (key, value) in config.iter() {
        if key != MODEL_KEY || value.trim().is_empty() {
            return Err(CortexError::new(
                "runtime.invalid_config",
                ErrorCategory::User,
                format!("Cursor does not accept the agent config entry {key:?} = {value:?}"),
                correlation_id,
            )
            .with_remediation(format!(
                "Cursor agents accept only `{MODEL_KEY}` (a model `agent models` lists); remove the other entries."
            )));
        }
        args.extend(["--model".to_owned(), value.trim().to_owned()]);
    }
    Ok(args)
}

/// The newest version behind an install folder a launcher of the search path
/// is in, else in `%LOCALAPPDATA%\cursor-agent`.
fn locate(locator: &dyn ExecutableLocator) -> Option<Install> {
    locator
        .search_path()
        .into_iter()
        .filter(|dir| {
            LAUNCHERS
                .iter()
                .any(|launcher| dir.join(launcher).is_file())
        })
        .find_map(|dir| newest_version(&dir.join(VERSIONS)))
        .or_else(|| {
            in_known_folder(
                locator,
                KnownFolder::LocalAppData,
                &[INSTALL_FOLDER, VERSIONS],
            )
            .and_then(|versions| newest_version(&versions))
        })
}

/// The version folder whose name has the latest date (`YYYY.MM.DD-commit`)
/// and holds both the `node.exe` and the script.
fn newest_version(versions: &Path) -> Option<Install> {
    fs::read_dir(versions)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_owned();
            let date = version_date(&name)?;
            let dir = entry.path();
            let install = Install {
                node: dir.join(NODE),
                script: dir.join(SCRIPT),
            };
            (install.node.is_file() && install.script.is_file()).then_some((date, name, install))
        })
        .max_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)))
        .map(|(_, _, install)| install)
}

/// The date of a version folder's name, `YYYY.MM.DD-commit`, as numbers. The
/// updater keeps the version it replaced as `<name>.previous`: not a version,
/// though its name sorts after the current one's (found 2026-11-28).
fn version_date(name: &str) -> Option<(u32, u32, u32)> {
    let (date, commit) = name.split_once('-')?;
    if commit.is_empty() || !commit.chars().all(|character| character.is_ascii_alphanumeric()) {
        return None;
    }
    let mut parts = date.split('.');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((year, month, day))
}

/// A Cursor session id (a UUID); anything else is not passed to the CLI. One
/// starting with `-` would be read as a flag.
fn is_session_id(id: &str) -> bool {
    id.len() <= MAX_SESSION_ID_CHARS
        && id.starts_with(|character: char| character.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
}

/// What a `result` counted the turn used: tokens only, Cursor gives no cost.
fn turn_usage(usage: &Value) -> Option<TurnUsage> {
    let usage = usage.as_object()?;
    let count = |field: &str| usage.get(field).and_then(Value::as_u64).unwrap_or(0);
    Some(TurnUsage {
        input_tokens: count("inputTokens") + count("cacheReadTokens") + count("cacheWriteTokens"),
        output_tokens: count("outputTokens"),
        cost_usd: None,
    })
}

/// What one stdout line of a turn means to Cortex.
#[derive(Debug, PartialEq)]
enum Translated {
    /// An `assistant` message: text for the user.
    Message(String),
    /// A tool call, started or completed.
    Tool {
        call_id: String,
        tool: ToolKind,
        detail: ToolDetail,
        /// `Some(succeeded)` once the call completed and says how.
        finished: Option<bool>,
    },
    /// The `result`: how the turn ended, its text and what it used.
    Result {
        failed: bool,
        text: Option<String>,
        usage: Option<TurnUsage>,
    },
    /// Not used by Cortex yet.
    Nothing,
    /// Not protocol JSON: kept as it is, so nothing is lost silently.
    Unparsed,
}

/// The line's session id, when it has one, and what it means.
fn translate(line: &str) -> (Option<String>, Translated) {
    if line.trim().is_empty() {
        return (None, Translated::Nothing);
    }
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return (None, Translated::Unparsed);
    };
    if !message.is_object() {
        return (None, Translated::Unparsed);
    }
    let session = message["session_id"].as_str().map(str::to_owned);
    let translated = match message["type"].as_str() {
        Some("assistant") => {
            let text: String = message["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect();
            if text.is_empty() {
                Translated::Nothing
            } else {
                Translated::Message(text)
            }
        }
        Some("tool_call") => tool_call(&message),
        Some("result") => Translated::Result {
            failed: message["is_error"] == true || message["subtype"] != "success",
            text: message["result"]
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .map(str::to_owned),
            usage: turn_usage(&message["usage"]),
        },
        _ => Translated::Nothing,
    };
    (session, translated)
}

/// A `tool_call` event: the kind of call, what it acts on and, once it
/// completed, whether it succeeded.
fn tool_call(message: &Value) -> Translated {
    let (Some(call_id), Some(calls)) = (
        message["call_id"].as_str(),
        message["tool_call"].as_object(),
    ) else {
        return Translated::Nothing;
    };
    let Some((kind, call)) = calls.iter().find(|(key, _)| key.ends_with("ToolCall")) else {
        return Translated::Nothing;
    };
    let args = &call["args"];
    let target = |fields: &[&str]| {
        fields
            .iter()
            .find_map(|field| args[*field].as_str())
            .map(str::to_owned)
    };
    let mut detail = ToolDetail::default();
    let tool = match kind.as_str() {
        "shellToolCall" => ToolKind::Execute {
            command: target(&["command"]),
        },
        "readToolCall" => {
            detail.target = target(&["path"]);
            ToolKind::Read
        }
        "editToolCall" | "writeToolCall" | "deleteToolCall" => {
            detail.target = target(&["path"]);
            ToolKind::Edit
        }
        "globToolCall" | "grepToolCall" | "lsToolCall" | "semSearchToolCall" => {
            detail.target = target(&["globPattern", "pattern", "query", "path"]);
            ToolKind::Search
        }
        "webFetchToolCall" | "webSearchToolCall" => {
            detail.target = target(&["url", "query"]);
            ToolKind::Fetch
        }
        "createPlanToolCall" | "updateTodosToolCall" => ToolKind::Plan,
        other => {
            detail.name = Some(other.trim_end_matches("ToolCall").to_owned());
            ToolKind::Other
        }
    };
    let result = &call["result"];
    let finished = (message["subtype"] == "completed")
        .then(|| {
            if result.get("success").is_some() {
                Some(true)
            } else if ["rejected", "error", "failure"]
                .iter()
                .any(|key| result.get(*key).is_some())
            {
                Some(false)
            } else {
                None
            }
        })
        .flatten();
    Translated::Tool {
        call_id: call_id.to_owned(),
        tool,
        detail,
        finished,
    }
}

fn clip(line: &str) -> String {
    line.chars().take(MAX_LINE_CHARS).collect()
}

/// What a session launches its processes with.
struct Launch {
    node: PathBuf,
    /// The CLI's script, the first argument of every process.
    script: String,
    working_dir: PathBuf,
    /// An Orchestrator's own folder, removed with the session.
    folder: Option<SessionFolder>,
    /// Workers run in ask mode (read-only). An Orchestrator does not: ask mode
    /// keeps its model from the Cortex tools that change something, such as
    /// create_agent; its folder's permissions deny what ask mode would.
    ask_mode: bool,
    model_args: Vec<String>,
    environment: Vec<EnvVar>,
    owner: ProcessOwner,
}

impl Launch {
    fn spec(&self, args: Vec<String>) -> ProcessSpec {
        ProcessSpec {
            executable: self.node.clone(),
            args,
            working_dir: self.working_dir.clone(),
            environment: self.environment.clone(),
            owner: self.owner.clone(),
            options: Default::default(),
            io: ProcessIo::Pipes,
        }
    }

    fn probe_arguments(&self) -> Vec<String> {
        vec![self.script.clone(), "--version".to_owned()]
    }

    /// One turn: print mode, trusted, read-only, stream-json, the model, then
    /// `--resume <id>` once the conversation has one; the prompt comes from
    /// stdin.
    fn turn_arguments(&self, session_id: Option<&str>) -> Vec<String> {
        let mut args = vec![self.script.clone()];
        args.extend(["-p", "--trust"].map(str::to_owned));
        if self.ask_mode {
            args.extend(["--mode".to_owned(), "ask".to_owned()]);
        }
        args.extend(["--output-format".to_owned(), "stream-json".to_owned()]);
        args.extend(self.model_args.iter().cloned());
        if let Some(session_id) = session_id {
            args.extend(["--resume".to_owned(), session_id.to_owned()]);
        }
        args
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunKind {
    /// The readiness check, `--version`.
    Probe,
    Turn,
}

/// One process of the session and what was read from it.
struct Run {
    id: u64,
    kind: RunKind,
    correlation_id: CorrelationId,
    /// Set once `spawn` returned, unless the process already ended.
    process: Option<(ProcessId, Arc<dyn ProcessHandle>)>,
    /// The first line of the probe's stdout: the CLI's version.
    version: Option<String>,
    /// The last non-empty line that explains a failure: any stream of the
    /// probe, stderr of a turn.
    last_line: Option<String>,
    /// The last `assistant` text, the result when the `result` has none.
    last_message: Option<String>,
    /// The `result`: whether it failed, and its text.
    result: Option<(bool, Option<String>)>,
    /// What the `result` counted.
    usage: Option<TurnUsage>,
    /// The tool calls whose start was reported this turn.
    started_calls: HashSet<String>,
    /// The watchdog was armed.
    watched: bool,
    /// `interrupt` ended it.
    interrupted: bool,
    /// `stop` ended it.
    stopped: bool,
    /// The input never reached it: its end is not a turn's end.
    silent: bool,
}

impl Run {
    fn new(id: u64, kind: RunKind, correlation_id: &CorrelationId) -> Self {
        Self {
            id,
            kind,
            correlation_id: correlation_id.clone(),
            process: None,
            version: None,
            last_line: None,
            last_message: None,
            result: None,
            usage: None,
            started_calls: HashSet::new(),
            watched: false,
            interrupted: false,
            stopped: false,
            silent: false,
        }
    }

    fn handle(&self) -> Option<Arc<dyn ProcessHandle>> {
        self.process.as_ref().map(|(_, handle)| Arc::clone(handle))
    }

    /// What a tool call event reports: its start the first time the call is
    /// seen, then its end once it completed and says how.
    fn tool_activity(
        &mut self,
        call_id: String,
        tool: ToolKind,
        detail: ToolDetail,
        finished: Option<bool>,
    ) -> Vec<RuntimeActivity> {
        let mut activities = Vec::new();
        if !self.started_calls.contains(&call_id) {
            if self.started_calls.len() >= MAX_TRACKED_CALLS {
                return activities;
            }
            self.started_calls.insert(call_id.clone());
            activities.push(RuntimeActivity::ToolStarted {
                call_id: call_id.clone(),
                tool,
                detail,
            });
        }
        if let Some(succeeded) = finished {
            activities.push(RuntimeActivity::ToolFinished {
                call_id,
                succeeded,
                output: None,
            });
        }
        activities
    }
}

#[derive(Debug, Clone, Default)]
enum Readiness {
    #[default]
    Waiting,
    Ready,
    /// Why it is not ready, and what to do about it.
    Failed(String, &'static str),
}

#[derive(Default)]
struct State {
    /// Runs started so far; the last one's number.
    runs: u64,
    /// The process running now: the probe, or a turn's.
    run: Option<Run>,
    /// The latest run whose end was reported.
    reported: u64,
    readiness: Readiness,
    /// Cursor's session of the conversation, once a turn has told it.
    session_id: Option<String>,
    /// `stop` was called: no new turn.
    stopping: bool,
}

/// What the session's threads share: the Process Manager's observers, the
/// Core's calls and the watchdogs.
struct Shared {
    events: Arc<dyn RuntimeEventSink>,
    processes: Arc<dyn ProcessPort>,
    launch: Launch,
    exit_watchdog: Duration,
    /// The runtime's, where the probe leaves the CLI's version.
    cli_version: Arc<Mutex<Option<String>>>,
    state: Mutex<State>,
    /// Notified on every change of `state`.
    changed: Condvar,
    /// Held while a process is launched and while `interrupt` and `stop` look
    /// for the process to end, so none is launched meanwhile. Never held while
    /// waiting for a process; lock order: `stopped`, `transition`, `state`.
    transition: Mutex<()>,
    /// How the session ended once `stop` finished, held during the whole stop
    /// so a concurrent one waits for it and answers the same.
    stopped: Mutex<Option<Option<ProcessExit>>>,
}

impl Shared {
    fn output(&self, stream: OutputStream, text: String) {
        self.events.on_event(RuntimeEvent::Output { stream, text });
    }

    /// Runs `change` on the current run, if it is run `run_id`.
    fn update_run(&self, run_id: u64, change: impl FnOnce(&mut Run)) {
        if let Some(run) = lock(&self.state)
            .run
            .as_mut()
            .filter(|run| run.id == run_id)
        {
            change(run);
        }
    }

    /// Launches one process as the next run. The run exists before `spawn`
    /// returns, so an exit reported meanwhile finds it.
    fn spawn_run(
        self: &Arc<Self>,
        kind: RunKind,
        args: impl FnOnce(&State) -> Vec<String>,
        correlation_id: &CorrelationId,
    ) -> Result<(u64, Arc<dyn ProcessHandle>), CortexError> {
        let (run_id, args) = {
            let mut state = lock(&self.state);
            state.runs += 1;
            let run_id = state.runs;
            let args = args(&state);
            state.run = Some(Run::new(run_id, kind, correlation_id));
            (run_id, args)
        };
        let observer = Arc::new(RunObserver {
            shared: Arc::clone(self),
            run_id,
            kind,
        });
        match self
            .processes
            .spawn(self.launch.spec(args), observer, correlation_id)
        {
            Ok(handle) => {
                let handle: Arc<dyn ProcessHandle> = Arc::from(handle);
                let mut state = lock(&self.state);
                // A process that ended while it was launched is gone already.
                if let Some(run) = state.run.as_mut().filter(|run| run.id == run_id) {
                    run.process = Some((handle.process_id().clone(), Arc::clone(&handle)));
                }
                Ok((run_id, handle))
            }
            Err(error) => {
                let mut state = lock(&self.state);
                if state.run.as_ref().is_some_and(|run| run.id == run_id) {
                    state.run = None;
                }
                // Nothing of it will be reported: no later wait may hang on it.
                state.reported = state.reported.max(run_id);
                drop(state);
                self.changed.notify_all();
                Err(error)
            }
        }
    }

    /// Launches the readiness check.
    fn start_probe(self: &Arc<Self>, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let (_, handle) = self.spawn_run(
            RunKind::Probe,
            |_| self.launch.probe_arguments(),
            correlation_id,
        )?;
        // It reads no input: a stdin that is never closed could keep it waiting.
        let _ = handle.close_stdin(correlation_id);
        Ok(())
    }

    /// A line of the probe: the first of stdout is the version, the last of
    /// any stream explains a failure.
    fn probe_line(&self, run_id: u64, stream: OutputStream, line: &str) {
        let line = strip_ansi(line);
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        self.update_run(run_id, |run| {
            if stream == OutputStream::Stdout && run.version.is_none() {
                run.version = Some(clip(line));
            }
            run.last_line = Some(clip(line));
        });
    }

    /// The probe is gone: the session is ready, or says why it is not.
    fn probe_exit(&self, run_id: u64, exit: &ProcessExit) {
        let mut state = lock(&self.state);
        let Some(run) = state.run.take_if(|run| run.id == run_id) else {
            return;
        };
        state.readiness = if exit.exit_code == Some(0) {
            if let Some(version) = &run.version {
                *lock(&self.cli_version) = Some(version.clone());
            }
            Readiness::Ready
        } else if run.stopped {
            Readiness::Failed(
                "Cursor Agent was stopped before it was ready".to_owned(),
                RESTART_REMEDIATION,
            )
        } else {
            let code = exit_code_text(exit);
            Readiness::Failed(
                match &run.last_line {
                    Some(line) => format!(
                        "Cursor Agent is not ready (`agent --version` ended with {code}): {line}"
                    ),
                    None => {
                        format!("Cursor Agent is not ready (`agent --version` ended with {code})")
                    }
                },
                CHECK_REMEDIATION,
            )
        };
        state.reported = run_id;
        drop(state);
        self.changed.notify_all();
    }

    /// A line of a turn's process.
    fn turn_line(self: &Arc<Self>, run_id: u64, stream: OutputStream, line: &str) {
        if stream == OutputStream::Stderr {
            let line = strip_ansi(line);
            if !line.trim().is_empty() {
                self.update_run(run_id, |run| run.last_line = Some(clip(line.trim())));
            }
            self.output(stream, line);
            return;
        }
        let mut outputs = Vec::new();
        let mut activities = Vec::new();
        let mut watch = false;
        {
            let mut state = lock(&self.state);
            let State {
                run, session_id, ..
            } = &mut *state;
            let Some(run) = run.as_mut().filter(|run| run.id == run_id) else {
                return;
            };
            let (session, translated) = translate(line);
            if let Some(session) = session.filter(|id| is_session_id(id)) {
                *session_id = Some(session);
            }
            match translated {
                Translated::Message(text) => {
                    outputs = text.lines().map(str::to_owned).collect();
                    run.last_message = Some(text);
                }
                Translated::Tool {
                    call_id,
                    tool,
                    detail,
                    finished,
                } => activities = run.tool_activity(call_id, tool, detail, finished),
                Translated::Result {
                    failed,
                    text,
                    usage,
                } => {
                    run.result = Some((failed, text));
                    run.usage = usage;
                    watch = !run.watched;
                    run.watched = true;
                }
                Translated::Nothing => {}
                Translated::Unparsed => outputs.push(line.to_owned()),
            }
        }
        for text in outputs {
            self.output(stream, text);
        }
        for activity in activities {
            self.events.on_event(RuntimeEvent::Activity(activity));
        }
        if watch {
            self.arm_watchdog(run_id);
        }
    }

    /// Ends the turn's process if it is still alive well after its `result`,
    /// so none lingers between turns. On a thread of its own: the observer may
    /// not stop the process it reports.
    fn arm_watchdog(self: &Arc<Self>, run_id: u64) {
        let shared = Arc::clone(self);
        // A thread that cannot start leaves the process to exit by itself.
        let _ = thread::Builder::new()
            .name("cursor-turn-watchdog".to_owned())
            .spawn(move || {
                let state = lock(&shared.state);
                let (state, _) = shared
                    .changed
                    .wait_timeout_while(state, shared.exit_watchdog, |state| {
                        state.run.as_ref().is_some_and(|run| run.id == run_id)
                    })
                    .unwrap_or_else(PoisonError::into_inner);
                let target = state
                    .run
                    .as_ref()
                    .filter(|run| run.id == run_id)
                    .and_then(|run| Some((run.handle()?, run.correlation_id.clone())));
                drop(state);
                if let Some((handle, correlation_id)) = target {
                    let _ = handle.stop(END_GRACE, &correlation_id);
                }
            });
    }

    /// A turn's process is gone: reports what the turn used and its end,
    /// after its output.
    fn turn_exit(&self, run_id: u64, exit: &ProcessExit) {
        // From here the session takes the next turn, before this one's end is reported.
        let run = {
            let mut state = lock(&self.state);
            state.run.take_if(|run| run.id == run_id)
        };
        let Some(run) = run else {
            return;
        };
        if !run.silent {
            let outcome = turn_outcome(&run, exit);
            if let TurnOutcome::Failed { cause } = &outcome {
                match cause.kind {
                    TurnFailureKind::Interrupted => {
                        self.output(OutputStream::Stdout, cause.message.clone());
                    }
                    _ if run.stopped => {}
                    _ => self.output(
                        OutputStream::Stdout,
                        format!("Turn failed: {}", cause.message),
                    ),
                }
            }
            if let Some(usage) = run.usage.clone() {
                self.events.on_event(RuntimeEvent::Usage(usage));
            }
            self.events.on_event(RuntimeEvent::TurnEnded(outcome));
        }
        lock(&self.state).reported = run_id;
        self.changed.notify_all();
        // `run` drops here, with the finished process's handle.
    }

    /// Waits until the end of run `run_id` was reported, so `Exited` follows it.
    /// `turn_exit` takes the run before it reports the turn's end, so "no run"
    /// is not enough: a run may be gone with its `TurnEnded` still on its way.
    fn wait_reported(&self, run_id: u64) {
        let state = lock(&self.state);
        let _ = self
            .changed
            .wait_timeout_while(state, REPORT_TIMEOUT, |state| state.reported < run_id)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// How a turn ended, from what its process said and how it ended.
fn turn_outcome(run: &Run, exit: &ProcessExit) -> TurnOutcome {
    let failed = |kind, message: String| TurnOutcome::Failed {
        cause: TurnFailure { kind, message },
    };
    match &run.result {
        Some((false, text)) => TurnOutcome::Completed {
            result: text.clone().or_else(|| run.last_message.clone()),
        },
        _ if run.interrupted => failed(TurnFailureKind::Interrupted, TURN_INTERRUPTED.to_owned()),
        _ if run.stopped => failed(TurnFailureKind::ProcessExited, TURN_STOPPED.to_owned()),
        Some((true, text)) => failed(
            TurnFailureKind::RuntimeError,
            text.clone().unwrap_or_else(|| "unknown error".to_owned()),
        ),
        None => {
            let code = exit_code_text(exit);
            failed(
                TurnFailureKind::ProcessExited,
                match &run.last_line {
                    Some(line) => {
                        format!("Cursor Agent exited before finishing the turn ({code}): {line}")
                    }
                    None => format!("Cursor Agent exited before finishing the turn ({code})"),
                },
            )
        }
    }
}

fn exit_code_text(exit: &ProcessExit) -> String {
    exit.exit_code.map_or_else(
        || "no exit code".to_owned(),
        |code| format!("exit code {code}"),
    )
}

/// Reads one process's output, on Process Manager threads.
struct RunObserver {
    shared: Arc<Shared>,
    run_id: u64,
    kind: RunKind,
}

impl ProcessObserver for RunObserver {
    fn on_output(&self, stream: OutputStream, line: &str) {
        match self.kind {
            RunKind::Probe => self.shared.probe_line(self.run_id, stream, line),
            RunKind::Turn => self.shared.turn_line(self.run_id, stream, line),
        }
    }

    /// Every process of this runtime is launched with pipes.
    fn on_terminal_output(&self, _bytes: &[u8]) {}

    fn on_exit(&self, exit: &ProcessExit) {
        match self.kind {
            RunKind::Probe => self.shared.probe_exit(self.run_id, exit),
            RunKind::Turn => self.shared.turn_exit(self.run_id, exit),
        }
    }
}

struct CursorSession {
    shared: Arc<Shared>,
}

impl RuntimeSession for CursorSession {
    fn process_id(&self) -> Option<ProcessId> {
        lock(&self.shared.state)
            .run
            .as_ref()
            .and_then(|run| run.process.as_ref().map(|(id, _)| id.clone()))
    }

    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let state = lock(&self.shared.state);
        let (state, _) = self
            .shared
            .changed
            .wait_timeout_while(state, timeout, |state| {
                matches!(state.readiness, Readiness::Waiting)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let (message, remediation) = match &state.readiness {
            Readiness::Ready if state.stopping => {
                ("Cursor Agent was stopped".to_owned(), RESTART_REMEDIATION)
            }
            Readiness::Ready => return Ok(()),
            Readiness::Waiting => (
                format!(
                    "Cursor Agent did not answer `agent --version` within {} s",
                    timeout.as_secs()
                ),
                CHECK_REMEDIATION,
            ),
            Readiness::Failed(reason, remediation) => (reason.clone(), *remediation),
        };
        drop(state);
        Err(start_failed(message, remediation, correlation_id))
    }

    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let shared = &self.shared;
        let (run_id, handle) = {
            let _transition = lock(&shared.transition);
            {
                // The previous turn's end is reported before the next starts.
                let state = lock(&shared.state);
                let (state, _) = shared
                    .changed
                    .wait_timeout_while(state, REPORT_TIMEOUT, |state| {
                        state.run.is_none() && state.reported < state.runs
                    })
                    .unwrap_or_else(PoisonError::into_inner);
                if state.stopping {
                    return Err(send_failed("the session has ended", correlation_id));
                }
                match state.readiness {
                    Readiness::Ready => {}
                    Readiness::Waiting => {
                        return Err(send_failed("Cursor Agent is not ready yet", correlation_id));
                    }
                    Readiness::Failed(..) => {
                        return Err(send_failed("Cursor Agent did not start", correlation_id));
                    }
                }
                if state.run.is_some() || state.reported < state.runs {
                    return Err(turn_in_progress(correlation_id));
                }
            }
            shared.spawn_run(
                RunKind::Turn,
                |state| shared.launch.turn_arguments(state.session_id.as_deref()),
                correlation_id,
            )?
        };
        // The writes may block while the process does not read, so they happen
        // outside the transition lock, which `stop` needs.
        let delivered = handle
            .write_stdin(input.as_bytes(), correlation_id)
            .and_then(|()| handle.close_stdin(correlation_id));
        let Err(error) = delivered else {
            return Ok(());
        };
        // A process that already ended reported the turn's failure itself;
        // one that is still running never got the input, so the turn never was.
        let mut state = lock(&shared.state);
        let Some(run) = state.run.as_mut().filter(|run| run.id == run_id) else {
            return Ok(());
        };
        run.silent = true;
        drop(state);
        let _ = handle.stop(END_GRACE, correlation_id);
        Err(send_failed(
            "the input could not be written to Cursor Agent",
            correlation_id,
        )
        .with_cause(error))
    }

    /// Ends the turn's process tree; the turn then ends with a `TurnEnded`
    /// failed as interrupted, which the observer reports as for any other exit.
    /// Once the `result` came, only the process is left, and it is not
    /// interrupted.
    fn interrupt(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let shared = &self.shared;
        let handle = {
            let _transition = lock(&shared.transition);
            let mut state = lock(&shared.state);
            if state.stopping {
                return Err(interrupt_failed("the session has ended", correlation_id));
            }
            match state.run.as_mut() {
                Some(run)
                    if run.kind == RunKind::Turn && run.result.is_none() && !run.interrupted =>
                {
                    run.interrupted = true;
                    run.handle()
                }
                _ => None,
            }
        };
        let Some(handle) = handle else {
            return Ok(());
        };
        handle
            .stop(END_GRACE, correlation_id)
            .map(|_| ())
            .map_err(|error| {
                // Still running: the turn it ends is not an interrupted one.
                let run_id = lock(&shared.state).run.as_ref().map(|run| run.id);
                if let Some(run_id) = run_id {
                    shared.update_run(run_id, |run| run.interrupted = false);
                }
                interrupt_failed("the turn's process could not be ended", correlation_id)
                    .with_cause(error)
            })
    }

    /// Ends the process that runs, if any (the readiness check, or a turn's,
    /// which then ends as a failure), refuses new turns and reports the end of
    /// the session once, last.
    fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        let shared = &self.shared;
        let mut stopped = lock(&shared.stopped);
        if let Some(exit) = *stopped {
            return Ok(exit);
        }
        let (last_run, handle) = {
            let _transition = lock(&shared.transition);
            let mut state = lock(&shared.state);
            state.stopping = true;
            let handle = state.run.as_mut().and_then(|run| {
                run.stopped = true;
                run.handle()
            });
            (state.runs, handle)
        };
        let mut exit = None;
        if let Some(handle) = handle {
            exit = Some(handle.stop(END_GRACE, correlation_id)?);
        }
        // Also a turn whose process exited on its own just before: its
        // `TurnEnded` may still be on its way, and `Exited` comes after it.
        shared.wait_reported(last_run);
        if let Some(folder) = &shared.launch.folder {
            folder.remove();
        }
        shared.events.on_event(RuntimeEvent::Exited(exit));
        *stopped = Some(exit);
        Ok(exit)
    }
}

impl Drop for CursorSession {
    /// A session let go while a process runs ends its tree: the handle's drop.
    fn drop(&mut self) {
        let run = lock(&self.shared.state).run.take();
        drop(run);
        if let Some(folder) = &self.shared.launch.folder {
            folder.remove();
        }
    }
}

fn not_installed(message: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.not_installed",
        ErrorCategory::Integration,
        message,
        correlation_id,
    )
    .with_remediation(format!(
        "Install Cursor Agent (in PowerShell: irm 'https://cursor.com/install?win32=true' | iex), or set \
         `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the {NODE} of a version in \
         `cursor-agent\\versions`."
    ))
}

fn start_failed(message: String, remediation: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.start_failed",
        ErrorCategory::Integration,
        message,
        correlation_id,
    )
    .with_remediation(remediation)
}

fn send_failed(reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.send_failed",
        ErrorCategory::Integration,
        format!("Cursor Agent did not take the input: {reason}"),
        correlation_id,
    )
    .with_remediation("Stop the agent and start it again.")
}

fn interrupt_failed(reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.interrupt_failed",
        ErrorCategory::Integration,
        format!("Cursor Agent did not take the interrupt: {reason}"),
        correlation_id,
    )
    .with_remediation("The turn keeps running; try again, or stop the agent.")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
