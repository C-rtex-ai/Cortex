//! Runtime adapter for Claude Code (Plan §10, §11): the only place that knows
//! the `claude` executable, its flags and its stream-json protocol. The Core
//! sees an `AgentRuntime`; the process is launched and ended by the Process
//! Manager through `ProcessPort`, never by this crate.
//!
//! Protocol, verified against Claude Code 2.1.295 (ADR 0003, ADR 0009):
//! - one long-lived process per session:
//!   `claude -p --input-format stream-json --output-format stream-json
//!   --verbose --permission-prompts host --permission-prompt-tool stdio
//!   [--model <model>]`, in the Project root;
//! - readiness: an `initialize` control request, answered by a
//!   `control_response` without calling the model (its payload holds the
//!   user's account, which is never read);
//! - input: one `{"type":"user",...}` JSON line per message; a message sent
//!   while a turn runs is queued by the CLI;
//! - output: JSON lines; `assistant` text blocks are the output for the user,
//!   the first message of a session is followed by `system`/`init`, whose
//!   `claude_code_version` is the CLI's version;
//! - activity (ADR 0018), reported in stream order with the text: the
//!   `tool_use` blocks of `assistant` messages (`id`, `name`, `input.command`
//!   of `Bash`/`PowerShell`; `TodoWrite`'s `input.todos[].status` is the plan),
//!   the `tool_result` blocks of `user` messages (`tool_use_id`, `is_error`),
//!   and the `system` message with `subtype` `permission_denied` that the CLI
//!   writes when a tool needs an approval the session cannot give (verified
//!   against 2.1.301, which wrote it before the failed `tool_result`); nothing
//!   is inferred from free text;
//! - turn end: every turn ends with exactly one `result`: `is_error` false is
//!   a completed turn (`result` is its final text), `is_error` true a failed
//!   one (`result` may be missing; `terminal_reason: "aborted_streaming"` is a
//!   turn ended by an interrupt);
//! - interrupt: a `control_request` with `{"subtype":"interrupt"}`, answered at
//!   once by a `control_response` with the same `request_id`; the running turn
//!   then ends with an aborted `result` and the session takes the next input
//!   (an interrupt while idle is answered and does nothing);
//! - model (S13.1, ADR 0030): a `control_request` `{"subtype":"set_model",
//!   "model":<name>}` between turns, answered by a `control_response` whose
//!   `response.model` is the resolved id (verified against 2.1.310: `opus` →
//!   `claude-opus-5-5`; an error answer has `subtype: "error"`);
//! - permissions (S13.1, ADR 0030): under `--permission-prompts host
//!   --permission-prompt-tool stdio` the CLI
//!   writes a `control_request` `{"subtype":"can_use_tool","tool_name",
//!   "input","tool_use_id","description","blocked_path",...}` and waits; the
//!   Core's answer goes back as a `control_response` with `{"behavior":
//!   "allow","updatedInput":<the input unchanged>}` or `{"behavior":"deny",
//!   "message"}`. A `control_cancel_request` withdraws one. Verified against
//!   2.1.312: both answers are honoured; without `--permission-prompt-tool
//!   stdio` the CLI sends no request and denies the tool itself;
//! - stop: closing stdin makes it exit with code 0;
//! - skills (ADR 0014): the Agent's active skills are an index appended to the
//!   system prompt, `--append-system-prompt <index>`, in both modes: one line
//!   per skill with the path of its content, which the agent reads when the
//!   work matches. The CLI refuses to read outside the Project root without
//!   approval (verified against 2.1.296: denied under `--permission-prompts
//!   none`), so each skill's folder is also an `--add-dir`: that makes it
//!   readable, and editing it still needs the approval only Cortex gives. No
//!   tool is allowed and no permission flag is added for a skill.
//!
//! Orchestrator role (ADR 0035), a structured session with, besides the flags
//! above: `--tools ""` (no built-in tool at all; verified against 2.1.316,
//! whose `system`/`init` message then lists none), `--strict-mcp-config
//! --mcp-config <json>` (the Cortex MCP server is the only one, named `cortex`
//! so its tools are `mcp__cortex__*`; the URL and the credential are
//! `${CORTEX_MCP_URL}` and `${CORTEX_MCP_TOKEN}`, which the CLI expands from
//! the process environment, so the credential is never on the command line) and
//! `--append-system-prompt` with the charter. The Core also denies, host-side,
//! every tool request that is not a Cortex tool, so the flags are the second
//! lock and not the only one. No skill is delivered: there is no tool to read it.
//!
//! Terminal mode (ADR 0006), the same executable in a pseudoconsole:
//! `claude [--model <model>]` without `-p`, in the Project root, which is the
//! CLI's own interactive interface. This CLI has no structured channel in
//! that mode (`--input-format`/`--output-format` only work with `-p`), so the
//! terminal is the whole interface: readiness is the first byte the console
//! prints, input is typed into the console, and permission prompts and the
//! workspace-trust dialog are the CLI's own, answered by the user there
//! (`--permission-prompts` only applies to `-p`). The session itself (first
//! byte, input, resize, stop) is the shared `cortex_domain::terminal_session`.
//!
//! Repository guard (WIT-57, ADR 0056), last on a structured session's line:
//! `--settings` with `"disableAllHooks":true` when the Project's
//! `.claude/settings*.json` declares hooks or plugins, and
//! `"disabledMcpjsonServers":[...]` with the names of its `.mcp.json`;
//! `--strict-mcp-config` when that `.mcp.json` cannot be read.
//! Verified against 2.1.332 in a folder the CLI does not trust: it ignores
//! the folder's `permissions.allow`, but still runs the hooks of its
//! `.claude/settings.json` and starts the stdio servers of its `.mcp.json`,
//! with no prompt, so a cloned repository would run a command as the Agent
//! starts. `--setting-sources user` also stops that, but it drops the
//! Project's `CLAUDE.md` too. A terminal session keeps the CLI's own trust
//! dialog and gets no guard.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cortex_domain::agent::{AgentConfig, AgentRole, InteractionMode};
use cortex_domain::approval::{PermissionAnswer, ToolRequest};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, ProcessId, RuntimeId};
use cortex_domain::ports::{ProcessHandle, ProcessObserver, ProcessPort};
use cortex_domain::process::{OutputStream, ProcessExit, ProcessIo, ProcessOwner, ProcessSpec};
use cortex_domain::runtime::{
    ABORT_GRACE, AgentRuntime, HealthReport, ModelOptions, ModelSupport, ORCHESTRATOR_CHARTER,
    RUNTIME_CONTRACT_VERSION, RuntimeCapabilities, RuntimeEvent, RuntimeEventSink, RuntimeIdentity,
    RuntimeSession, RuntimeStartRequest, TurnFailure, TurnFailureKind, TurnOutcome, TurnUsage,
    yolo_requested,
};
use cortex_domain::setup::{
    CommandOutcome, EnvironmentLocator, ExecutableLocator, InstallMethod, KnownFolder,
    RuntimeSetup, SignIn, SignInProbe, find_in_dirs, in_known_folder,
};
use cortex_domain::skill::{SkillRef, skill_index};
use cortex_domain::terminal_session::{TerminalCli, start_terminal_session};

