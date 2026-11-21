//! Runtime adapter for Antigravity (ADR 0050): the only place that knows the
//! `agy` executable, its flags and its stream-json events. The Core sees an
//! `AgentRuntime`; every process is launched and ended by the Process Manager
//! through `ProcessPort`, never by this crate.
//!
//! Protocol, verified against agy 1.5.12. The runtime is
//! `ProcessStrategy::PerTurn`: each input is one `agy -p` run (a run spends
//! about half a minute before its first answer; the person chose this over a
//! persistent process that could not be interrupted, ADR 0050).
//! - readiness: `agy --version` (no model call), run once by `start`; its
//!   first line is the CLI's version, kept for `identity().cli_version`;
//! - a turn: `agy --input-format stream-json --output-format stream-json
//!   [--model <m>] --settings <rules> [--conversation <id>] -p ""`, in the
//!   Project root. The prompt goes to stdin as one `{"event":"user",...}`
//!   message, and stdin is closed once written: the run then ends its turn and
//!   exits. `-p` takes the next argument as its prompt, so it comes last and
//!   empty;
//! - permissions: `--settings` (this run only, never saved) sets
//!   `toolPermission` to `request-review` and denies `write_file(*)`. agy
//!   allows workspace writes by default and the person's own settings may
//!   proceed with everything; with these rules a write is denied, and commands,
//!   web and MCP calls, which would need a review headless mode cannot ask for,
//!   are soft-denied. `--dangerously-skip-permissions` is never passed: until
//!   Cortex has its Permission System (V2), anything that would need approval
//!   is denied;
//! - the conversation is agy's: `init` gives its id, and the next turn resumes
//!   it with `--conversation`. An id with any character but `[A-Za-z0-9-]`, or
//!   starting with `-`, is not trusted as an argument and is ignored;
//! - output: one JSON event per stdout line. `step_update` with `step_type`
//!   `agent_response` carries fragments of the answer (`text_delta`), shown as
//!   lines once the step is `DONE`; with `step_type` `tool` it reports a tool
//!   step (`tool_name`, `tool_info.parameters`) as it starts (`ACTIVE`) and
//!   ends (`DONE` or `ERROR`); `result` ends the turn (`status`, `response`)
//!   and counts its tokens (`usage`), with no cost. A line that is not
//!   protocol JSON and every stderr line (its colours removed) pass through as
//!   `Output`;
//! - usage (ADR 0047): a `result` counts the whole conversation, the turns of
//!   earlier runs included, so a turn's share is the difference to the last
//!   `result` of the same conversation;
//! - a turn's process still alive 10 s after its `result` is ended;
//! - interrupt and stop end the turn's process tree: its stdin is already
//!   closed, so there is nothing cooperative left to ask.
//!
//! A turn ends when its process is gone, with one `TurnEnded`: completed when
//! its `result` said `SUCCESS`, interrupted if `interrupt` ended it, else a
//! runtime error with what the run said, else a failure for the process
//! exiting without a result.
//!
//! The executable is `agy.exe`: configured, the first one in `PATH`, or the
//! one in `%LOCALAPPDATA%\agy\bin`, where the official installer puts it. A
//! configured path that is not an `.exe` is refused: a launcher script needs a
//! shell (Plan §47.5).

use std::collections::HashSet;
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
    AgentRuntime, HealthReport, ModelListing, ModelOptions, ModelSupport, ORCHESTRATOR_CHARTER,
    ProcessStrategy, RUNTIME_CONTRACT_VERSION, RuntimeCapabilities, RuntimeEvent, RuntimeEventSink,
    RuntimeIdentity, RuntimeSession, RuntimeStartRequest, TurnFailure, TurnFailureKind,
    TurnOutcome, TurnUsage, turn_in_progress, yolo_requested,
};
use cortex_domain::setup::{
    CommandOutcome, EnvironmentLocator, ExecutableLocator, InstallMethod, KnownFolder,
    RuntimeSetup, SignIn, SignInProbe, find_in_dirs, in_known_folder, strip_ansi,
};
use cortex_domain::terminal_session::{TerminalCli, start_terminal_session};
use cortex_domain::work::{RuntimeActivity, ToolDetail, ToolKind};
use serde_json::{Value, json};

