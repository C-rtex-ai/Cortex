//! Runtime adapter for Kilo (ADR 0048): the only place that knows the `kilo`
//! executable, its flags and its JSON events. The Core sees an
//! `AgentRuntime`; every process is launched and ended by the Process Manager
//! through `ProcessPort`, never by this crate.
//!
//! Protocol, verified against Kilo 7.8.32 (`@kilocode/cli`). The runtime is
//! `ProcessStrategy::PerTurn`: its ACP server never brought a prompt to the
//! model (ADR 0048), so each input is one `kilo run`.
//! - readiness: `kilo --version` (no model call), run once by `start`; its
//!   first line is the CLI's version, kept for `identity().cli_version`;
//! - a turn: `kilo run --format json [--model <provider/model>] [--session
//!   <id>]`, in the Project root. The prompt is the whole stdin, which is
//!   closed once written;
//! - the conversation is Kilo's session: every event carries its `sessionID`,
//!   and the next turn continues it with `--session`. An id with any
//!   character but `[A-Za-z0-9_]`, or starting with `-`, is not trusted as an
//!   argument and is ignored;
//! - output: one JSON event per stdout line. `text` (`part.text`) is the output
//!   for the user, and the last one is the turn's result; `tool_use` reports a
//!   tool call once it ended (`part.callID`, `part.tool`, `part.state.status`
//!   `completed` or `error`); `step_finish` counts what a step used
//!   (`part.tokens`, `part.cost`), and the last step of a turn has a `reason`
//!   other than `tool-calls`; `error` says the turn failed. A line that is not
//!   protocol JSON and every stderr line (its colours removed) pass through as
//!   `Output`;
//! - the process exits 0 when the turn ended well and 1 when it failed. One
//!   still alive 10 s after the turn's last step or its error is ended;
//! - interrupt and stop end the turn's process tree: its stdin is already
//!   closed, so there is nothing cooperative left to ask;
//! - permissions: every process gets `KILO_CONFIG_CONTENT` (Kilo's inline
//!   config; it ignores OpenCode's variables) with edits, commands and web
//!   fetches set to `ask`, over what that variable already held in Cortex's
//!   environment. Without `--auto`, which this adapter never passes, `kilo
//!   run` refuses whatever it would ask: until Cortex has its Permission
//!   System (V2), anything that would need approval is denied;
//! - usage (ADR 0047): the `step_finish` events of a turn add up to its
//!   `RuntimeEvent::Usage`, reported just before its `TurnEnded`.
//!
//! A turn ends when its process is gone, with one `TurnEnded`: completed (the
//! last `text` is the result) unless Kilo reported an error, interrupted if
//! `interrupt` ended it, else a runtime error with what Kilo said, else a
//! failure for the process exiting without finishing.
//!
//! The executable is `kilo.exe`: configured, the first one in `PATH`, or the
//! native binary of an npm global install, found next to the `kilo.cmd` npm
//! puts in `PATH` or in npm's default global folder. A configured path that is
//! not an `.exe` is refused: a launcher script needs a shell (Plan §47.5).

mod usage;

pub use usage::KiloUsage;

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
use cortex_domain::secret::Secret;
use cortex_domain::setup::{
    CommandOutcome, EnvironmentLocator, ExecutableLocator, InstallMethod, KnownFolder,
    RuntimeSetup, SignIn, SignInProbe, in_known_folder, strip_ansi,
};
use cortex_domain::terminal_session::{TerminalCli, start_terminal_session};
use cortex_domain::work::{RuntimeActivity, ToolDetail, ToolKind};
use serde_json::{Map, Value, json};

