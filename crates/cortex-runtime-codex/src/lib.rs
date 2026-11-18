//! Runtime adapter for Codex (Plan §10, §11, ADR 0009): the only place that
//! knows the `codex` executable, its flags and its JSONL protocol. The Core
//! sees an `AgentRuntime`; every process is launched and ended by the Process
//! Manager through `ProcessPort`, never by this crate.
//!
//! Protocol, verified against codex-cli 0.160.0 (ADR 0009). The runtime is
//! `ProcessStrategy::PerTurn`: Codex has no session process, each input is one
//! `codex exec` run.
//! - readiness: `codex login status` (no model call, exit code 0 when logged
//!   in), run once by `start`; its output is never forwarded, only its last line
//!   explains a failure;
//! - a turn: `codex exec --json --skip-git-repo-check --sandbox read-only --cd
//!   <project> [--model <model>] [resume <thread_id>] -`, in the Project root.
//!   The prompt is the whole stdin (the `-` argument): Codex waits for the end
//!   of stdin before it starts, so the input is written and stdin is closed
//!   (`ProcessHandle::close_stdin`). The sandbox is read-only until Cortex has
//!   its Permission System (V2): the agent reads the project but changes
//!   nothing in it. The exec flags go before `resume`;
//! - the conversation is the Codex thread: the first turn's `thread.started`
//!   gives its id, and every later turn resumes it (`resume <thread_id>`), which
//!   keeps the context even after a turn was ended by force. An id with any
//!   character but `[A-Za-z0-9-]`, or starting with `-`, is not trusted as an
//!   argument and is ignored;
//! - a turn sent in another folder (`send_in`, the worktree of an isolated
//!   Task, ADR 0027) is the same run with `--cd <folder>`, its process started
//!   there, and no `resume`: it starts a thread of its own, which never
//!   replaces the session's, so neither conversation leaks into the other;
//! - output: JSON lines on stdout. `item.completed` with an `agent_message` item
//!   is the output for the user (one `Output` per line of its `text`); with an
//!   `error` item it is a notice of the CLI, shown as `Error: <message>`;
//! - activity (ADR 0018), reported in stream order: `item.started`,
//!   `item.updated` and `item.completed` of `command_execution` (`command`,
//!   `status`, `exit_code`), `file_change` and `mcp_tool_call` (`status`),
//!   `web_search` are tool calls, each started once per turn and ended by
//!   `item.completed` when its `status` (and `exit_code`) say how; `todo_list`
//!   (`items[].completed`) is the plan. Reasoning and the other items are not
//!   needed;
//!   `turn.completed` ends a turn well, `turn.failed` (and an `error` event
//!   before it) reports a failed one, whose message may itself be a JSON error
//!   body. A stdout line that is not protocol JSON and every stderr line pass
//!   through as `Output`;
//! - the process exits about a second after `turn.completed`. A turn's process
//!   still alive 10 s after its last event is ended, so none lingers between
//!   turns;
//! - interrupt and stop end the turn's process tree: its stdin is already
//!   closed, so there is nothing cooperative left to ask;
//! - skills (ADR 0014): every turn gets the index of the Agent's active skills
//!   as Codex's developer instructions, `-c developer_instructions=<index>` (a
//!   TOML string), before `resume`: one line per skill with the path of its
//!   content, which the agent reads when the work matches. It replaces any
//!   `developer_instructions` of the user's Codex config for that run, and
//!   changes nothing else: the sandbox stays read-only.
//!
//! A turn ends when its process is gone, with one `TurnEnded`: completed (the
//! last `agent_message` is the result) if `turn.completed` was seen, interrupted
//! if `interrupt` ended it, else a runtime error if Codex reported one, else a
//! failure for the process exiting without a result. A turn cut by `stop` ends
//! as a failure (the process exited) before the single `Exited`, which
//! `stop` reports last.
//!
//! Terminal mode (ADR 0006), verified against codex-cli 0.160.0 and 0.163.0:
//! `codex --no-daemon [--model <model>] [-c developer_instructions=<index>]`
//! in the Project root, which is the CLI's own interactive interface (no
//! `exec`, no `--json`). It is one process for the whole session, unlike the
//! per-turn runs above, and the terminal is the whole interface: readiness is
//! the first byte the console prints (the sign-in screen is the CLI's own when
//! it is signed out), and the sandbox and approval prompts are the CLI's own,
//! answered by the user there. `--no-daemon` is required: without it the TUI
//! is only a client of a shared background `codex app-server` that outlives it,
//! so the agent's commands would run outside the process tree Cortex owns and
//! ends. The session itself (first byte, input, resize, stop) is the shared
//! `cortex_domain::terminal_session`.
//!
//! The executable is `codex.exe` (configured, or the first one in `PATH`). An
//! npm install only provides a `.cmd` shim, which would need a shell (Plan
//! §47.5): a configured path that is not an `.exe` is refused.
//!
//! Codex's JSONL stream carries no version, so `identity().cli_version` stays
//! `None`.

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
    AgentRuntime, HealthReport, ModelListing, ModelOptions, ModelSupport, ORCHESTRATOR_ROLE,
    ProcessStrategy, RUNTIME_CONTRACT_VERSION, RuntimeCapabilities, RuntimeEvent, RuntimeEventSink,
    RuntimeIdentity, RuntimeSession, RuntimeStartRequest, TurnFailure, TurnFailureKind,
    TurnOutcome, capability_missing, turn_in_progress, yolo_requested,
};
use cortex_domain::setup::{
    CommandOutcome, EnvironmentLocator, ExecutableLocator, InstallMethod, KnownFolder,
    RuntimeSetup, SignIn, SignInProbe, find_in_dirs, in_known_folder,
};
use cortex_domain::skill::{SkillRef, skill_index};
use cortex_domain::terminal_session::{TerminalCli, start_terminal_session};
use cortex_domain::work::{PlanStepStatus, RuntimeActivity, ToolDetail, ToolKind};
use serde_json::Value;