pub const RUNTIME_ID: &str = "antigravity";
const EXECUTABLE: &str = "agy.exe";
/// Where the official installer puts it.
const INSTALL_LOCATION: [&str; 3] = ["agy", "bin", EXECUTABLE];
/// The official install Cortex runs (ADR 0015), from Antigravity's quickstart.
const INSTALLER_URL: &str = "https://antigravity.google/cli/install.ps1";
/// For this run only: writes are denied, and what needs a review (commands,
/// web, MCP) is soft-denied, since headless mode cannot ask.
const PERMISSION_SETTINGS: &str =
    r#"{"toolPermission":"request-review","permissions":{"deny":["write_file(*)"]}}"#;
/// For a terminal session only: the person reviews each tool in the TUI,
/// whatever the person's own settings say (`always-proceed`, for example).
const TERMINAL_SETTINGS: &str = r#"{"toolPermission":"request-review"}"#;
/// The `status` of a `result` that ended the turn well.
const SUCCESS_STATUS: &str = "SUCCESS";
/// How agy says a run has no sign-in (its documented headless error).
const AUTH_REQUIRED: &str = "authentication required";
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
const MAX_CONVERSATION_ID_CHARS: usize = 128;
/// Tool steps of one turn whose start is remembered, to report each once. A
/// turn past it stops reporting new steps instead of repeating known ones.
const MAX_TRACKED_CALLS: usize = 1024;
const RESTART_REMEDIATION: &str = "Start the agent again.";
const CHECK_REMEDIATION: &str = "Run `agy --version` in a terminal to check that Antigravity starts, then start the agent again.";

pub struct AntigravityRuntime {
    runtime_id: RuntimeId,
    executable: Option<PathBuf>,
    processes: Arc<dyn ProcessPort>,
    locator: Arc<dyn ExecutableLocator>,
    /// How long a turn's process may outlive its `result`.
    exit_watchdog: Duration,
    /// What `agy --version` said at the last start that checked it.
    cli_version: Arc<Mutex<Option<String>>>,
}

impl AntigravityRuntime {
    /// `executable` is the configured path; `None` looks `agy.exe` up in
    /// `PATH`, then in the installer's folder, at every start and health
    /// check, through the process environment unless `with_locator` says
    /// otherwise.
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

    /// Finds executables through `locator`: the composition root passes one
    /// that also sees the `PATH` the user has now (ADR 0015).
    pub fn with_locator(mut self, locator: Arc<dyn ExecutableLocator>) -> Self {
        self.locator = locator;
        self
    }

    fn resolve_executable(&self, correlation_id: &CorrelationId) -> Result<PathBuf, CortexError> {
        match &self.executable {
            Some(configured) if !configured.is_file() => Err(not_installed(
                format!(
                    "The configured Antigravity executable {} does not exist",
                    configured.display()
                ),
                correlation_id,
            )),
            Some(configured) if !is_exe(configured) => Err(CortexError::new(
                "runtime.invalid_config",
                ErrorCategory::User,
                format!(
                    "The configured Antigravity executable {} is not an .exe",
                    configured.display()
                ),
                correlation_id,
            )
            .with_remediation(format!(
                "Set `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the full path of \
                 {EXECUTABLE}: a launcher script needs a shell, which Cortex never uses."
            ))),
            Some(configured) => Ok(configured.clone()),
            None => locate(self.locator.as_ref()).ok_or_else(|| {
                not_installed(
                    format!(
                        "Antigravity ({EXECUTABLE}) was not found in PATH or in its install folder"
                    ),
                    correlation_id,
                )
            }),
        }
    }
}

impl AgentRuntime for AntigravityRuntime {
    fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    fn contract_version(&self) -> u32 {
        RUNTIME_CONTRACT_VERSION
    }