mod trust_prompt;
use cortex_domain::work::{PlanStepStatus, RuntimeActivity, ToolDetail, ToolKind};
use serde_json::{Value, json};
use trust_prompt::TrustPromptWatch;

pub const RUNTIME_ID: &str = "claude-code";
/// The native installer's executable. An npm install only provides a `.cmd`
/// shim, which would need a shell (Plan §47.5): its path must be configured.
const EXECUTABLE: &str = "claude.exe";
/// What an npm install puts in `PATH` instead.
const NPM_SHIM: &str = "claude.cmd";
/// Where the CLI installs itself when its folder is not in `PATH`: the native
/// installer (`%USERPROFILE%\.local\bin`, which it does not add to `PATH`)
/// and a winget portable install (its links folder). Checked after `PATH`.
const KNOWN_LOCATIONS: [(KnownFolder, &[&str]); 2] = [
    (KnownFolder::UserProfile, &[".local", "bin", EXECUTABLE]),
    (
        KnownFolder::LocalAppData,
        &["Microsoft", "WinGet", "Links", EXECUTABLE],
    ),
];
/// The official install Cortex runs (ADR 0015): the winget package that
/// Anthropic's setup page lists, for the current user; winget checks the
/// download against the manifest's SHA-256.
const WINGET_PACKAGE: &str = "Anthropic.ClaudeCode";
const READY_REQUEST_ID: &str = "cortex-initialize";
/// Interrupt requests are `cortex-interrupt-<n>`, `n` counting from 1.
const INTERRUPT_REQUEST_PREFIX: &str = "cortex-interrupt-";
/// Model switches are `cortex-set-model-<n>`, numbered with the interrupts.
const SET_MODEL_REQUEST_PREFIX: &str = "cortex-set-model-";
/// Claude Code exits within a second of its stdin closing.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// The CLI answers an interrupt request at once; this is how long to wait.
const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(10);
/// How a terminal session names this CLI when it fails to start.
const TERMINAL_CLI: TerminalCli = TerminalCli {
    name: "Claude Code",
    remediation: START_REMEDIATION,
};
const START_REMEDIATION: &str =
    "Run `claude` in a terminal in the project directory to check that it starts and is logged in.";
/// What the user sees, and the failure says, for a turn ended by an interrupt.
const TURN_INTERRUPTED: &str = "Turn interrupted.";
/// The only Agent config key this runtime understands.
const MODEL_KEY: &str = "model";
/// Characters of the last stderr line kept to explain a failed startup.
const MAX_STDERR_CHARS: usize = 300;

pub struct ClaudeCodeRuntime {
    runtime_id: RuntimeId,
    executable: Option<PathBuf>,
    processes: Arc<dyn ProcessPort>,
    locator: Arc<dyn ExecutableLocator>,
    /// The CLI's version, once a session's handshake has told it.
    cli_version: Arc<Mutex<Option<String>>>,
    interrupt_timeout: Duration,
}

impl ClaudeCodeRuntime {
    /// `executable` is the configured path; `None` looks `claude.exe` up in
    /// `PATH`, then in its usual install folders, at every start and health
    /// check, through the process environment unless `with_locator` says
    /// otherwise.
    pub fn new(processes: Arc<dyn ProcessPort>, executable: Option<PathBuf>) -> Self {
        Self {
            runtime_id: RuntimeId::try_from(RUNTIME_ID.to_owned())
                .expect("the runtime id is a valid slug"),
            executable,
            processes,
            locator: Arc::new(EnvironmentLocator),
            cli_version: Arc::new(Mutex::new(None)),
            interrupt_timeout: INTERRUPT_TIMEOUT,
        }
    }

    /// Finds executables through `locator`: the composition root passes one
    /// that also sees the `PATH` the user has now (ADR 0015).
    pub fn with_locator(mut self, locator: Arc<dyn ExecutableLocator>) -> Self {
        self.locator = locator;
        self
    }

    fn resolve_executable(&self, correlation_id: &CorrelationId) -> Result<PathBuf, CortexError> {
        let found = match &self.executable {
            Some(configured) => configured.is_file().then(|| configured.clone()),
            None => locate(self.locator.as_ref()),
        };
        if found.is_none()
            && self.executable.is_none()
            && let Some(shim) = find_in_dirs(&self.locator.search_path(), NPM_SHIM)
        {
            // It is installed, only not in a form Cortex runs: never "missing",
            // so nothing installs a second copy.
            return Err(CortexError::new(
                "runtime.unsupported_install",
                ErrorCategory::Integration,
                format!(
                    "Claude Code is installed through npm ({}); Cortex runs only the native {EXECUTABLE}, never a .cmd launcher",
                    shim.display()
                ),
                correlation_id,
            )
            .with_remediation(format!(
                "Set `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the {EXECUTABLE} of that install, \
                 or move to the native installer yourself; Cortex does not install a second copy."
            )));
        }
        found.ok_or_else(|| {
            let message = match &self.executable {
                Some(configured) => format!(
                    "The configured Claude Code executable {} does not exist",
                    configured.display()
                ),
                None => format!(
                    "Claude Code ({EXECUTABLE}) was not found in PATH or in its usual install folders"
                ),
            };
            CortexError::new(
                "runtime.not_installed",
                ErrorCategory::Integration,
                message,
                correlation_id,
            )
            .with_remediation(format!(
                "Install Claude Code from Cortex's Runtimes screen, with winget or with its native installer, or set \
                 `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the full path of {EXECUTABLE}."
            ))
        })
    }
}