pub const RUNTIME_ID: &str = "codex";
const EXECUTABLE: &str = "codex.exe";
/// What an npm install puts in `PATH` instead.
const NPM_SHIM: &str = "codex.cmd";
/// Where the CLI installs itself, checked after `PATH`: the official
/// standalone installer's `bin` (which it adds to the user's `PATH`) and a
/// winget portable install's links folder.
const KNOWN_LOCATIONS: [(KnownFolder, &[&str]); 2] = [
    (
        KnownFolder::LocalAppData,
        &["Programs", "OpenAI", "Codex", "bin", EXECUTABLE],
    ),
    (
        KnownFolder::LocalAppData,
        &["Microsoft", "WinGet", "Links", EXECUTABLE],
    ),
];
/// The official install Cortex runs (ADR 0015): OpenAI's standalone
/// installer from the Codex README, per user, which checks the SHA-256 of
/// what it downloads. `CODEX_NON_INTERACTIVE` answers its prompts with no.
const INSTALLER_URL: &str = "https://chatgpt.com/codex/install.ps1";
/// Every process of this runtime has its stdin closed from the start, so there
/// is nothing cooperative to wait for: the grace only lets one that is already
/// exiting finish.
const END_GRACE: Duration = Duration::from_millis(200);
/// How long a turn's process may outlive its last protocol event.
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
const MAX_THREAD_ID_CHARS: usize = 128;
/// Tool calls of one turn whose start is remembered, to report each once. A
/// turn past it stops reporting new calls instead of repeating known ones.
const MAX_TRACKED_CALLS: usize = 1024;
/// How a terminal session names this CLI when it fails to start.
const TERMINAL_CLI: TerminalCli = TerminalCli {
    name: "Codex",
    remediation: "Run `codex` in a terminal in the project directory to check that it starts, then start the agent again.",
};
/// Keeps the TUI's server inside the process tree Cortex owns (see the module docs).
const NO_DAEMON_FLAG: &str = "--no-daemon";
const LOGIN_REMEDIATION: &str = "Run `codex login` in a terminal, then start the agent again.";
const RESTART_REMEDIATION: &str = "Start the agent again.";
const UNRESPONSIVE_REMEDIATION: &str = "Run `codex login status` in a terminal to check that Codex answers, then start the agent again.";
const PATH_REMEDIATION: &str = "Move the project to a folder whose path has only valid Unicode characters, then start the agent again.";

pub struct CodexRuntime {
    runtime_id: RuntimeId,
    executable: Option<PathBuf>,
    processes: Arc<dyn ProcessPort>,
    locator: Arc<dyn ExecutableLocator>,
    /// How long a turn's process may outlive its last event.
    exit_watchdog: Duration,
}