    fn identity(&self) -> RuntimeIdentity {
        RuntimeIdentity {
            runtime_id: self.runtime_id.clone(),
            display_name: "Antigravity".to_owned(),
            adapter_version: env!("CARGO_PKG_VERSION").to_owned(),
            cli_version: lock(&self.cli_version).clone(),
        }
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        // One process per turn, so no input can reach a turn that runs; the
        // turn's process ends it (interrupt), and its events arrive as it goes.
        // A terminal session is agy's own TUI, and an Orchestrator reaches\n        // Cortex through its MCP server, from a folder of its own (ADR 0052).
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
                "A model `agy models` lists (e.g. gemini-3.8-flash-low); leave it out for Antigravity's default"
                    .to_owned(),
            ),
            options: ModelOptions::Listed(ModelListing {
                args: &["models"],
                read: read_models,
            }),
        }
    }

    fn health(&self, correlation_id: &CorrelationId) -> Result<HealthReport, CortexError> {
        let executable = self.resolve_executable(correlation_id)?;
        Ok(HealthReport {
            detail: format!("{} found", executable.display()),
            executable: Some(executable),
        })
    }

    fn setup(&self) -> Option<RuntimeSetup> {
        Some(RuntimeSetup {
            install: InstallMethod::VendorPowerShell {
                url: INSTALLER_URL,
                environment: &[],
            },
            manual_install: "irm https://antigravity.google/cli/install.ps1 | iex",
            docs_url: "https://antigravity.google/docs/cli/headless",
            version_args: &["--version"],
            probe_environment: &[],
            sign_in: SignInProbe {
                args: &["models"],
                read: read_sign_in,
            },
            sign_in_command: "agy",
            sign_in_required: true,
            configured_executable: self.executable.clone(),
        })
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
        let model_args = model_arguments(&request.config, correlation_id)?;
        let executable = self.resolve_executable(correlation_id)?;
        let (working_dir, settings, folder) = if orchestrator {
            let folder = SessionFolder::create(
                &request.session_id,
                &orchestrator_files(&request.environment, correlation_id)?,
                correlation_id,
            )?;
            let settings = orchestrator_settings(folder.path());
            (folder.path().to_path_buf(), settings, Some(folder))
        } else {
            (request.working_dir, PERMISSION_SETTINGS.to_owned(), None)
        };
        let shared = Arc::new(Shared {
            events,
            processes: Arc::clone(&self.processes),
            launch: Launch {
                executable,
                working_dir,
                settings,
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
        Ok(Box::new(AntigravitySession { shared }))
    }
}

impl AntigravityRuntime {
    /// agy's own TUI in a console (ADR 0052): `agy [--model <m>] --settings
    /// <review>` in the Project root, readiness being the first byte it draws
    /// (the shared `cortex_domain::terminal_session`). The settings, for this
    /// session only, make agy ask the person before each tool; YOLO replaces
    /// them with `--dangerously-skip-permissions`.
    fn start_terminal(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let mut args = model_arguments(&request.config, correlation_id)?;
        if yolo_requested(&request.environment) {
            args.push("--dangerously-skip-permissions".to_owned());
        } else {
            args.extend(["--settings".to_owned(), TERMINAL_SETTINGS.to_owned()]);
        }
        start_terminal_session(
            self.processes.as_ref(),
            TERMINAL_CLI,
            ProcessSpec {
                executable: self.resolve_executable(correlation_id)?,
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

/// What agy calls the Cortex MCP server in an Orchestrator's folder.
const CORTEX_SERVER: &str = "cortex";

/// The files that make a folder an Orchestrator's (ADR 0035, ADR 0052): the
/// Cortex MCP server, the only one in the folder's config, and the charter as
/// the folder's always-on rules. agy reads MCP servers from files only and
/// expands no variable in them, so the session's credential is written in
/// this one file, in a folder only the session uses and removes.
fn orchestrator_files(
    environment: &[EnvVar],
    correlation_id: &CorrelationId,
) -> Result<Vec<(&'static str, String)>, CortexError> {
    let variable = |name: &str| {
        environment
            .iter()
            .find(|variable| variable.name == name)
            .map(|variable| variable.value.expose().to_owned())
            .ok_or_else(|| {
                start_failed(
                    format!("The Orchestrator's session has no {name}"),
                    "Turn the Cortex MCP server on in Settings, then start the agent again.",
                    correlation_id,
                )
            })
    };
    let servers = json!({
        "mcpServers": {
            CORTEX_SERVER: {
                "serverUrl": variable("CORTEX_MCP_URL")?,
                "headers": {"Authorization": format!("Bearer {}", variable("CORTEX_MCP_TOKEN")?)},
            }
        }
    });
    Ok(vec![
        (".agents/mcp_config.json", servers.to_string()),
        ("AGENTS.md", ORCHESTRATOR_CHARTER.to_owned()),
    ])
}

/// An Orchestrator's `--settings`, for the session only: its folder is
/// trusted (so agy reads the folder's config), the Cortex tools run without a
/// review, and every built-in action is denied (deny wins over allow); what
/// is left needs a review, which a headless run cannot give.
fn orchestrator_settings(folder: &Path) -> String {
    json!({
        "toolPermission": "request-review",
        "trustedWorkspaces": [folder.to_string_lossy()],
        "permissions": {
            "allow": [format!("mcp({CORTEX_SERVER}/*)")],
            "deny": [
                "read_file(*)",
                "write_file(*)",
                "command(*)",
                "read_url(*)",
                "execute_url(*)",
                "download_url(*)",
            ],
        },
    })
    .to_string()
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
        // What a crash left behind holds the credential of an ended session.
        let _ = std::fs::remove_dir_all(&folder.0);
        for (name, content) in files {
            let path = folder.0.join(name);
            path.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, content))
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
        let _ = std::fs::remove_dir_all(&self.0);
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

/// What a terminal session says when agy does not start.
const TERMINAL_CLI: TerminalCli = TerminalCli {
    name: "Antigravity",
    remediation: CHECK_REMEDIATION,
};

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
                format!("Antigravity does not accept the agent config entry {key:?} = {value:?}"),
                correlation_id,
            )
            .with_remediation(format!(
                "Antigravity agents accept only `{MODEL_KEY}` (a model `agy models` lists); remove the other entries."
            )));
        }
        args.extend(["--model".to_owned(), value.trim().to_owned()]);
    }
    Ok(args)
}

fn is_exe(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
}

/// The first `agy.exe` of the search path, else the installer's.
fn locate(locator: &dyn ExecutableLocator) -> Option<PathBuf> {
    find_in_dirs(&locator.search_path(), EXECUTABLE).or_else(|| {
        in_known_folder(locator, KnownFolder::LocalAppData, &INSTALL_LOCATION)
            .filter(|candidate| candidate.is_file())
    })
}

/// The slugs `agy models` prints: the first column of its `slug<TAB>name`
/// lines. Any other line, such as a progress note, is not a slug.
fn read_models(outcome: &CommandOutcome) -> Vec<String> {
    strip_ansi(&outcome.stdout)
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(slug, _)| slug.trim())
        .filter(|slug| !slug.is_empty() && !slug.contains(char::is_whitespace))
        .map(str::to_owned)
        .collect()
}