pub const RUNTIME_ID: &str = "kilo";
const EXECUTABLE: &str = "kilo.exe";
/// What an npm global install puts in `PATH`.
const NPM_SHIM: &str = "kilo.cmd";
/// Where an npm global install keeps the native binary, relative to its
/// prefix: the regular build, then the one for processors without AVX2.
const NPM_NATIVES: [[&str; 7]; 2] = [
    [
        "node_modules",
        "@kilocode",
        "cli",
        "node_modules",
        "@kilocode",
        "cli-windows-x64",
        "bin",
    ],
    [
        "node_modules",
        "@kilocode",
        "cli",
        "node_modules",
        "@kilocode",
        "cli-windows-x64-baseline",
        "bin",
    ],
];
/// The npm package Cortex installs (ADR 0015), the one this adapter was
/// verified against.
const NPM_PACKAGE: &str = "@kilocode/cli";
/// Kilo's own variable for inline config (JSON), which carries the rules.
const CONFIG_VARIABLE: &str = "KILO_CONFIG_CONTENT";
/// Edits, commands and web fetches ask instead of running; `kilo run` then
/// refuses what is asked.
const PERMISSION_POLICY: &str = r#"{"edit":"ask","bash":"ask","webfetch":"ask"}"#;
/// Every process of this runtime has its stdin closed from the start, so there
/// is nothing cooperative to wait for: the grace only lets one that is already
/// exiting finish.
const END_GRACE: Duration = Duration::from_millis(200);
/// How long a turn's process may outlive its last step or its error.
const EXIT_WATCHDOG: Duration = Duration::from_secs(10);
/// How long `stop` waits for the end of the run it cut to be reported.
const REPORT_TIMEOUT: Duration = Duration::from_secs(5);
/// What the user sees, and the failure says, for a turn ended by an interrupt.
const TURN_INTERRUPTED: &str = "Turn interrupted.";
const TURN_STOPPED: &str = "The agent was stopped during the turn.";
/// The only Agent config key this runtime understands.
const MODEL_KEY: &str = "model";
/// The `reason` of a step after which the turn goes on.
const TOOL_CALLS_REASON: &str = "tool-calls";
/// Characters of the last line kept to explain a failure.
const MAX_LINE_CHARS: usize = 300;
const MAX_SESSION_ID_CHARS: usize = 128;
/// Tool calls of one turn whose start is remembered, to report each once. A
/// turn past it stops reporting new calls instead of repeating known ones.
const MAX_TRACKED_CALLS: usize = 1024;
const RESTART_REMEDIATION: &str = "Start the agent again.";
const CHECK_REMEDIATION: &str =
    "Run `kilo --version` in a terminal to check that Kilo starts, then start the agent again.";

pub struct KiloRuntime {
    runtime_id: RuntimeId,
    executable: Option<PathBuf>,
    processes: Arc<dyn ProcessPort>,
    locator: Arc<dyn ExecutableLocator>,
    /// How long a turn's process may outlive its last step or its error.
    exit_watchdog: Duration,
    /// What `kilo --version` said at the last start that checked it.
    cli_version: Arc<Mutex<Option<String>>>,
}

impl KiloRuntime {
    /// `executable` is the configured path; `None` looks `kilo.exe` up in
    /// `PATH`, then behind an npm install, at every start and health check,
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
                    "The configured Kilo executable {} does not exist",
                    configured.display()
                ),
                correlation_id,
            )),
            Some(configured) if !is_exe(configured) => Err(CortexError::new(
                "runtime.invalid_config",
                ErrorCategory::User,
                format!(
                    "The configured Kilo executable {} is not an .exe",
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
                        "Kilo ({EXECUTABLE}) was not found in PATH, behind an npm `kilo` command or in npm's global folder"
                    ),
                    correlation_id,
                )
            }),
        }
    }
}

impl AgentRuntime for KiloRuntime {
    fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    fn contract_version(&self) -> u32 {
        RUNTIME_CONTRACT_VERSION
    }