impl CodexRuntime {
    /// `executable` is the configured path; `None` looks `codex.exe` up in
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
            exit_watchdog: EXIT_WATCHDOG,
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
                    "The configured Codex executable {} does not exist",
                    configured.display()
                ),
                correlation_id,
            )),
            Some(configured) if !is_exe(configured) => Err(CortexError::new(
                "runtime.invalid_config",
                ErrorCategory::User,
                format!(
                    "The configured Codex executable {} is not an .exe",
                    configured.display()
                ),
                correlation_id,
            )
            .with_remediation(format!(
                "Set `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the full path of \
                 {EXECUTABLE}: a .cmd shim (npm) needs a shell, which Cortex never uses."
            ))),
            Some(configured) => Ok(configured.clone()),
            None => locate(self.locator.as_ref()).ok_or_else(|| {
                match find_in_dirs(&self.locator.search_path(), NPM_SHIM) {
                    // Installed, only not in a form Cortex runs: never
                    // "missing", so nothing installs a second copy.
                    Some(shim) => CortexError::new(
                        "runtime.unsupported_install",
                        ErrorCategory::Integration,
                        format!(
                            "Codex is installed through npm ({}); Cortex runs only {EXECUTABLE}, never a .cmd launcher",
                            shim.display()
                        ),
                        correlation_id,
                    )
                    .with_remediation(format!(
                        "Set `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the {EXECUTABLE} that install \
                         ships, or move to OpenAI's standalone installer yourself; Cortex does not install a second copy."
                    )),
                    None => not_installed(
                        format!(
                            "Codex ({EXECUTABLE}) was not found in PATH or in its usual install folders"
                        ),
                        correlation_id,
                    ),
                }
            }),
        }
    }
}

impl AgentRuntime for CodexRuntime {
    fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    fn contract_version(&self) -> u32 {
        RUNTIME_CONTRACT_VERSION
    }

    fn identity(&self) -> RuntimeIdentity {
        RuntimeIdentity {
            runtime_id: self.runtime_id.clone(),
            display_name: "Codex".to_owned(),
            adapter_version: env!("CARGO_PKG_VERSION").to_owned(),
            cli_version: None,
        }
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        // One process per turn, so no input can reach a turn that runs; the
        // turn's process ends it (interrupt) and its events arrive as items
        // complete, and it can start in another folder (`send_in`). A terminal
        // session is not per turn: it is the CLI's own TUI, one process for
        // the session.
        RuntimeCapabilities {
            interactive_terminal: true,
            interrupt: true,
            streaming: true,
            turn_completion: true,
            skills: true,
            context_handoff: true,
            workspace_isolation: true,
            process_strategy: ProcessStrategy::PerTurn,
            ..RuntimeCapabilities::default()
        }
    }

    fn models(&self) -> ModelSupport {
        ModelSupport {
            selectable: true,
            hint: Some(
                "A model name Codex accepts for your account; leave it out for Codex's default"
                    .to_owned(),
            ),
            // `codex debug models` prints the account's catalog; Codex's own picker lists the models marked "list".
            options: ModelOptions::Listed(ModelListing {
                args: &["debug", "models"],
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
                environment: &[("CODEX_NON_INTERACTIVE", "1")],
            },
            manual_install: "irm https://chatgpt.com/codex/install.ps1 | iex",
            docs_url: "https://github.com/openai/codex#readme",
            version_args: &["--version"],
            probe_environment: &[],
            sign_in: SignInProbe {
                args: &["login", "status"],
                read: read_sign_in,
            },
            sign_in_command: "codex login",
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
        // It cannot keep a session to the Cortex tools (ADR 0035), so it does
        // not host an Orchestrator, in any mode, and never as a Worker.
        if request.role == AgentRole::Orchestrator {
            return Err(capability_missing(
                RUNTIME_ID,
                ORCHESTRATOR_ROLE,
                correlation_id,
            ));
        }
        if request.interaction == InteractionMode::Terminal {
            return self.start_terminal(request, events, correlation_id);
        }
        let model_args = model_arguments(&request.config, correlation_id)?;
        let Some(cd) = request.working_dir.to_str().map(str::to_owned) else {
            return Err(start_failed(
                format!(
                    "The project directory {} is not valid Unicode, which Codex needs",
                    request.working_dir.display()
                ),
                PATH_REMEDIATION,
                correlation_id,
            ));
        };
        let executable = self.resolve_executable(correlation_id)?;
        let shared = Arc::new(Shared {
            events,
            processes: Arc::clone(&self.processes),
            launch: Launch {
                executable,
                working_dir: request.working_dir,
                cd,
                model_args,
                skill_args: skill_arguments(&request.skills),
                environment: request.environment,
                owner: ProcessOwner {
                    session_id: request.session_id,
                    agent_id: request.agent_id,
                },
            },
            exit_watchdog: self.exit_watchdog,
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            transition: Mutex::new(()),
            stopped: Mutex::new(None),
        });
        shared.start_probe(correlation_id)?;
        Ok(Box::new(CodexSession { shared }))
    }
}

impl CodexRuntime {
    /// The CLI's own interface in a console: no login check, no protocol (the
    /// TUI asks for a sign-in itself), so the session is ready when it draws.
    fn start_terminal(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let mut args = vec![NO_DAEMON_FLAG.to_owned()];
        args.extend(model_arguments(&request.config, correlation_id)?);
        args.extend(skill_arguments(&request.skills));
        // A terminal asks the person itself: YOLO starts it without the questions.
        if yolo_requested(&request.environment) {
            args.push("--dangerously-bypass-approvals-and-sandbox".to_owned());
        }
        let executable = self.resolve_executable(correlation_id)?;
        start_terminal_session(
            self.processes.as_ref(),
            TERMINAL_CLI,
            ProcessSpec {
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
            },
            request.terminal_size,
            events,
            correlation_id,
        )
    }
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
                format!("Codex does not accept the agent config entry {key:?} = {value:?}"),
                correlation_id,
            )
            .with_remediation(format!(
                "Codex agents accept only `{MODEL_KEY}` (a model name Codex accepts for your account); \
                 remove the other entries."
            )));
        }
        args.extend(["--model".to_owned(), value.trim().to_owned()]);
    }
    Ok(args)
}