/// agy has no sign-in status command: listing the account's models answers
/// only when it is signed in, and a run without a sign-in says
/// `authentication required`. Anything else is not read as either.
fn read_sign_in(outcome: &CommandOutcome) -> SignIn {
    if outcome.exit_code == Some(0) && !read_models(outcome).is_empty() {
        return SignIn::SignedIn;
    }
    let said = format!("{}\n{}", outcome.stdout, outcome.stderr).to_lowercase();
    if said.contains(AUTH_REQUIRED) {
        SignIn::SignedOut
    } else {
        SignIn::Unknown
    }
}

/// An agy conversation id (a UUID); anything else is not passed to the CLI.
/// One starting with `-` would be read as a flag.
fn is_conversation_id(id: &str) -> bool {
    id.len() <= MAX_CONVERSATION_ID_CHARS
        && id.starts_with(|character: char| character.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
}

/// What a conversation used so far, as a `result` counts it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Spent {
    /// Tokens read, cached or not.
    input_tokens: u64,
    /// Output and thinking tokens.
    output_tokens: u64,
}

impl Spent {
    fn of(usage: &Value) -> Option<Self> {
        let usage = usage.as_object()?;
        let count = |field: &str| usage.get(field).and_then(Value::as_u64).unwrap_or(0);
        Some(Self {
            input_tokens: count("input_tokens") + count("cache_read_tokens"),
            output_tokens: count("output_tokens") + count("thinking_tokens"),
        })
    }
}