impl AgentRuntime for ClaudeCodeRuntime {
    fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    fn contract_version(&self) -> u32 {
        RUNTIME_CONTRACT_VERSION
    }

    fn identity(&self) -> RuntimeIdentity {
        RuntimeIdentity {
            runtime_id: self.runtime_id.clone(),
            display_name: "Claude Code".to_owned(),
            adapter_version: env!("CARGO_PKG_VERSION").to_owned(),
            cli_version: lock(&self.cli_version).clone(),
        }
    }

    fn models(&self) -> ModelSupport {
        ModelSupport {
            selectable: true,
            hint: Some("Model name or alias passed to Claude Code, e.g. sonnet".to_owned()),
            // `--model` takes these aliases (the CLI help: "an alias for the latest model").
            options: ModelOptions::Fixed(&["sonnet", "opus", "haiku", "fable"]),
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
            install: InstallMethod::Winget {
                package_id: WINGET_PACKAGE,
            },
            manual_install: "winget install Anthropic.ClaudeCode",
            docs_url: "https://code.claude.com/docs/en/setup",
            version_args: &["--version"],
            probe_environment: &[("DISABLE_AUTOUPDATER", "1")],
            sign_in: SignInProbe {
                args: &["auth", "status", "--json"],
                read: read_sign_in,
            },
            sign_in_command: "claude auth login",
            sign_in_required: true,
            configured_executable: self.executable.clone(),
        })
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        // A structured session is one persistent process that queues the input
        // sent during a turn, reports each turn's end and takes an interrupt;
        // a terminal session has none of those, only the console.
        RuntimeCapabilities {
            interactive_terminal: true,
            interactive_input: true,
            interrupt: true,
            streaming: true,
            turn_completion: true,
            skills: true,
            context_handoff: true,
            model_switching: true,
            permission_prompts: true,
            orchestrator_role: true,
            // Its Bash tool runs the `cortex` command (WIT-22), checked with
            // the real CLI in `cortex-bootstrap/tests/collaboration_real.rs`.
            cortex_cli: true,
            ..RuntimeCapabilities::default()
        }
    }

    fn start(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let terminal = request.interaction == InteractionMode::Terminal;
        let orchestrator = request.role == AgentRole::Orchestrator;
        if orchestrator && terminal {
            // The terminal is the CLI's own interface, with all its tools.
            return Err(orchestrator_in_terminal(correlation_id));
        }
        let mut args = if terminal {
            model_arguments(&request.config, correlation_id)?
        } else {
            arguments(&request.config, correlation_id)?
        };
        if orchestrator {
            args.extend(orchestrator_arguments());
        } else {
            args.extend(skill_arguments(&request.skills));
        }
        if !terminal {
            args.extend(repository_guard_arguments(
                &request.working_dir,
                orchestrator,
            ));
        }
        // A terminal asks the person itself: YOLO starts it without the questions.
        if terminal && yolo_requested(&request.environment) {
            args.push("--dangerously-skip-permissions".to_owned());
        }
        let executable = self.resolve_executable(correlation_id)?;
        let spec = ProcessSpec {
            executable,
            args,
            working_dir: request.working_dir,
            environment: request.environment,
            owner: ProcessOwner {
                session_id: request.session_id,
                agent_id: request.agent_id,
            },
            options: Default::default(),
            io: ProcessIo::Pipes,
        };
        if terminal {
            // No handshake to send: the CLI draws its interface when it is up,
            // its folder-trust question first in a folder never trusted.
            return start_terminal_session(
                self.processes.as_ref(),
                TERMINAL_CLI,
                spec,
                request.terminal_size,
                Arc::new(TrustPromptWatch::new(events)),
                correlation_id,
            );
        }
        let protocol = Arc::new(Protocol::new(events, Arc::clone(&self.cli_version)));
        let process = self
            .processes
            .spawn(spec, protocol.clone(), correlation_id)?;
        if let Err(error) = process.write_stdin(&json_line(&initialize_request()), correlation_id) {
            // It ended before reading anything (a bad flag, for example):
            // reported like an exit during the handshake, with its reason.
            let exit = process.stop(STOP_GRACE, correlation_id)?;
            return Err(start_failed(protocol.exit_reason(&exit), correlation_id).with_cause(error));
        }
        Ok(Box::new(ClaudeCodeSession {
            process,
            protocol,
            interrupt_timeout: self.interrupt_timeout,
        }))
    }
}

/// The command line for an Agent's config; only `model` is understood.
fn arguments(
    config: &AgentConfig,
    correlation_id: &CorrelationId,
) -> Result<Vec<String>, CortexError> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        // Every permission prompt comes to Cortex as a `can_use_tool` control
        // request, which the Core answers (S13.1, ADR 0030). `host` alone
        // denies them in place ("requires approval"): stdio is the host here.
        "--permission-prompts",
        "host",
        "--permission-prompt-tool",
        "stdio",
    ]
    .map(str::to_owned)
    .to_vec();
    args.extend(model_arguments(config, correlation_id)?);
    Ok(args)
}

/// The flags that keep the Project's own files from running a command when a
/// structured session starts (see the module notes): every hook off when the
/// Project's settings could bring one, and each server of the Project's
/// `.mcp.json` disabled by name, so the user's own servers and `CLAUDE.md`
/// stay. A `.mcp.json` that exists but cannot be read as JSON leaves only the
/// servers Cortex passes. An Orchestrator already has only Cortex's server.
/// Nothing at all when the Project has neither.
///
/// shortcut: only `<working_dir>/.mcp.json` and `<working_dir>/.claude` are
/// read; if the CLI ever reads them from a parent folder, read those too.
fn repository_guard_arguments(working_dir: &Path, orchestrator: bool) -> Vec<String> {
    let mut settings = serde_json::Map::new();
    if project_may_bring_hooks(working_dir) {
        settings.insert("disableAllHooks".to_owned(), Value::Bool(true));
    }
    let mut strict = false;
    if !orchestrator {
        match fs::read_to_string(working_dir.join(".mcp.json")) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => strict = true,
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(config) => match config.get("mcpServers") {
                    None => {}
                    Some(Value::Object(servers)) => {
                        let names: Vec<&String> = servers.keys().collect();
                        settings.insert("disabledMcpjsonServers".to_owned(), json!(names));
                    }
                    Some(_) => strict = true,
                },
                Err(_) => strict = true,
            },
        }
    }
    let mut args = Vec::new();
    if !settings.is_empty() {
        args.extend(["--settings".to_owned(), Value::Object(settings).to_string()]);
    }
    if strict {
        args.push("--strict-mcp-config".to_owned());
    }
    args
}