    fn identity(&self) -> RuntimeIdentity {
        RuntimeIdentity {
            runtime_id: self.runtime_id.clone(),
            display_name: "Kilo".to_owned(),
            adapter_version: env!("CARGO_PKG_VERSION").to_owned(),
            cli_version: lock(&self.cli_version).clone(),
        }
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        // One process per turn, so no input can reach a turn that runs; the
        // turn's process ends it (interrupt), and its events arrive as it goes.
        // A terminal session is Kilo's own TUI, and an Orchestrator reaches
        // Cortex through its MCP server (ADR 0052).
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
                "provider/model as `kilo models` lists it (kilo/kilo-auto/free costs nothing); leave it out for Kilo's default"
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
            install: InstallMethod::NpmGlobal {
                package: NPM_PACKAGE,
            },
            manual_install: "npm install -g @kilocode/cli",
            docs_url: "https://github.com/Kilo-Org/kilocode#readme",
            version_args: &["--version"],
            probe_environment: &[],
            sign_in: SignInProbe {
                args: &["auth", "list"],
                read: read_sign_in,
            },
            sign_in_command: "kilo auth login",
            sign_in_required: false,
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
        let mut model_args = model_arguments(&request.config, correlation_id)?;
        let mut config = session_config(correlation_id)?;
        if orchestrator {
            model_args.extend(["--agent".to_owned(), ORCHESTRATOR_AGENT.to_owned()]);
            config = with_orchestrator(&config);
        }
        let executable = self.resolve_executable(correlation_id)?;
        let mut environment = request.environment;
        environment.push(EnvVar {
            name: CONFIG_VARIABLE.to_owned(),
            value: Secret::new(config),
        });
        let shared = Arc::new(Shared {
            events,
            processes: Arc::clone(&self.processes),
            launch: Launch {
                executable,
                working_dir: request.working_dir,
                model_args,
                environment,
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
        Ok(Box::new(KiloSession { shared }))
    }
}

impl KiloRuntime {
    /// Kilo's own TUI in a console (ADR 0052): `kilo [--model <m>] [--auto]`
    /// in the Project root, readiness being the first byte it draws (the
    /// shared `cortex_domain::terminal_session`). The same rules as a turn
    /// make edits, commands and web fetches ask, here the person in the TUI;
    /// YOLO adds `--auto`, which approves what the rules do not deny.
    fn start_terminal(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let mut args = model_arguments(&request.config, correlation_id)?;
        if yolo_requested(&request.environment) {
            args.push("--auto".to_owned());
        }
        let config = session_config(correlation_id)?;
        let executable = self.resolve_executable(correlation_id)?;
        let mut environment = request.environment;
        environment.push(EnvVar {
            name: CONFIG_VARIABLE.to_owned(),
            value: Secret::new(config),
        });
        start_terminal_session(
            self.processes.as_ref(),
            TERMINAL_CLI,
            ProcessSpec {
                executable,
                args,
                working_dir: request.working_dir,
                environment,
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

/// The Kilo agent an Orchestrator's turns run as (`kilo run --agent`).
const ORCHESTRATOR_AGENT: &str = "cortex-orchestrator";
/// What Kilo calls the Cortex MCP server: its tools are `cortex_<tool>`.
const CORTEX_SERVER: &str = "cortex";

/// An Orchestrator's config (ADR 0035, ADR 0052): `config` plus the Cortex
/// MCP server, reached through the variables the Core gives the process
/// (Kilo substitutes `{env:…}`, so the credential is in no config text), and
/// the agent its turns run as: the charter as its prompt, Cortex's tools and
/// the ones that read the project and the web (it researches itself,
/// WIT-58), nothing that edits or runs (`"*": false` also turns off the
/// person's own MCP servers).
fn with_orchestrator(config: &str) -> String {
    let mut config: Value =
        serde_json::from_str(config).expect("session_config wrote a JSON object");
    config["mcp"][CORTEX_SERVER] = json!({
        "type": "remote",
        "url": "{env:CORTEX_MCP_URL}",
        "headers": {"Authorization": "Bearer {env:CORTEX_MCP_TOKEN}"},
        "enabled": true,
    });
    config["agent"][ORCHESTRATOR_AGENT] = json!({
        "description": "Cortex Orchestrator: coordinates agents through Cortex",
        "mode": "primary",
        "prompt": ORCHESTRATOR_CHARTER,
        "tools": {
            "*": false,
            format!("{CORTEX_SERVER}_*"): true,
            "read": true,
            "glob": true,
            "grep": true,
            "list": true,
            "webfetch": true,
        },
        "permission": {"edit": "deny", "bash": "deny", "webfetch": "allow"},
    });
    config.to_string()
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

/// What a terminal session says when Kilo does not start.
const TERMINAL_CLI: TerminalCli = TerminalCli {
    name: "Kilo",
    remediation: CHECK_REMEDIATION,
};

/// `KILO_CONFIG_CONTENT` for a session, from Cortex's own one with the
/// adapter's rules over it, or why it cannot carry them.
fn session_config(correlation_id: &CorrelationId) -> Result<String, CortexError> {
    permission_config(std::env::var(CONFIG_VARIABLE).ok().as_deref()).ok_or_else(|| {
        CortexError::new(
            "runtime.invalid_config",
            ErrorCategory::User,
            format!(
                "{CONFIG_VARIABLE} in Cortex's environment is not a JSON object, so it cannot carry the rules that keep Kilo from changing files"
            ),
            correlation_id,
        )
        .with_remediation(format!(
            "Remove {CONFIG_VARIABLE} from Cortex's environment, or make it a JSON object, then start the agent again."
        ))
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
                format!("Kilo does not accept the agent config entry {key:?} = {value:?}"),
                correlation_id,
            )
            .with_remediation(format!(
                "Kilo agents accept only `{MODEL_KEY}` (provider/model as `kilo models` lists it); \
                 remove the other entries."
            )));
        }
        args.extend(["--model".to_owned(), value.trim().to_owned()]);
    }
    Ok(args)
}

/// The value of `KILO_CONFIG_CONTENT` for the session: `base` (what Cortex's
/// own environment held) with the adapter's rules over its `permission`.
/// `None` when `base` is not a JSON object, which could not carry them.
fn permission_config(base: Option<&str>) -> Option<String> {
    let mut config = match base.map(serde_json::from_str::<Value>) {
        None => json!({}),
        Some(Ok(config @ Value::Object(_))) => config,
        Some(_) => return None,
    };
    let mut permission = match config.get("permission") {
        Some(Value::Object(existing)) => existing.clone(),
        _ => Map::new(),
    };
    if let Ok(Value::Object(policy)) = serde_json::from_str::<Value>(PERMISSION_POLICY) {
        permission.extend(policy);
    }
    config["permission"] = Value::Object(permission);
    Some(config.to_string())
}

fn is_exe(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
}

/// The first `kilo.exe` of the search path, else the native binary behind a
/// `kilo.cmd` of the search path, else the one in npm's default global folder.
fn locate(locator: &dyn ExecutableLocator) -> Option<PathBuf> {
    let dirs = locator.search_path();
    dirs.iter()
        .map(|dir| dir.join(EXECUTABLE))
        .find(|candidate| candidate.is_file())
        .or_else(|| {
            dirs.iter()
                .filter(|dir| dir.join(NPM_SHIM).is_file())
                .flat_map(|dir| npm_natives(dir))
                .find(|candidate| candidate.is_file())
        })
        .or_else(|| {
            in_known_folder(locator, KnownFolder::RoamingAppData, &["npm"])
                .and_then(|npm| npm_natives(&npm).find(|candidate| candidate.is_file()))
        })
}

/// Where an npm global install in `prefix` keeps the native binary.
fn npm_natives(prefix: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    NPM_NATIVES.iter().map(move |layout| {
        layout
            .iter()
            .fold(prefix.to_path_buf(), |dir, part| dir.join(part))
            .join(EXECUTABLE)
    })
}

/// The names `kilo models` prints, one `provider/model` per line. Any other
/// line, such as a banner or a warning, is not a name.
fn read_models(outcome: &CommandOutcome) -> Vec<String> {
    strip_ansi(&outcome.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| is_model_name(line))
        .map(str::to_owned)
        .collect()
}

fn is_model_name(line: &str) -> bool {
    let Some((provider, model)) = line.split_once('/') else {
        return false;
    };
    !provider.is_empty() && !model.is_empty() && !line.contains(char::is_whitespace)
}

/// `kilo auth list` exits 0 either way and ends with `N credentials` (with
/// colour codes even in a pipe): one or more is a provider signed in. Provider
/// names are not read.
fn read_sign_in(outcome: &CommandOutcome) -> SignIn {
    if outcome.exit_code != Some(0) {
        return SignIn::Unknown;
    }
    let text = strip_ansi(&outcome.stdout);
    let count = text.lines().rev().find_map(|line| {
        let line = line.trim();
        let number = line
            .strip_suffix("credentials")
            .or_else(|| line.strip_suffix("credential"))?;
        number
            .trim()
            .rsplit(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|digits| digits.parse::<u32>().ok())
    });
    match count {
        Some(0) => SignIn::SignedOut,
        Some(_) => SignIn::SignedIn,
        None => SignIn::Unknown,
    }
}

/// A Kilo session id (`ses_…`); anything else is not passed to the CLI. One
/// starting with `-` would be read as a flag.
fn is_session_id(id: &str) -> bool {
    id.len() <= MAX_SESSION_ID_CHARS
        && id.starts_with(|character: char| character.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// What a turn used, as its `step_finish` events count it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spent {
    /// Tokens read, cached or not.
    input_tokens: u64,
    /// Output and reasoning tokens.
    output_tokens: u64,
    /// `None` once a step came without its cost.
    cost_usd: Option<f64>,
}

impl Spent {
    /// What one `step_finish` counted; `None` without its tokens.
    fn of_step(part: &Value) -> Option<Self> {
        let tokens = part["tokens"].as_object()?;
        let count = |value: &Value| value.as_u64().unwrap_or(0);
        Some(Self {
            input_tokens: count(&tokens["input"])
                + count(&part["tokens"]["cache"]["read"])
                + count(&part["tokens"]["cache"]["write"]),
            output_tokens: count(&tokens["output"]) + count(&tokens["reasoning"]),
            cost_usd: part["cost"]
                .as_f64()
                .filter(|cost| cost.is_finite() && *cost >= 0.0),
        })
    }

    fn plus(self, other: Self) -> Self {
        Self {
            input_tokens: self.input_tokens.saturating_add(other.input_tokens),
            output_tokens: self.output_tokens.saturating_add(other.output_tokens),
            cost_usd: self.cost_usd.zip(other.cost_usd).map(|(a, b)| a + b),
        }
    }

    fn usage(self) -> TurnUsage {
        TurnUsage {
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            cost_usd: self.cost_usd,
        }
    }
}

/// What one stdout line of a turn means to Cortex.
#[derive(Debug, PartialEq)]
enum Translated {
    /// A `text` part: text for the user.
    Message(String),
    /// A tool call that ended.
    Tool {
        call_id: String,
        tool: ToolKind,
        detail: ToolDetail,
        succeeded: Option<bool>,
        /// What a command printed.
        output: Option<String>,
    },
    /// A `step_finish`: what the step used, and whether the turn goes on.
    Step { spent: Option<Spent>, last: bool },
    /// An `error`: the turn failed, with what Kilo said.
    Error(String),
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
    let session = message["sessionID"].as_str().map(str::to_owned);
    let part = &message["part"];
    let translated = match message["type"].as_str() {
        Some("text") => part["text"].as_str().map_or(Translated::Nothing, |text| {
            Translated::Message(text.to_owned())
        }),
        Some("tool_use") => tool_part(part),
        Some("step_finish") => Translated::Step {
            spent: Spent::of_step(part),
            last: part["reason"].as_str() != Some(TOOL_CALLS_REASON),
        },
        Some("error") => Translated::Error(error_message(&message["error"])),
        _ => Translated::Nothing,
    };
    (session, translated)
}

/// A tool part: what kind of call it was, what it acted on and how it ended.
fn tool_part(part: &Value) -> Translated {
    let Some(call_id) = part["callID"].as_str() else {
        return Translated::Nothing;
    };
    let state = &part["state"];
    let input = &state["input"];
    let target = |field: &str| input[field].as_str().map(str::to_owned);
    let name = part["tool"].as_str().unwrap_or_default();
    let mut detail = ToolDetail::default();
    let tool = match name {
        "bash" => ToolKind::Execute {
            command: target("command"),
        },
        "read" => {
            detail.target = target("filePath");
            ToolKind::Read
        }
        "write" | "edit" | "multiedit" | "patch" => {
            detail.target = target("filePath");
            ToolKind::Edit
        }
        "glob" | "grep" | "list" => {
            detail.target = target("pattern").or_else(|| target("path"));
            ToolKind::Search
        }
        "webfetch" | "websearch" => {
            detail.target = target("url").or_else(|| target("query"));
            ToolKind::Fetch
        }
        "todowrite" | "todoread" => ToolKind::Plan,
        other => {
            detail.name = Some(other.to_owned());
            ToolKind::Other
        }
    };
    let succeeded = match state["status"].as_str() {
        Some("completed") => Some(true),
        Some("error") => Some(false),
        _ => None,
    };
    let output = match &tool {
        ToolKind::Execute { .. } if succeeded.is_some() => state["output"]
            .as_str()
            .filter(|output| !output.trim().is_empty())
            .map(str::to_owned),
        _ => None,
    };
    Translated::Tool {
        call_id: call_id.to_owned(),
        tool,
        detail,
        succeeded,
        output,
    }
}

/// What Kilo said about a failure: a text, or an object with its message.
fn error_message(error: &Value) -> String {
    error
        .as_str()
        .or_else(|| error["message"].as_str())
        .or_else(|| error["data"]["message"].as_str())
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .unwrap_or("unknown error")
        .to_owned()
}

fn clip(line: &str) -> String {
    line.chars().take(MAX_LINE_CHARS).collect()
}

/// What a session launches its processes with.
struct Launch {
    executable: PathBuf,
    working_dir: PathBuf,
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

    /// One turn: JSON events, the model, then `--session <id>` once the
    /// conversation has one; the prompt comes from stdin.
    fn turn_arguments(&self, session_id: Option<&str>) -> Vec<String> {
        let mut args: Vec<String> = ["run", "--format", "json"].map(str::to_owned).to_vec();
        args.extend(self.model_args.iter().cloned());
        if let Some(session_id) = session_id {
            args.extend(["--session".to_owned(), session_id.to_owned()]);
        }
        args
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunKind {
    /// The readiness check, `kilo --version`.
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
    /// The last `text`: the turn's result.
    last_message: Option<String>,
    /// Kilo said the turn is over: its last step, or an error.
    done: bool,
    /// What an `error` event said.
    error: Option<String>,
    /// What the turn's steps used so far.
    spent: Option<Spent>,
    /// The tool calls reported this turn.
    reported_calls: HashSet<String>,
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
            done: false,
            error: None,
            spent: None,
            reported_calls: HashSet::new(),
            watched: false,
            interrupted: false,
            stopped: false,
            silent: false,
        }
    }

    fn handle(&self) -> Option<Arc<dyn ProcessHandle>> {
        self.process.as_ref().map(|(_, handle)| Arc::clone(handle))
    }

    /// The activity of a tool call that ended: its start and its end, once.
    fn tool_activity(
        &mut self,
        call_id: String,
        tool: ToolKind,
        detail: ToolDetail,
        succeeded: Option<bool>,
        output: Option<String>,
    ) -> Vec<RuntimeActivity> {
        if self.reported_calls.contains(&call_id) || self.reported_calls.len() >= MAX_TRACKED_CALLS
        {
            return Vec::new();
        }
        self.reported_calls.insert(call_id.clone());
        let mut activities = vec![RuntimeActivity::ToolStarted {
            call_id: call_id.clone(),
            tool,
            detail,
        }];
        if let Some(succeeded) = succeeded {
            activities.push(RuntimeActivity::ToolFinished {
                call_id,
                succeeded,
                output,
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
    /// Kilo's session of the conversation, once a turn has told it.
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
                "Kilo was stopped before it was ready".to_owned(),
                RESTART_REMEDIATION,
            )
        } else {
            let code = exit_code_text(exit);
            Readiness::Failed(
                match &run.last_line {
                    Some(line) => {
                        format!("Kilo is not ready (`kilo --version` ended with {code}): {line}")
                    }
                    None => format!("Kilo is not ready (`kilo --version` ended with {code})"),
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
                    succeeded,
                    output,
                } => activities = run.tool_activity(call_id, tool, detail, succeeded, output),
                Translated::Step { spent, last } => {
                    if let Some(spent) = spent {
                        run.spent = Some(run.spent.map_or(spent, |sum| sum.plus(spent)));
                    }
                    if last {
                        run.done = true;
                        watch = true;
                    }
                }
                Translated::Error(message) => {
                    run.error.get_or_insert(message);
                    run.done = true;
                    watch = true;
                }
                Translated::Nothing => {}
                Translated::Unparsed => outputs.push(line.to_owned()),
            }
            if watch {
                watch = !run.watched;
                run.watched = true;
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

    /// Ends the turn's process if it is still alive well after Kilo said the
    /// turn is over, so none lingers between turns. On a thread of its own:
    /// the observer may not stop the process it reports.
    fn arm_watchdog(self: &Arc<Self>, run_id: u64) {
        let shared = Arc::clone(self);
        // A thread that cannot start leaves the process to exit by itself.
        let _ = thread::Builder::new()
            .name("kilo-turn-watchdog".to_owned())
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
            if let Some(spent) = run.spent {
                self.events.on_event(RuntimeEvent::Usage(spent.usage()));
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
    let ended_well = run.done || (exit.exit_code == Some(0) && !run.interrupted && !run.stopped);
    if run.error.is_none() && ended_well {
        TurnOutcome::Completed {
            result: run.last_message.clone(),
        }
    } else if run.interrupted {
        failed(TurnFailureKind::Interrupted, TURN_INTERRUPTED.to_owned())
    } else if run.stopped {
        failed(TurnFailureKind::ProcessExited, TURN_STOPPED.to_owned())
    } else if let Some(message) = &run.error {
        failed(TurnFailureKind::RuntimeError, message.clone())
    } else {
        let code = exit_code_text(exit);
        failed(
            TurnFailureKind::ProcessExited,
            match &run.last_line {
                Some(line) => format!("Kilo exited before finishing the turn ({code}): {line}"),
                None => format!("Kilo exited before finishing the turn ({code})"),
            },
        )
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

struct KiloSession {
    shared: Arc<Shared>,
}

impl RuntimeSession for KiloSession {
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
                ("Kilo was stopped".to_owned(), RESTART_REMEDIATION)
            }
            Readiness::Ready => return Ok(()),
            Readiness::Waiting => (
                format!(
                    "Kilo did not answer `kilo --version` within {} s",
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
                        return Err(send_failed("Kilo is not ready yet", correlation_id));
                    }
                    Readiness::Failed(..) => {
                        return Err(send_failed("Kilo did not start", correlation_id));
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
        Err(send_failed("the input could not be written to Kilo", correlation_id).with_cause(error))
    }

    /// Ends the turn's process tree; the turn then ends with a `TurnEnded`
    /// failed as interrupted, which the observer reports as for any other exit.
    /// Once Kilo said the turn is over, only its process is left, and it is
    /// not interrupted.
    fn interrupt(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let shared = &self.shared;
        let handle = {
            let _transition = lock(&shared.transition);
            let mut state = lock(&shared.state);
            if state.stopping {
                return Err(interrupt_failed("the session has ended", correlation_id));
            }
            match state.run.as_mut() {
                Some(run) if run.kind == RunKind::Turn && !run.done && !run.interrupted => {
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
        shared.events.on_event(RuntimeEvent::Exited(exit));
        *stopped = Some(exit);
        Ok(exit)
    }
}

impl Drop for KiloSession {
    /// A session let go while a process runs ends its tree: the handle's drop.
    fn drop(&mut self) {
        let run = lock(&self.shared.state).run.take();
        drop(run);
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
        "Install Kilo (`npm install -g {NPM_PACKAGE}`), or set `runtimes.{RUNTIME_ID}.executable` in \
         Cortex's config.json to the full path of {EXECUTABLE}."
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
        format!("Kilo did not take the input: {reason}"),
        correlation_id,
    )
    .with_remediation("Stop the agent and start it again.")
}

fn interrupt_failed(reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.interrupt_failed",
        ErrorCategory::Integration,
        format!("Kilo did not take the interrupt: {reason}"),
        correlation_id,
    )
    .with_remediation("The turn keeps running; try again, or stop the agent.")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