/// The share of `now` that is the turn's own: the difference to what the same
/// conversation counted at its last `result`, or all of it in a conversation
/// of its own (or one whose counts started over). `counted` becomes `now`.
fn turn_share(
    now: Spent,
    conversation: Option<&str>,
    counted: &mut Option<(String, Spent)>,
) -> TurnUsage {
    let before = match (counted.as_ref(), conversation) {
        (Some((id, before)), Some(conversation))
            if id == conversation
                && now.input_tokens >= before.input_tokens
                && now.output_tokens >= before.output_tokens =>
        {
            *before
        }
        _ => Spent::default(),
    };
    *counted = conversation.map(|conversation| (conversation.to_owned(), now));
    TurnUsage {
        input_tokens: now.input_tokens - before.input_tokens,
        output_tokens: now.output_tokens - before.output_tokens,
        cost_usd: None,
    }
}

/// What one stdout line of a turn means to Cortex.
#[derive(Debug, PartialEq)]
enum Translated {
    /// A fragment of the answer in step `step`; `done` ends the step.
    Text {
        step: u64,
        delta: String,
        done: bool,
    },
    /// A tool step: what it is, and `Some(succeeded)` once it ended.
    Tool {
        step: u64,
        tool: ToolKind,
        detail: ToolDetail,
        finished: Option<bool>,
    },
    /// The `result`: its status, its text and what the conversation used.
    Result {
        status: String,
        response: Option<String>,
        spent: Option<Spent>,
    },
    /// Not used by Cortex yet.
    Nothing,
    /// Not protocol JSON: kept as it is, so nothing is lost silently.
    Unparsed,
}

/// The line's conversation id, when it has one, and what it means.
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
    let conversation = |value: &Value| value["conversation_id"].as_str().map(str::to_owned);
    match message["event"].as_str() {
        Some("init") => (conversation(&message), Translated::Nothing),
        Some("step_update") => {
            let update = &message["step_update"];
            let step = update["step_index"].as_u64().unwrap_or_default();
            let state = update["state"].as_str();
            let translated = match update["step_type"].as_str() {
                Some("agent_response") => Translated::Text {
                    step,
                    delta: update["text_delta"].as_str().unwrap_or_default().to_owned(),
                    done: state == Some("DONE"),
                },
                Some("tool") => tool_step(step, update),
                _ => Translated::Nothing,
            };
            (conversation(update), translated)
        }
        Some("result") => {
            let result = &message["result"];
            (
                conversation(result),
                Translated::Result {
                    status: result["status"].as_str().unwrap_or_default().to_owned(),
                    response: result["response"]
                        .as_str()
                        .map(str::trim_end)
                        .filter(|response| !response.is_empty())
                        .map(str::to_owned),
                    spent: Spent::of(&result["usage"]),
                },
            )
        }
        _ => (None, Translated::Nothing),
    }
}