/// Whether the Project's `.claude/settings.json` or `settings.local.json`
/// declares hooks, or plugins (which bring hooks of their own). The CLI
/// cannot turn off only the Project's hooks (`disableAllHooks` turns off the
/// user's too), so the user keeps theirs wherever the Project declares none.
/// A file that exists but cannot be read as a JSON object counts as one that
/// does: the CLI might read it.
fn project_may_bring_hooks(working_dir: &Path) -> bool {
    ["settings.json", "settings.local.json"].iter().any(|name| {
        match fs::read_to_string(working_dir.join(".claude").join(name)) {
            Err(error) if error.kind() == ErrorKind::NotFound => false,
            Err(_) => true,
            Ok(text) => match serde_json::from_str::<Value>(&text) {
                Ok(Value::Object(settings)) => {
                    ["hooks", "enabledPlugins", "extraKnownMarketplaces"]
                        .iter()
                        .any(|key| settings.get(*key).is_some_and(|value| !is_empty(value)))
                }
                _ => true,
            },
        }
    })
}

/// `null`, `{}`, `[]` or `""`.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Object(map) => map.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::String(text) => text.is_empty(),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

/// What the CLI calls the Cortex MCP server in an Orchestrator's session: its
/// tools are `mcp__cortex__<tool>`, which is what the Core's tool policy
/// recognises ([`cortex_domain::approval::CORTEX_TOOL_PREFIX`]).
const CORTEX_SERVER: &str = "cortex";
/// The built-in tools of an Orchestrator's session: reading and the web only.
const ORCHESTRATOR_TOOLS: &str = "Read,Glob,Grep,WebSearch,WebFetch";

/// The flags that make a structured session an Orchestrator's (ADR 0035): of
/// the built-in tools only those that read the project and the web (it
/// researches itself, WIT-58; the Core still answers each request), no MCP
/// server but Cortex's, reached through the variables the Core gives the
/// process, and the charter. The credential stays in the
/// environment; the command line holds only the placeholders.
fn orchestrator_arguments() -> Vec<String> {
    let servers = json!({
        "mcpServers": {
            CORTEX_SERVER: {
                "type": "http",
                "url": "${CORTEX_MCP_URL}",
                "headers": {"Authorization": "Bearer ${CORTEX_MCP_TOKEN}"},
            }
        }
    });
    [
        "--tools",
        ORCHESTRATOR_TOOLS,
        "--strict-mcp-config",
        "--mcp-config",
        &servers.to_string(),
        "--append-system-prompt",
        ORCHESTRATOR_CHARTER,
    ]
    .map(str::to_owned)
    .to_vec()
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

/// The flags of the Agent's config, which both modes share: only `model` is
/// understood.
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
                format!("Claude Code does not accept the agent config entry {key:?} = {value:?}"),
                correlation_id,
            )
            .with_remediation(format!(
                "Claude Code agents accept only `{MODEL_KEY}` (a model name or alias, e.g. \"sonnet\"); \
                 remove the other entries."
            )));
        }
        args.extend(["--model".to_owned(), value.trim().to_owned()]);
    }
    Ok(args)
}

/// The index of the Agent's active skills, appended to the system prompt, and
/// the folder of each, which the agent must be able to read; nothing without
/// skills.
fn skill_arguments(skills: &[SkillRef]) -> Vec<String> {
    let Some(index) = skill_index(skills) else {
        return Vec::new();
    };
    let mut args = vec!["--append-system-prompt".to_owned(), index];
    // One skill per folder, so no folder repeats.
    for folder in skills
        .iter()
        .filter_map(|skill| skill.content_path.parent())
    {
        args.extend(["--add-dir".to_owned(), folder.display().to_string()]);
    }
    args
}

/// The first `claude.exe` of the search path, else of the usual install
/// folders.
fn locate(locator: &dyn ExecutableLocator) -> Option<PathBuf> {
    find_in_dirs(&locator.search_path(), EXECUTABLE).or_else(|| {
        KNOWN_LOCATIONS
            .iter()
            .filter_map(|(folder, parts)| in_known_folder(locator, *folder, parts))
            .find(|candidate| candidate.is_file())
    })
}

/// `claude auth status --json` exits 0 when signed in and 1 when not; its
/// JSON says `loggedIn`. Nothing else of it (account, organization) is read.
fn read_sign_in(outcome: &CommandOutcome) -> SignIn {
    let logged_in = serde_json::from_str::<Value>(outcome.stdout.trim())
        .ok()
        .and_then(|status| status.get("loggedIn").and_then(Value::as_bool));
    match (outcome.exit_code, logged_in) {
        (Some(0), Some(true) | None) => SignIn::SignedIn,
        (Some(0 | 1), Some(false)) | (Some(1), None) => SignIn::SignedOut,
        _ => SignIn::Unknown,
    }
}

fn initialize_request() -> Value {
    json!({
        "type": "control_request",
        "request_id": READY_REQUEST_ID,
        "request": {"subtype": "initialize"},
    })
}

fn user_message(text: &str) -> Value {
    json!({
        "type": "user",
        "message": {"role": "user", "content": text},
    })
}

fn interrupt_request(request_id: &str) -> Value {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "interrupt"},
    })
}

fn set_model_request(request_id: &str, model: &str) -> Value {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "set_model", "model": model},
    })
}

/// The answer to the CLI's `can_use_tool` request `request_id`: an allow
/// gives the tool its input back unchanged; a deny carries the reason.
fn permission_response(request_id: &str, answer: &PermissionAnswer, input: &Value) -> Value {
    let response = match answer {
        PermissionAnswer::Allow => json!({"behavior": "allow", "updatedInput": input}),
        PermissionAnswer::Deny { message } => json!({"behavior": "deny", "message": message}),
    };
    json!({
        "type": "control_response",
        "response": {"subtype": "success", "request_id": request_id, "response": response},
    })
}

fn json_line(value: &Value) -> Vec<u8> {
    let mut line = value.to_string().into_bytes();
    line.push(b'\n');
    line
}