/// The index of the Agent's active skills as Codex's developer instructions;
/// nothing without skills.
fn skill_arguments(skills: &[SkillRef]) -> Vec<String> {
    skill_index(skills)
        .map(|index| {
            vec![
                "-c".to_owned(),
                format!("developer_instructions={}", toml_string(&index)),
            ]
        })
        .unwrap_or_default()
}

/// `text` as a TOML basic string, which is how `-c` reads a value.
fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            control if control.is_control() => {
                quoted.push_str(&format!("\\u{:04X}", u32::from(control)));
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

fn is_exe(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
}

/// The first `codex.exe` of the search path, else of the usual install
/// folders.
fn locate(locator: &dyn ExecutableLocator) -> Option<PathBuf> {
    find_in_dirs(&locator.search_path(), EXECUTABLE).or_else(|| {
        KNOWN_LOCATIONS
            .iter()
            .filter_map(|(folder, parts)| in_known_folder(locator, *folder, parts))
            .find(|candidate| candidate.is_file())
    })
}

/// `codex login status` exits 0 when signed in; signed out, it exits 1 and
/// its last line is `Not logged in` (other failures also exit 1). The line
/// that names the method may hold a masked key: only the exit code and that
/// one fixed line are read.
/// The models Codex's picker lists (`visibility` "list") out of its catalog; a catalog that does not parse lists none.
fn read_models(outcome: &CommandOutcome) -> Vec<String> {
    let Ok(catalog) = serde_json::from_str::<Value>(&outcome.stdout) else {
        return Vec::new();
    };
    catalog["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|model| model["visibility"] == "list")
        .filter_map(|model| model["slug"].as_str().map(str::to_owned))
        .collect()
}

fn read_sign_in(outcome: &CommandOutcome) -> SignIn {
    match outcome.exit_code {
        Some(0) => SignIn::SignedIn,
        Some(1) if outcome.last_line() == Some("Not logged in") => SignIn::SignedOut,
        _ => SignIn::Unknown,
    }
}

/// A Codex thread id is a UUID; anything else is not passed to the CLI. One
/// starting with `-` would be read as a flag (`--last`), not as an id.
fn is_thread_id(id: &str) -> bool {
    id.len() <= MAX_THREAD_ID_CHARS
        && id.starts_with(|character: char| character.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
}

/// What one stdout line means to Cortex.
#[derive(Debug, PartialEq, Eq)]
enum Translated {
    /// `thread.started`: the conversation's id.
    Thread(String),
    /// An `agent_message`: text for the user.
    Message(String),
    /// An `error` item: a notice of the CLI, not the end of the turn.
    Notice(String),
    /// A tool call item, at the point of its life the event is at.
    Tool {
        call_id: String,
        tool: ToolKind,
        /// What the item says it acts on.
        detail: ToolDetail,
        /// `Some(succeeded)` once the call ended (`item.completed`) and the
        /// item says how.
        finished: Option<bool>,
        /// The output a command printed, once it ended.
        output: Option<String>,
    },
    /// A `reasoning` item with text: Codex's own summary of its thinking.
    Reasoning(String),
    /// A `todo_list` item: the plan as Codex last wrote it.
    Plan(Vec<PlanStepStatus>),
    TurnCompleted,
    /// `turn.failed`, with what Codex said.
    TurnFailed(String),
    /// An `error` event, which a `turn.failed` usually follows.
    Error(String),
    /// Not used by Cortex yet.
    Nothing,
    /// Not protocol JSON: kept as it is, so nothing is lost silently.
    Unparsed,
}

fn translate(line: &str) -> Translated {
    if line.trim().is_empty() {
        return Translated::Nothing;
    }
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Translated::Unparsed;
    };
    if !message.is_object() {
        return Translated::Unparsed;
    }
    match message["type"].as_str() {
        Some("thread.started") => message["thread_id"]
            .as_str()
            .map_or(Translated::Nothing, |id| Translated::Thread(id.to_owned())),
        Some(event @ ("item.started" | "item.updated" | "item.completed")) => {
            let item = &message["item"];
            let completed = event == "item.completed";
            match (item["type"].as_str(), item["text"].as_str()) {
                (Some("agent_message"), Some(text)) if completed => {
                    Translated::Message(text.to_owned())
                }
                (Some("error"), _) if completed => Translated::Notice(
                    item["message"]
                        .as_str()
                        .unwrap_or("unknown error")
                        .to_owned(),
                ),
                (Some("reasoning"), Some(text)) if completed && !text.trim().is_empty() => {
                    Translated::Reasoning(text.trim().to_owned())
                }
                (Some("todo_list"), _) => plan_item(item),
                _ => tool_item(item, completed),
            }
        }
        Some("turn.completed") => Translated::TurnCompleted,
        Some("turn.failed") => {
            Translated::TurnFailed(failure_message(message["error"]["message"].as_str()))
        }
        Some("error") => Translated::Error(failure_message(message["message"].as_str())),
        _ => Translated::Nothing,
    }
}

/// The steps of a `todo_list` item; a step is done only when Codex says so.
fn plan_item(item: &Value) -> Translated {
    item["items"]
        .as_array()
        .map_or(Translated::Nothing, |steps| {
            Translated::Plan(
                steps
                    .iter()
                    .map(|step| {
                        if step["completed"] == true {
                            PlanStepStatus::Completed
                        } else {
                            PlanStepStatus::Pending
                        }
                    })
                    .collect(),
            )
        })
}

/// A tool call item: a command, a file change, a web search or an MCP call.
/// Reasoning, messages and anything this adapter does not know report nothing.
fn tool_item(item: &Value, completed: bool) -> Translated {
    let mut detail = ToolDetail::default();
    let (tool, outcome) = match item["type"].as_str() {
        Some("command_execution") => (
            ToolKind::Execute {
                command: item["command"].as_str().map(str::to_owned),
            },
            command_outcome(item),
        ),
        Some("file_change") => {
            let paths: Vec<_> = item["changes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|change| change["path"].as_str())
                .collect();
            detail.target = (!paths.is_empty()).then(|| paths.join(", "));
            (ToolKind::Edit, status_outcome(item))
        }
        // A search has no status: how it ended is not said.
        Some("web_search") => {
            detail.target = item["query"].as_str().map(str::to_owned);
            (ToolKind::Fetch, None)
        }
        Some("mcp_tool_call") => {
            detail.name = match (item["server"].as_str(), item["tool"].as_str()) {
                (Some(server), Some(tool)) => Some(format!("{server}/{tool}")),
                (None, Some(tool)) => Some(tool.to_owned()),
                _ => None,
            };
            (ToolKind::Other, status_outcome(item))
        }
        _ => return Translated::Nothing,
    };
    let finished = outcome.filter(|_| completed);
    let output = finished
        .and(item["aggregated_output"].as_str())
        .filter(|output| !output.trim().is_empty())
        .map(str::to_owned);
    item["id"]
        .as_str()
        .map_or(Translated::Nothing, |call_id| Translated::Tool {
            call_id: call_id.to_owned(),
            tool,
            detail,
            finished,
            output,
        })
}

/// Whether an item ended well, by its `status`; `None` while it has not ended
/// or when the status is missing or unknown.
fn status_outcome(item: &Value) -> Option<bool> {
    match item["status"].as_str() {
        Some("completed") => Some(true),
        Some("failed") => Some(false),
        _ => None,
    }
}

/// A command ended well when its status is `completed` and its exit code 0;
/// a `completed` one with no exit code does not say. A `declined` one never
/// ran, so it says nothing either: its end is not a result.
fn command_outcome(item: &Value) -> Option<bool> {
    match item["status"].as_str() {
        Some("completed") => item["exit_code"].as_i64().map(|code| code == 0),
        Some("failed") => Some(false),
        _ => None,
    }
}

/// What Codex said about a failure: its message is often the JSON body of the
/// API's error, whose own message is the readable part.
fn failure_message(raw: Option<&str>) -> String {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return "unknown error".to_owned();
    };
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|body| {
            body["error"]["message"]
                .as_str()
                .or_else(|| body["message"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| raw.to_owned())
}

fn clip(line: &str) -> String {
    line.chars().take(MAX_LINE_CHARS).collect()
}

/// `text` as lines for the user, `prefix` before the first.
fn prefixed_lines(prefix: &str, text: &str) -> Vec<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    match lines.first_mut() {
        Some(first) => first.insert_str(0, prefix),
        None => lines.push(prefix.trim_end().to_owned()),
    }
    lines
}

/// What a session launches its processes with.
struct Launch {
    executable: PathBuf,
    working_dir: PathBuf,
    /// `working_dir` as the argument of `--cd`.
    cd: String,
    model_args: Vec<String>,
    /// The Agent's active skills, the same for every turn.
    skill_args: Vec<String>,
    environment: Vec<EnvVar>,
    owner: ProcessOwner,
}

impl Launch {
    /// A process of the session, in `working_dir` (an isolated turn's
    /// folder) or in the session's own.
    fn spec(&self, args: Vec<String>, working_dir: Option<&Path>) -> ProcessSpec {
        ProcessSpec {
            executable: self.executable.clone(),
            args,
            working_dir: working_dir.map_or_else(|| self.working_dir.clone(), Path::to_path_buf),
            environment: self.environment.clone(),
            owner: self.owner.clone(),
            options: Default::default(),
            io: ProcessIo::Pipes,
        }
    }

    fn probe_arguments() -> Vec<String> {
        ["login", "status"].map(str::to_owned).to_vec()
    }

    /// One turn: the exec flags, `--cd` the turn's folder (`cd`, else the
    /// session's), then `resume <thread>` when the conversation already has a
    /// thread, and the prompt from stdin.
    fn turn_arguments(&self, cd: Option<&str>, thread_id: Option<&str>) -> Vec<String> {
        let mut args: Vec<String> = [
            "exec",
            "--json",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--cd",
        ]
        .map(str::to_owned)
        .to_vec();
        args.push(cd.unwrap_or(&self.cd).to_owned());
        args.extend(self.model_args.iter().cloned());
        args.extend(self.skill_args.iter().cloned());
        if let Some(thread_id) = thread_id {
            args.extend(["resume".to_owned(), thread_id.to_owned()]);
        }
        args.push("-".to_owned());
        args
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunKind {
    /// The readiness check, `codex login status`.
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
    /// The last non-empty line that explains a failure: any stream of the
    /// probe, stderr of a turn.
    last_line: Option<String>,
    /// The last `agent_message`: the turn's result.
    last_message: Option<String>,
    completed: bool,
    /// What `turn.failed` said.
    failed: Option<String>,
    /// What an `error` event said.
    error: Option<String>,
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
    /// A turn in another folder (`send_in`): its thread is its own, never the
    /// session's conversation.
    isolated: bool,
}

impl Run {
    fn new(id: u64, kind: RunKind, correlation_id: &CorrelationId) -> Self {
        Self {
            id,
            kind,
            correlation_id: correlation_id.clone(),
            process: None,
            last_line: None,
            last_message: None,
            completed: false,
            failed: None,
            error: None,
            started_calls: HashSet::new(),
            watched: false,
            interrupted: false,
            stopped: false,
            silent: false,
            isolated: false,
        }
    }

    fn handle(&self) -> Option<Arc<dyn ProcessHandle>> {
        self.process.as_ref().map(|(_, handle)| Arc::clone(handle))
    }

    /// Codex said how the turn ended; only its process is left to end.
    fn finished(&self) -> bool {
        self.completed || self.failed.is_some()
    }

    /// What a tool call item reports: its start the first time the call is
    /// seen (`item.started`, `item.updated` or `item.completed`, whichever
    /// comes first), then its end if the item says it ended.
    fn tool_activity(
        &mut self,
        call_id: String,
        tool: ToolKind,
        detail: ToolDetail,
        finished: Option<bool>,
        output: Option<String>,
    ) -> Vec<RuntimeActivity> {
        let mut activities = Vec::new();
        let known = self.started_calls.contains(&call_id);
        if !known {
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
    /// The Codex thread of the conversation, once a turn has told it.
    thread_id: Option<String>,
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
        working_dir: Option<&Path>,
        correlation_id: &CorrelationId,
    ) -> Result<(u64, Arc<dyn ProcessHandle>), CortexError> {
        let (run_id, args) = {
            let mut state = lock(&self.state);
            state.runs += 1;
            let run_id = state.runs;
            let args = args(&state);
            let mut run = Run::new(run_id, kind, correlation_id);
            run.isolated = working_dir.is_some();
            state.run = Some(run);
            (run_id, args)
        };
        let observer = Arc::new(RunObserver {
            shared: Arc::clone(self),
            run_id,
            kind,
        });
        match self.processes.spawn(
            self.launch.spec(args, working_dir),
            observer,
            correlation_id,
        ) {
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
            None,
            correlation_id,
        )?;
        // It reads no input: a stdin that is never closed could keep it waiting.
        let _ = handle.close_stdin(correlation_id);
        Ok(())
    }

    /// A line of the probe: only the last one is kept, for the failure.
    fn probe_line(&self, run_id: u64, line: &str) {
        if !line.trim().is_empty() {
            self.update_run(run_id, |run| run.last_line = Some(clip(line)));
        }
    }

    /// The probe is gone: the session is ready, or says why it is not.
    fn probe_exit(&self, run_id: u64, exit: &ProcessExit) {
        let mut state = lock(&self.state);
        let Some(run) = state.run.take_if(|run| run.id == run_id) else {
            return;
        };
        state.readiness = if exit.exit_code == Some(0) {
            Readiness::Ready
        } else if run.stopped {
            Readiness::Failed(
                "Codex was stopped before it was ready".to_owned(),
                RESTART_REMEDIATION,
            )
        } else {
            let code = exit_code_text(exit);
            Readiness::Failed(
                match &run.last_line {
                    Some(line) => format!(
                        "Codex is not ready (`codex login status` ended with {code}): {line}"
                    ),
                    None => format!("Codex is not ready (`codex login status` ended with {code})"),
                },
                LOGIN_REMEDIATION,
            )
        };
        state.reported = run_id;
        drop(state);
        self.changed.notify_all();
    }

    /// A line of a turn's process.
    fn turn_line(self: &Arc<Self>, run_id: u64, stream: OutputStream, line: &str) {
        if stream == OutputStream::Stderr {
            if !line.trim().is_empty() {
                self.update_run(run_id, |run| run.last_line = Some(clip(line)));
            }
            self.output(stream, line.to_owned());
            return;
        }
        let mut outputs = Vec::new();
        let mut activities = Vec::new();
        let mut watch = false;
        {
            let mut state = lock(&self.state);
            let State { run, thread_id, .. } = &mut *state;
            let Some(run) = run.as_mut().filter(|run| run.id == run_id) else {
                return;
            };
            match translate(line) {
                Translated::Thread(id) => {
                    if is_thread_id(&id) && !run.isolated {
                        *thread_id = Some(id);
                    }
                }
                Translated::Message(text) => {
                    outputs = text.lines().map(str::to_owned).collect();
                    run.last_message = Some(text);
                }
                Translated::Notice(message) => outputs = prefixed_lines("Error: ", &message),
                Translated::Tool {
                    call_id,
                    tool,
                    detail,
                    finished,
                    output,
                } => activities = run.tool_activity(call_id, tool, detail, finished, output),
                Translated::Reasoning(text) => {
                    activities.push(RuntimeActivity::Reasoning { text });
                }
                Translated::Plan(steps) => {
                    activities.push(RuntimeActivity::PlanUpdated { steps });
                }
                Translated::TurnCompleted => {
                    run.completed = true;
                    watch = true;
                }
                Translated::TurnFailed(message) => {
                    run.failed = Some(message);
                    watch = true;
                }
                Translated::Error(message) => {
                    run.error.get_or_insert(message);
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

    /// Ends the turn's process if it is still alive well after Codex said the
    /// turn is over, so none lingers between turns. On a thread of its own:
    /// the observer may not stop the process it reports.
    fn arm_watchdog(self: &Arc<Self>, run_id: u64) {
        let shared = Arc::clone(self);
        // A thread that cannot start leaves the process to exit by itself.
        let _ = thread::Builder::new()
            .name("codex-turn-watchdog".to_owned())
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

    /// A turn's process is gone: reports the turn's end, after its output.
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
    if run.completed {
        TurnOutcome::Completed {
            result: run.last_message.clone(),
        }
    } else if run.interrupted {
        failed(TurnFailureKind::Interrupted, TURN_INTERRUPTED.to_owned())
    } else if run.stopped {
        failed(TurnFailureKind::ProcessExited, TURN_STOPPED.to_owned())
    } else if let Some(message) = run.failed.as_ref().or(run.error.as_ref()) {
        failed(TurnFailureKind::RuntimeError, message.clone())
    } else {
        let code = exit_code_text(exit);
        failed(
            TurnFailureKind::ProcessExited,
            match &run.last_line {
                Some(line) => {
                    format!("Codex exited before finishing the turn ({code}): {line}")
                }
                None => format!("Codex exited before finishing the turn ({code})"),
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
            RunKind::Probe => self.shared.probe_line(self.run_id, line),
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

struct CodexSession {
    shared: Arc<Shared>,
}

impl RuntimeSession for CodexSession {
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
                ("Codex was stopped".to_owned(), RESTART_REMEDIATION)
            }
            Readiness::Ready => return Ok(()),
            Readiness::Waiting => (
                format!(
                    "Codex did not answer `codex login status` within {} s",
                    timeout.as_secs()
                ),
                UNRESPONSIVE_REMEDIATION,
            ),
            Readiness::Failed(reason, remediation) => (reason.clone(), *remediation),
        };
        drop(state);
        Err(start_failed(message, remediation, correlation_id))
    }

    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.turn(input, None, correlation_id)
    }

    /// A turn whose process starts in `working_dir`, `--cd` there, on a
    /// thread of its own: the session's conversation, which started in the
    /// project folder, is neither resumed nor replaced (ADR 0027).
    fn send_in(
        &self,
        input: &str,
        working_dir: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.turn(input, Some(working_dir), correlation_id)
    }

    /// Ends the turn's process tree; the turn then ends with a `TurnEnded`
    /// failed as interrupted, which the observer reports as for any other exit.
    /// Codex has said how the turn ended once it sent `turn.completed` or
    /// `turn.failed`: only its process is left, and it is not interrupted.
    fn interrupt(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.end_turn(correlation_id)
    }

    /// Ends the process that runs, if any (the readiness check, or a turn's,
    /// which then ends as a failure), refuses new turns and reports the end of
    /// the session once, last.
    fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.end_session(correlation_id)
    }
}

impl CodexSession {
    /// Starts one turn, in `working_dir` when it is given.
    fn turn(
        &self,
        input: &str,
        working_dir: Option<&Path>,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let cd = match working_dir.map(Path::to_str) {
            None => None,
            Some(Some(cd)) => Some(cd.to_owned()),
            Some(None) => {
                return Err(send_failed(
                    "the turn's folder is not a path Codex can be given",
                    correlation_id,
                ));
            }
        };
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
                        return Err(send_failed("Codex is not ready yet", correlation_id));
                    }
                    Readiness::Failed(..) => {
                        return Err(send_failed("Codex did not start", correlation_id));
                    }
                }
                if state.run.is_some() || state.reported < state.runs {
                    return Err(turn_in_progress(correlation_id));
                }
            }
            shared.spawn_run(
                RunKind::Turn,
                |state| match &cd {
                    // An isolated turn starts a thread of its own.
                    Some(cd) => shared.launch.turn_arguments(Some(cd), None),
                    None => shared
                        .launch
                        .turn_arguments(None, state.thread_id.as_deref()),
                },
                working_dir,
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
        Err(
            send_failed("the input could not be written to Codex", correlation_id)
                .with_cause(error),
        )
    }

    /// `interrupt`.
    fn end_turn(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let shared = &self.shared;
        let handle = {
            let _transition = lock(&shared.transition);
            let mut state = lock(&shared.state);
            if state.stopping {
                return Err(interrupt_failed("the session has ended", correlation_id));
            }
            match state.run.as_mut() {
                Some(run) if run.kind == RunKind::Turn && !run.finished() && !run.interrupted => {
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

    /// `stop`.
    fn end_session(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<Option<ProcessExit>, CortexError> {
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

impl Drop for CodexSession {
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
        "Install Codex, or set `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the \
         full path of {EXECUTABLE}."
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
        format!("Codex did not take the input: {reason}"),
        correlation_id,
    )
    .with_remediation("Stop the agent and start it again.")
}

fn interrupt_failed(reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.interrupt_failed",
        ErrorCategory::Integration,
        format!("Codex did not take the interrupt: {reason}"),
        correlation_id,
    )
    .with_remediation("The turn keeps running; try again, or stop the agent.")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