/// A tool step: the kind of call, what it acts on and, once it ended, how.
fn tool_step(step: u64, update: &Value) -> Translated {
    let name = update["tool_name"]
        .as_str()
        .or_else(|| update["tool_info"]["name"].as_str())
        .unwrap_or_default();
    let parameters = &update["tool_info"]["parameters"];
    let target = |fields: &[&str]| {
        fields
            .iter()
            .find_map(|field| parameters[*field].as_str())
            .map(str::to_owned)
    };
    let mut detail = ToolDetail::default();
    let tool = match name {
        "run_command" => ToolKind::Execute {
            command: target(&["CommandLine"]),
        },
        "write_file"
        | "replace_file_content"
        | "multi_replace_file_content"
        | "edit_file"
        | "delete_file" => {
            detail.target = target(&["Path", "TargetFile", "AbsolutePath"]);
            ToolKind::Edit
        }
        "read_file" | "view_file" => {
            detail.target = target(&["Path", "AbsolutePath"]);
            ToolKind::Read
        }
        "list_dir" | "find_by_name" | "grep_search" | "codebase_search" => {
            detail.target = target(&["Query", "Pattern", "SearchPath", "DirectoryPath"]);
            ToolKind::Search
        }
        "read_url_content" | "search_web" => {
            detail.target = target(&["Url", "Query"]);
            ToolKind::Fetch
        }
        other => {
            detail.name = Some(other.to_owned());
            ToolKind::Other
        }
    };
    let finished = match update["state"].as_str() {
        Some("DONE") => Some(true),
        Some("ERROR") => Some(false),
        _ => None,
    };
    Translated::Tool {
        step,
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
    executable: PathBuf,
    working_dir: PathBuf,
    /// The session's `--settings`: the rules of a worker or an Orchestrator.
    settings: String,
    /// An Orchestrator's own folder, removed with the session.
    folder: Option<SessionFolder>,
    model_args: Vec<String>,
    environment: Vec<EnvVar>,
    owner: ProcessOwner,
}

impl Launch {
    fn spec(&self, args: Vec<String>) -> ProcessSpec {
        ProcessSpec {
            executable: self.executable.clone(),
            args,
            working_dir: self.working_dir.clone(),
            environment: self.environment.clone(),
            owner: self.owner.clone(),
            options: Default::default(),
            io: ProcessIo::Pipes,
        }
    }

    fn probe_arguments() -> Vec<String> {
        vec!["--version".to_owned()]
    }

    /// One turn: stream-json both ways, the model, the rules, `--conversation
    /// <id>` once the conversation has one, and the empty `-p` last; the
    /// prompt comes from stdin.
    fn turn_arguments(&self, conversation_id: Option<&str>) -> Vec<String> {
        let mut args: Vec<String> = [
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend(self.model_args.iter().cloned());
        args.extend(["--settings".to_owned(), self.settings.clone()]);
        if let Some(conversation_id) = conversation_id {
            args.extend(["--conversation".to_owned(), conversation_id.to_owned()]);
        }
        args.extend(["-p".to_owned(), String::new()]);
        args
    }
}

/// The stdin of a turn: the prompt as one stream-json user message.
fn user_message(input: &str) -> String {
    let mut line = json!({"event": "user", "message": {"content": input}}).to_string();
    line.push('\n');
    line
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunKind {
    /// The readiness check, `agy --version`.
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
    /// The answer step being written, and its text so far.
    answer: Option<(u64, String)>,
    /// The last answer step's text, the result when the `result` has none.
    last_message: Option<String>,
    /// The `result`: its status and text.
    result: Option<(String, Option<String>)>,
    /// What the turn used.
    usage: Option<TurnUsage>,
    /// The tool steps whose start was reported this turn.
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
            answer: None,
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

    /// The lines of the answer step being written, which ends here.
    fn finish_answer(&mut self) -> Vec<String> {
        let Some((_, text)) = self.answer.take() else {
            return Vec::new();
        };
        let text = text.trim_end().to_owned();
        if text.is_empty() {
            return Vec::new();
        }
        let lines = text.lines().map(str::to_owned).collect();
        self.last_message = Some(text);
        lines
    }

    /// A fragment of the answer: the lines of a step that ended, this one or
    /// the one before it.
    fn answer_text(&mut self, step: u64, delta: &str, done: bool) -> Vec<String> {
        let mut lines = Vec::new();
        if self
            .answer
            .as_ref()
            .is_some_and(|(current, _)| *current != step)
        {
            lines = self.finish_answer();
        }
        self.answer
            .get_or_insert_with(|| (step, String::new()))
            .1
            .push_str(delta);
        if done {
            lines.extend(self.finish_answer());
        }
        lines
    }

    /// What a tool step reports: its start the first time the step is seen,
    /// then its end once it says how.
    fn tool_activity(
        &mut self,
        step: u64,
        tool: ToolKind,
        detail: ToolDetail,
        finished: Option<bool>,
    ) -> Vec<RuntimeActivity> {
        let call_id = format!("step-{step}");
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
    /// agy's conversation, once a turn has told it.
    conversation_id: Option<String>,
    /// The conversation the last `result` counted, and what it counted.
    counted: Option<(String, Spent)>,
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
            |_| Launch::probe_arguments(),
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
                "Antigravity was stopped before it was ready".to_owned(),
                RESTART_REMEDIATION,
            )
        } else {
            let code = exit_code_text(exit);
            Readiness::Failed(
                match &run.last_line {
                    Some(line) => format!(
                        "Antigravity is not ready (`agy --version` ended with {code}): {line}"
                    ),
                    None => format!("Antigravity is not ready (`agy --version` ended with {code})"),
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
                run,
                conversation_id,
                counted,
                ..
            } = &mut *state;
            let Some(run) = run.as_mut().filter(|run| run.id == run_id) else {
                return;
            };
            let (conversation, translated) = translate(line);
            if let Some(conversation) = conversation.as_ref().filter(|id| is_conversation_id(id)) {
                *conversation_id = Some(conversation.clone());
            }
            match translated {
                Translated::Text { step, delta, done } => {
                    outputs = run.answer_text(step, &delta, done);
                }
                Translated::Tool {
                    step,
                    tool,
                    detail,
                    finished,
                } => {
                    outputs = run.finish_answer();
                    activities = run.tool_activity(step, tool, detail, finished);
                }
                Translated::Result {
                    status,
                    response,
                    spent,
                } => {
                    outputs = run.finish_answer();
                    run.usage = spent.map(|now| turn_share(now, conversation.as_deref(), counted));
                    run.result = Some((status, response));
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
            .name("antigravity-turn-watchdog".to_owned())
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

    /// A turn's process is gone: reports the rest of its answer, what the
    /// turn used and its end.
    fn turn_exit(&self, run_id: u64, exit: &ProcessExit) {
        // From here the session takes the next turn, before this one's end is reported.
        let run = {
            let mut state = lock(&self.state);
            state.run.take_if(|run| run.id == run_id)
        };
        let Some(mut run) = run else {
            return;
        };
        if !run.silent {
            for text in run.finish_answer() {
                self.output(OutputStream::Stdout, text);
            }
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
        Some((status, response)) if status == SUCCESS_STATUS => TurnOutcome::Completed {
            result: response.clone().or_else(|| run.last_message.clone()),
        },
        _ if run.interrupted => failed(TurnFailureKind::Interrupted, TURN_INTERRUPTED.to_owned()),
        _ if run.stopped => failed(TurnFailureKind::ProcessExited, TURN_STOPPED.to_owned()),
        Some((status, response)) => failed(
            TurnFailureKind::RuntimeError,
            response.clone().unwrap_or_else(|| match &run.last_line {
                Some(line) => format!("Antigravity ended the turn with status {status}: {line}"),
                None => format!("Antigravity ended the turn with status {status}"),
            }),
        ),
        None => {
            let code = exit_code_text(exit);
            failed(
                TurnFailureKind::ProcessExited,
                match &run.last_line {
                    Some(line) => {
                        format!("Antigravity exited before finishing the turn ({code}): {line}")
                    }
                    None => format!("Antigravity exited before finishing the turn ({code})"),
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

struct AntigravitySession {
    shared: Arc<Shared>,
}

impl RuntimeSession for AntigravitySession {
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
                ("Antigravity was stopped".to_owned(), RESTART_REMEDIATION)
            }
            Readiness::Ready => return Ok(()),
            Readiness::Waiting => (
                format!(
                    "Antigravity did not answer `agy --version` within {} s",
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
                        return Err(send_failed("Antigravity is not ready yet", correlation_id));
                    }
                    Readiness::Failed(..) => {
                        return Err(send_failed("Antigravity did not start", correlation_id));
                    }
                }
                if state.run.is_some() || state.reported < state.runs {
                    return Err(turn_in_progress(correlation_id));
                }
            }
            shared.spawn_run(
                RunKind::Turn,
                |state| {
                    shared
                        .launch
                        .turn_arguments(state.conversation_id.as_deref())
                },
                correlation_id,
            )?
        };
        // The writes may block while the process does not read, so they happen
        // outside the transition lock, which `stop` needs.
        let delivered = handle
            .write_stdin(user_message(input).as_bytes(), correlation_id)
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
            "the input could not be written to Antigravity",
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

impl Drop for AntigravitySession {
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
        "Install Antigravity (in PowerShell: irm {INSTALLER_URL} | iex), or set \
         `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the full path of {EXECUTABLE}."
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
        format!("Antigravity did not take the input: {reason}"),
        correlation_id,
    )
    .with_remediation("Stop the agent and start it again.")
}

fn interrupt_failed(reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.interrupt_failed",
        ErrorCategory::Integration,
        format!("Antigravity did not take the interrupt: {reason}"),
        correlation_id,
    )
    .with_remediation("The turn keeps running; try again, or stop the agent.")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