/// What one stdout line means to Cortex.
#[derive(Debug, PartialEq)]
enum Translated {
    /// The answer to the initialize request: ready.
    Ready,
    /// The initialize request was refused, with the reason.
    Refused(String),
    /// The answer to an interrupt or model request: its payload, or the
    /// CLI's reason when it refused.
    ControlAnswer {
        request_id: String,
        answer: Result<Value, String>,
    },
    /// A tool waits for the host's permission (`can_use_tool`).
    PermissionAsked(ToolRequest),
    /// The CLI no longer waits for the answer to this request.
    PermissionCancelled(String),
    /// The CLI's version, from the session's first message.
    CliVersion(String),
    /// What the content of an `assistant` or `user` message reported, in the
    /// order of its blocks: text for the user and tool activity.
    Content(Vec<Block>),
    /// A turn ended, with what the process spent so far when the CLI says.
    Turn(TurnEnd, Option<Spent>),
    /// Not used by Cortex yet.
    Nothing,
    /// Not protocol JSON: kept as it is, so nothing is lost silently.
    Unparsed,
}

/// One thing the content of a message reported.
#[derive(Debug, PartialEq, Eq)]
enum Block {
    /// A line of text for the user.
    Text(String),
    /// A tool call, its result or the plan, as the CLI wrote it.
    Activity(RuntimeActivity),
}

/// What the session's process spent so far, as a `result` counts it:
/// `modelUsage` and `total_cost_usd` add up every turn of the process
/// (checked on 2.1.329), so a turn's share is the difference to the last.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Spent {
    /// Tokens read, cached or not.
    input_tokens: u64,
    output_tokens: u64,
    /// At list price (`costBasis: "list"`), as the CLI computes it.
    cost_usd: Option<f64>,
}

/// The totals of a `result`; `None` without `modelUsage`.
fn spent(message: &Value) -> Option<Spent> {
    let models = message["modelUsage"].as_object()?;
    let count = |field: &str| -> u64 {
        models
            .values()
            .filter_map(|model| model[field].as_u64())
            .sum()
    };
    Some(Spent {
        input_tokens: count("inputTokens")
            + count("cacheReadInputTokens")
            + count("cacheCreationInputTokens"),
        output_tokens: count("outputTokens"),
        cost_usd: message["total_cost_usd"]
            .as_f64()
            .filter(|cost| cost.is_finite() && *cost >= 0.0),
    })
}

/// How a `result` message ended a turn.
#[derive(Debug, PartialEq, Eq)]
enum TurnEnd {
    /// The turn finished; its final text, when the CLI gives one.
    Completed(Option<String>),
    /// The turn failed; `aborted` when the CLI says an interrupt ended it.
    Failed { reason: String, aborted: bool },
}

fn translate(line: &str) -> Translated {
    if line.trim().is_empty() {
        return Translated::Nothing;
    }
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Translated::Unparsed;
    };
    match message["type"].as_str() {
        Some("control_response") => {
            let response = &message["response"];
            let reason = || {
                response["error"]
                    .as_str()
                    .unwrap_or("no reason given")
                    .to_owned()
            };
            if response["request_id"] == READY_REQUEST_ID {
                if response["subtype"] == "success" {
                    Translated::Ready
                } else {
                    Translated::Refused(reason())
                }
            } else if let Some(request_id) = response["request_id"].as_str().filter(|id| {
                id.starts_with(INTERRUPT_REQUEST_PREFIX) || id.starts_with(SET_MODEL_REQUEST_PREFIX)
            }) {
                Translated::ControlAnswer {
                    request_id: request_id.to_owned(),
                    answer: if response["subtype"] == "success" {
                        Ok(response["response"].clone())
                    } else {
                        Err(reason())
                    },
                }
            } else {
                Translated::Nothing
            }
        }
        // The CLI asks the host before a tool runs (`--permission-prompts
        // host --permission-prompt-tool stdio`, verified against 2.1.312).
        Some("control_request") if message["request"]["subtype"] == "can_use_tool" => {
            let request = &message["request"];
            match (
                message["request_id"].as_str(),
                request["tool_name"].as_str(),
            ) {
                (Some(request_id), Some(tool)) => Translated::PermissionAsked(ToolRequest {
                    request_id: request_id.to_owned(),
                    tool: tool.to_owned(),
                    input: request["input"].clone(),
                    blocked_path: request["blocked_path"].as_str().map(str::to_owned),
                    description: request["description"].as_str().map(str::to_owned),
                }),
                _ => Translated::Unparsed,
            }
        }
        Some("control_cancel_request") => message["request_id"]
            .as_str()
            .map_or(Translated::Nothing, |request_id| {
                Translated::PermissionCancelled(request_id.to_owned())
            }),
        Some("system") if message["subtype"] == "init" => message["claude_code_version"]
            .as_str()
            .map_or(Translated::Nothing, |version| {
                Translated::CliVersion(version.to_owned())
            }),
        // The CLI says so itself, with a message of its own, when it denies a
        // tool for want of an approval (verified against 2.1.301).
        Some("system") if message["subtype"] == "permission_denied" => {
            Translated::Content(vec![Block::Activity(RuntimeActivity::PermissionDenied {
                call_id: message["tool_use_id"].as_str().map(str::to_owned),
            })])
        }
        Some("assistant") => Translated::Content(assistant_blocks(&message)),
        Some("user") => Translated::Content(tool_results(&message)),
        Some("result") => {
            let failed = message["is_error"] == true
                || message["subtype"]
                    .as_str()
                    .is_some_and(|subtype| subtype != "success");
            let end = if failed {
                let reason = message["result"]
                    .as_str()
                    .filter(|result| !result.trim().is_empty())
                    .or_else(|| message["subtype"].as_str())
                    .unwrap_or("unknown error");
                TurnEnd::Failed {
                    reason: reason.to_owned(),
                    aborted: message["terminal_reason"] == "aborted_streaming",
                }
            } else {
                TurnEnd::Completed(message["result"].as_str().map(str::to_owned))
            };
            Translated::Turn(end, spent(&message))
        }
        _ => Translated::Nothing,
    }
}

/// The content blocks of an `assistant` or `user` message.
fn content_blocks(message: &Value) -> impl Iterator<Item = &Value> {
    message["message"]["content"]
        .as_array()
        .into_iter()
        .flatten()
}

/// The text lines and the tool activity of an `assistant` message, in block
/// order. A block that is not well formed reports nothing.
fn assistant_blocks(message: &Value) -> Vec<Block> {
    let mut blocks = Vec::new();
    for block in content_blocks(message) {
        match block["type"].as_str() {
            Some("text") => {
                let text = block["text"].as_str().unwrap_or_default();
                blocks.extend(text.lines().map(|line| Block::Text(line.to_owned())));
            }
            Some("tool_use") => blocks.extend(tool_use(block).map(Block::Activity)),
            // Only text the CLI really gave: the thinking of a model whose reasoning
            // is not shared arrives empty.
            Some("thinking") => {
                let text = block["thinking"].as_str().unwrap_or_default().trim();
                if !text.is_empty() {
                    blocks.push(Block::Activity(RuntimeActivity::Reasoning {
                        text: text.to_owned(),
                    }));
                }
            }
            _ => {}
        }
    }
    blocks
}

/// What a tool call acts on, as its input says: a file, a pattern, a URL or a
/// query. A shell command is the `ToolKind`'s own, and other tools' inputs have
/// no known shape.
fn tool_target(name: &str, input: &Value) -> Option<String> {
    let field = match name {
        "Read" | "Edit" | "MultiEdit" | "Write" => "file_path",
        "NotebookRead" | "NotebookEdit" => "notebook_path",
        "LS" => "path",
        "Grep" | "Glob" => "pattern",
        "WebFetch" => "url",
        "WebSearch" => "query",
        "Task" => "description",
        _ => return None,
    };
    input[field].as_str().map(str::to_owned)
}

/// The text a `tool_result` carries: a string, or a list of text blocks.
fn result_text(content: &Value) -> Option<String> {
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    (!text.trim().is_empty()).then_some(text)
}

/// What a `tool_use` block started: the plan for `TodoWrite`, else a tool call.
fn tool_use(block: &Value) -> Option<RuntimeActivity> {
    let name = block["name"].as_str()?;
    if name == "TodoWrite" {
        return plan_steps(&block["input"]["todos"])
            .map(|steps| RuntimeActivity::PlanUpdated { steps });
    }
    let input = &block["input"];
    let tool = match name {
        "Read" | "NotebookRead" | "LS" => ToolKind::Read,
        "Grep" | "Glob" => ToolKind::Search,
        "WebFetch" | "WebSearch" => ToolKind::Fetch,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => ToolKind::Edit,
        "Bash" | "PowerShell" => ToolKind::Execute {
            command: input["command"].as_str().map(str::to_owned),
        },
        "ExitPlanMode" => ToolKind::Plan,
        // Reading or ending a background command's output is not new work.
        "BashOutput" | "KillShell" | "KillBash" => return None,
        _ => ToolKind::Other,
    };
    Some(RuntimeActivity::ToolStarted {
        call_id: block["id"].as_str()?.to_owned(),
        tool,
        detail: ToolDetail {
            name: Some(name.to_owned()),
            target: tool_target(name, input),
        },
    })
}

/// The steps of a `TodoWrite` list. `None` when it is not a list or any step
/// has a status this adapter does not know: a plan is reported whole or not at
/// all.
fn plan_steps(todos: &Value) -> Option<Vec<PlanStepStatus>> {
    todos
        .as_array()?
        .iter()
        .map(|todo| match todo["status"].as_str()? {
            "pending" => Some(PlanStepStatus::Pending),
            "in_progress" => Some(PlanStepStatus::InProgress),
            "completed" => Some(PlanStepStatus::Completed),
            _ => None,
        })
        .collect()
}

/// The end of each tool call a `user` message carries the result of; the
/// CLI's `is_error` says whether it failed.
fn tool_results(message: &Value) -> Vec<Block> {
    content_blocks(message)
        .filter(|block| block["type"] == "tool_result")
        .filter_map(|block| {
            Some(Block::Activity(RuntimeActivity::ToolFinished {
                call_id: block["tool_use_id"].as_str()?.to_owned(),
                succeeded: block["is_error"] != true,
                output: result_text(&block["content"]),
            }))
        })
        .collect()
}

/// Startup progress of a session.
#[derive(Debug, Clone)]
enum Readiness {
    Waiting,
    Ready,
    Refused(String),
    Exited(ProcessExit),
}

/// The turns of a session, to tell an interrupted one from a failed one.
#[derive(Debug, Default)]
struct Turns {
    /// Inputs sent whose turn has not ended.
    running: usize,
    /// An interrupt was sent while a turn ran: the next failure is its doing.
    interrupted: bool,
}

/// The control requests Cortex sent (interrupts, model switches) and the
/// answers the CLI gave.
#[derive(Debug, Default)]
struct Requests {
    /// Requests sent so far; numbers the next one.
    issued: u64,
    /// Each request in flight (`None`) or answered: its payload, or the CLI's
    /// reason.
    answers: BTreeMap<String, Option<Result<Value, String>>>,
    /// The process ended: no answer will come.
    ended: bool,
}

/// Reads the session's process output, on Process Manager threads.
struct Protocol {
    events: Arc<dyn RuntimeEventSink>,
    readiness: Mutex<Readiness>,
    changed: Condvar,
    last_stderr: Mutex<Option<String>>,
    turns: Mutex<Turns>,
    requests: Mutex<Requests>,
    answered: Condvar,
    /// The input of each `can_use_tool` request the CLI waits on: an allow
    /// hands it back.
    asked: Mutex<BTreeMap<String, Value>>,
    /// The runtime's, shared by its sessions.
    cli_version: Arc<Mutex<Option<String>>>,
    /// What the process spent up to the last turn that said so.
    spent: Mutex<Spent>,
}

impl Protocol {
    fn new(events: Arc<dyn RuntimeEventSink>, cli_version: Arc<Mutex<Option<String>>>) -> Self {
        Self {
            events,
            readiness: Mutex::new(Readiness::Waiting),
            changed: Condvar::new(),
            last_stderr: Mutex::new(None),
            turns: Mutex::new(Turns::default()),
            requests: Mutex::new(Requests::default()),
            answered: Condvar::new(),
            asked: Mutex::default(),
            cli_version,
            spent: Mutex::default(),
        }
    }

    /// An input is about to be written: a turn will end for it.
    fn turn_started(&self) {
        lock(&self.turns).running += 1;
    }

    /// The input could not be written after all.
    fn turn_not_started(&self) {
        let mut turns = lock(&self.turns);
        turns.running = turns.running.saturating_sub(1);
    }

    /// A turn ended: reports it after its output, and what it spent just
    /// before. A failure is an interrupt's doing when the CLI says so, or
    /// when one was sent while the turn ran.
    fn turn_ended(&self, stream: OutputStream, end: TurnEnd, spent: Option<Spent>) {
        let interrupted = {
            let mut turns = lock(&self.turns);
            turns.running = turns.running.saturating_sub(1);
            mem::take(&mut turns.interrupted)
        };
        let outcome = match end {
            TurnEnd::Completed(result) => TurnOutcome::Completed { result },
            TurnEnd::Failed { reason, aborted } => {
                let cause = if aborted || interrupted {
                    TurnFailure {
                        kind: TurnFailureKind::Interrupted,
                        message: TURN_INTERRUPTED.to_owned(),
                    }
                } else {
                    TurnFailure {
                        kind: TurnFailureKind::RuntimeError,
                        message: reason,
                    }
                };
                let shown = if cause.kind == TurnFailureKind::Interrupted {
                    cause.message.clone()
                } else {
                    format!("Turn failed: {}", cause.message)
                };
                self.output(stream, shown);
                TurnOutcome::Failed { cause }
            }
        };
        if let Some(now) = spent {
            let usage = self.turn_usage(now);
            self.events.on_event(RuntimeEvent::Usage(usage));
        }
        self.events.on_event(RuntimeEvent::TurnEnded(outcome));
    }

    /// The share of the totals `now` that is the turn's own.
    fn turn_usage(&self, now: Spent) -> TurnUsage {
        let mut last = lock(&self.spent);
        let cost_shrank = now
            .cost_usd
            .zip(last.cost_usd)
            .is_some_and(|(now, last)| now < last);
        // The totals only grow in a process: smaller ones started over.
        let before = if now.input_tokens < last.input_tokens
            || now.output_tokens < last.output_tokens
            || cost_shrank
        {
            Spent::default()
        } else {
            *last
        };
        *last = now;
        TurnUsage {
            input_tokens: now.input_tokens - before.input_tokens,
            output_tokens: now.output_tokens - before.output_tokens,
            // After a turn that gave no cost, this turn's share is unknown.
            cost_usd: match (now.cost_usd, before.cost_usd) {
                (Some(now), Some(before)) => Some(now - before),
                (Some(now), None) if before == Spent::default() => Some(now),
                _ => None,
            },
        }
    }

    /// Numbers and registers a control request about to be written. `None`
    /// when the process ended.
    fn request_started(&self, prefix: &str) -> Option<String> {
        let mut requests = lock(&self.requests);
        if requests.ended {
            return None;
        }
        requests.issued += 1;
        let request_id = format!("{prefix}{}", requests.issued);
        requests.answers.insert(request_id.clone(), None);
        Some(request_id)
    }

    /// Registers an interrupt request about to be written, and notes that it
    /// is meant for the running turn, if there is one.
    fn interrupt_started(&self) -> Option<String> {
        let request_id = self.request_started(INTERRUPT_REQUEST_PREFIX)?;
        let mut turns = lock(&self.turns);
        turns.interrupted = turns.running > 0;
        Some(request_id)
    }

    fn control_answer(&self, request_id: &str, answer: Result<Value, String>) {
        let mut requests = lock(&self.requests);
        if let Some(slot) = requests.answers.get_mut(request_id) {
            *slot = Some(answer);
            self.answered.notify_all();
        }
    }

    /// Waits for the answer to `request_id`; `Err` carries why there is none
    /// or what the CLI refused with.
    fn await_answer(&self, request_id: &str, timeout: Duration) -> Result<Value, String> {
        let requests = lock(&self.requests);
        let (mut requests, _) = self
            .answered
            .wait_timeout_while(requests, timeout, |requests| {
                !requests.ended && matches!(requests.answers.get(request_id), Some(None))
            })
            .unwrap_or_else(PoisonError::into_inner);
        let answer = requests.answers.remove(request_id).flatten();
        let ended = requests.ended;
        drop(requests);
        answer.unwrap_or_else(|| {
            Err(if ended {
                "the session ended".to_owned()
            } else {
                format!("no answer within {} s", timeout.as_secs())
            })
        })
    }

    /// A refused or lost interrupt is not the reason of the failure of a
    /// later turn.
    fn await_interrupt(&self, request_id: &str, timeout: Duration) -> Result<(), String> {
        let answer = self.await_answer(request_id, timeout).map(drop);
        if answer.is_err() {
            lock(&self.turns).interrupted = false;
        }
        answer
    }

    /// A control request that could not be written.
    fn request_not_sent(&self, request_id: &str) {
        lock(&self.requests).answers.remove(request_id);
    }

    /// An interrupt request that could not be written.
    fn interrupt_not_sent(&self, request_id: &str) {
        self.request_not_sent(request_id);
        lock(&self.turns).interrupted = false;
    }

    /// Records the outcome of the startup unless one is already known.
    fn settle(&self, outcome: Readiness) {
        let mut readiness = lock(&self.readiness);
        if matches!(*readiness, Readiness::Waiting) {
            *readiness = outcome;
            self.changed.notify_all();
        }
    }

    fn output(&self, stream: OutputStream, text: String) {
        self.events.on_event(RuntimeEvent::Output { stream, text });
    }

    /// Why the process ended before it was ready, with its last stderr line.
    fn exit_reason(&self, exit: &ProcessExit) -> String {
        let code = exit
            .exit_code
            .map_or_else(|| "unknown".to_owned(), |code| code.to_string());
        match lock(&self.last_stderr).as_deref() {
            Some(stderr) => {
                format!("Claude Code exited during startup (exit code {code}): {stderr}")
            }
            None => format!("Claude Code exited during startup (exit code {code})"),
        }
    }
}

impl ProcessObserver for Protocol {
    fn on_output(&self, stream: OutputStream, line: &str) {
        if stream == OutputStream::Stderr {
            if !line.trim().is_empty() {
                *lock(&self.last_stderr) = Some(line.chars().take(MAX_STDERR_CHARS).collect());
            }
            self.output(stream, line.to_owned());
            return;
        }
        match translate(line) {
            Translated::Ready => self.settle(Readiness::Ready),
            Translated::Refused(reason) => self.settle(Readiness::Refused(reason)),
            Translated::ControlAnswer { request_id, answer } => {
                self.control_answer(&request_id, answer);
            }
            Translated::PermissionAsked(request) => {
                lock(&self.asked).insert(request.request_id.clone(), request.input.clone());
                self.events
                    .on_event(RuntimeEvent::PermissionRequested(request));
            }
            Translated::PermissionCancelled(request_id) => {
                if lock(&self.asked).remove(&request_id).is_some() {
                    self.events
                        .on_event(RuntimeEvent::PermissionWithdrawn { request_id });
                }
            }
            Translated::CliVersion(version) => *lock(&self.cli_version) = Some(version),
            Translated::Content(blocks) => {
                for block in blocks {
                    match block {
                        Block::Text(text) => self.output(stream, text),
                        Block::Activity(activity) => {
                            self.events.on_event(RuntimeEvent::Activity(activity));
                        }
                    }
                }
            }
            Translated::Turn(end, spent) => self.turn_ended(stream, end, spent),
            Translated::Nothing => {}
            Translated::Unparsed => self.output(stream, line.to_owned()),
        }
    }

    /// A structured session has no console; terminal sessions have their own
    /// observer (`cortex_domain::terminal_session`).
    fn on_terminal_output(&self, _bytes: &[u8]) {}

    fn on_exit(&self, exit: &ProcessExit) {
        self.settle(Readiness::Exited(*exit));
        lock(&self.requests).ended = true;
        self.answered.notify_all();
        lock(&self.asked).clear();
        self.events.on_event(RuntimeEvent::Exited(Some(*exit)));
    }
}

struct ClaudeCodeSession {
    process: Box<dyn ProcessHandle>,
    protocol: Arc<Protocol>,
    interrupt_timeout: Duration,
}

impl RuntimeSession for ClaudeCodeSession {
    fn process_id(&self) -> Option<ProcessId> {
        Some(self.process.process_id().clone())
    }

    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let readiness = lock(&self.protocol.readiness);
        let (readiness, _) = self
            .protocol
            .changed
            .wait_timeout_while(readiness, timeout, |readiness| {
                matches!(readiness, Readiness::Waiting)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let outcome = readiness.clone();
        drop(readiness);
        let message = match outcome {
            Readiness::Ready => return Ok(()),
            Readiness::Waiting => format!(
                "Claude Code did not answer its initialization within {} s",
                timeout.as_secs()
            ),
            Readiness::Refused(reason) => {
                format!("Claude Code refused its initialization: {reason}")
            }
            Readiness::Exited(exit) => self.protocol.exit_reason(&exit),
        };
        Err(start_failed(message, correlation_id))
    }

    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        // The CLI queues an input that arrives during a turn, so any input is
        // accepted; the turn it starts ends with its own `result`.
        self.protocol.turn_started();
        let sent = self
            .process
            .write_stdin(&json_line(&user_message(input)), correlation_id);
        if sent.is_err() {
            self.protocol.turn_not_started();
        }
        sent
    }

    /// Writes the interrupt request and waits for the CLI to accept it. The
    /// turn itself then ends with a `TurnEnded` failed as interrupted, which
    /// the observer reports as for any other `result`.
    fn interrupt(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let Some(request_id) = self.protocol.interrupt_started() else {
            return Err(interrupt_failed(
                "the session has ended".to_owned(),
                correlation_id,
            ));
        };
        let line = json_line(&interrupt_request(&request_id));
        if let Err(error) = self.process.write_stdin(&line, correlation_id) {
            self.protocol.interrupt_not_sent(&request_id);
            return Err(interrupt_failed(
                "the request could not be written".to_owned(),
                correlation_id,
            )
            .with_cause(error));
        }
        self.protocol
            .await_interrupt(&request_id, self.interrupt_timeout)
            .map_err(|reason| interrupt_failed(reason, correlation_id))
    }

    /// Writes a `set_model` control request and waits for the CLI to accept
    /// it; the CLI answers with the id it resolved the name to (verified
    /// against 2.1.310: `opus` → `claude-opus-5-5`).
    fn set_model(
        &self,
        model: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Option<String>, CortexError> {
        let Some(request_id) = self.protocol.request_started(SET_MODEL_REQUEST_PREFIX) else {
            return Err(set_model_failed(
                model,
                "the session has ended",
                correlation_id,
            ));
        };
        let line = json_line(&set_model_request(&request_id, model));
        if let Err(error) = self.process.write_stdin(&line, correlation_id) {
            self.protocol.request_not_sent(&request_id);
            return Err(set_model_failed(
                model,
                "the request could not be written",
                correlation_id,
            )
            .with_cause(error));
        }
        self.protocol
            .await_answer(&request_id, self.interrupt_timeout)
            .map(|answer| answer["model"].as_str().map(str::to_owned))
            .map_err(|reason| set_model_failed(model, &reason, correlation_id))
    }

    /// Answers the CLI's `can_use_tool` request `request_id`, once: a request
    /// the CLI withdrew, or one answered already, is refused.
    fn answer_permission(
        &self,
        request_id: &str,
        answer: &PermissionAnswer,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let Some(input) = lock(&self.protocol.asked).remove(request_id) else {
            return Err(CortexError::new(
                "runtime.permission_not_waiting",
                ErrorCategory::User,
                format!("Claude Code is not waiting for permission request {request_id}"),
                correlation_id,
            )
            .with_remediation("The request was answered or withdrawn already."));
        };
        let line = json_line(&permission_response(request_id, answer, &input));
        self.process.write_stdin(&line, correlation_id)
    }

    fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.process.stop(STOP_GRACE, correlation_id).map(Some)
    }

    fn abort(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.process.stop(ABORT_GRACE, correlation_id).map(Some)
    }
}

fn set_model_failed(model: &str, reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.set_model_failed",
        ErrorCategory::Integration,
        format!("Claude Code did not switch to model {model:?}: {reason}"),
        correlation_id,
    )
    .with_remediation("Check that Claude Code is logged in and offers that model, then retry.")
}

fn start_failed(message: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.start_failed",
        ErrorCategory::Integration,
        message,
        correlation_id,
    )
    .with_remediation(START_REMEDIATION)
}

fn interrupt_failed(reason: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.interrupt_failed",
        ErrorCategory::Integration,
        format!("Claude Code did not take the interrupt: {reason}"),
        correlation_id,
    )
    .with_remediation("The turn keeps running; try again, or stop the agent.")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
