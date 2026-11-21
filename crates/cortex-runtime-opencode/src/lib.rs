//! Runtime adapter for OpenCode (Plan §10, §11; ADR 0009): the only place that
//! knows the `opencode` executable, its flags and the Agent Client Protocol
//! (ACP) it speaks. The Core sees an `AgentRuntime`; the process is launched and
//! ended by the Process Manager through `ProcessPort`, never by this crate.
//!
//! Protocol, verified against OpenCode 1.18.33:
//! - one long-lived process per session: `opencode acp --cwd <project root>`,
//!   in the Project root. ACP is JSON-RPC 2.0, one JSON object per line on
//!   stdin and stdout;
//! - readiness: `initialize` (protocol version 1, no client capability; answered
//!   in about a second without calling a model, with `agentInfo.version`), then
//!   `session/new` (`cwd`, no MCP server), then, if the Agent config chooses a
//!   model, `session/set_config_option` with `configId: "model"` (an unknown
//!   model is refused with `-32602`);
//! - input: `session/prompt` with one text block. The prompt is a turn: its
//!   response ends it, with a `stopReason` (`end_turn`, `cancelled`,
//!   `max_tokens`, ...) or a JSON-RPC error. Only one prompt runs at a time;
//! - output: `session/update` notifications. `agent_message_chunk` carries
//!   fragments of the answer (not lines), which are the output for the user;
//!   thoughts, usage and the rest are not needed yet;
//! - activity (ADR 0018), reported in stream order: `tool_call` (`toolCallId`,
//!   `kind`, `status`, and `rawInput.command` of an `execute`),
//!   `tool_call_update` (`status` `completed` or `failed` ends the call) and
//!   `plan` (`entries[].status`) updates of the opened session. OpenCode 2
//!   sends the input of a call with its `in_progress` update, after the
//!   `tool_call` (verified in its binary): the command of a call is known only
//!   when the `tool_call` had it;
//! - interrupt: the `session/cancel` notification makes the pending prompt
//!   answer `cancelled` within milliseconds, and the session takes the next
//!   prompt;
//! - permissions: by default the build mode edits files without asking, so the
//!   process gets `OPENCODE_PERMISSION` (an adapter variable) making edits,
//!   commands and web fetches ask, and every `session/request_permission` the
//!   CLI sends is answered with its reject option, and then reported as a
//!   denied permission: until Cortex has its Permission System (V2), anything
//!   that would need approval is denied. Any
//!   other request of the CLI to the client (`fs/*`, `terminal/*`) is refused as
//!   not supported;
//! - stop: closing stdin makes it exit with code 0;
//! - skills (ADR 0014): the content files of the Agent's active skills are
//!   given to the CLI as `instructions` in its config, through
//!   `OPENCODE_CONFIG_CONTENT` (an adapter variable): paths, never a copy, which
//!   OpenCode reads into its instructions itself. A value of that variable in
//!   Cortex's own environment is kept, with the paths added to its
//!   `instructions` (one that is not a JSON object is left alone and gets no
//!   skills); nothing else is added, so no permission changes.
//!
//! OpenCode 2 (npm package `@opencode/cli`), verified against 2.0.31, answers
//! the same handshake, prompt and cancellation, with two differences: its
//! `acp` refuses `--cwd` (the process already runs in the Project root, and
//! `session/new` names it), and it ignores `OPENCODE_PERMISSION`, so the same
//! rules go into `OPENCODE_CONFIG_CONTENT` under `permission`, which it reads
//! as edits, commands and web fetches that ask: an edit was then asked over
//! ACP, rejected, and nothing was written. A config that cannot carry them
//! stops the start. After a rejection it ends the turn itself as `cancelled`. Which of the two a launch is prepared for comes from
//! where the executable is (OpenCode 2 is recognised in its npm layout only),
//! and a handshake that reports the other one is refused: its permission
//! rules would not have been read.
//!
//! Terminal mode (ADR 0006), verified against OpenCode 1.19.4 and 2.1.3: the
//! CLI's own TUI, `opencode` without `acp`, in the Project root, in a
//! pseudoconsole. No ACP and no structured channel: the terminal is the whole
//! interface, readiness is the first byte the console prints, and the session
//! itself (input, resize, stop) is the shared
//! `cortex_domain::terminal_session`. What differs by generation:
//! - OpenCode 1: `--model <model>` when the Agent has one; the permission rules
//!   in `OPENCODE_PERMISSION` and the skills in `OPENCODE_CONFIG_CONTENT`, as in
//!   the structured launch;
//! - OpenCode 2: `--standalone`, which keeps its server inside the TUI's
//!   process tree (without it the TUI only attaches to a background
//!   `opencode serve --service` that outlives it, so the agent's work would run
//!   outside the tree Cortex owns and ends); it has no `--model`, so the model,
//!   the permission rules and the skills all go in `OPENCODE_CONFIG_CONTENT`.
//!
//! The rules make edits, commands and web fetches ask: in the structured
//! launch the adapter rejects every ask, here the user answers it in the
//! terminal. OpenCode's own default would edit files without asking.
//!
//! Executable: a configured path, else `opencode.exe` in `PATH`, else the
//! native binary of an npm global install, which only puts a `opencode.cmd`
//! shim in `PATH` (a `.cmd` needs a shell, Plan §47.5, so it is never run): the
//! `node_modules\opencode-ai\bin\opencode.exe` next to that shim, or OpenCode
//! 2's `node_modules\@opencode\cli\bin\opencode.exe`.

mod usage;

pub use usage::OpenCodeUsage;

use std::collections::{BTreeMap, HashMap};
use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use cortex_domain::agent::{AgentConfig, AgentRole, InteractionMode};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, ProcessId, RuntimeId};
use cortex_domain::ports::{ProcessHandle, ProcessObserver, ProcessPort};
use cortex_domain::process::{
    EnvVar, OutputStream, ProcessExit, ProcessIo, ProcessOwner, ProcessSpec,
};
use cortex_domain::runtime::{
    ABORT_GRACE, AgentRuntime, HealthReport, ModelListing, ModelOptions, ModelSupport,
    ORCHESTRATOR_ROLE, RUNTIME_CONTRACT_VERSION, RuntimeCapabilities, RuntimeEvent,
    RuntimeEventSink, RuntimeIdentity, RuntimeSession, RuntimeStartRequest, TurnFailure,
    TurnFailureKind, TurnOutcome, capability_missing, turn_in_progress, yolo_requested,
};
use cortex_domain::secret::Secret;
use cortex_domain::setup::{
    CommandOutcome, EnvironmentLocator, ExecutableLocator, InstallMethod, KnownFolder,
    RuntimeSetup, SignIn, SignInProbe, in_known_folder, strip_ansi,
};
use cortex_domain::skill::SkillRef;
use cortex_domain::terminal_session::{TerminalCli, start_terminal_session};
use cortex_domain::work::{PlanStepStatus, RuntimeActivity, ToolDetail, ToolKind};
use serde_json::{Value, json};

pub const RUNTIME_ID: &str = "opencode";
const EXECUTABLE: &str = "opencode.exe";
/// What an npm global install puts in `PATH`.
const NPM_SHIM: &str = "opencode.cmd";
/// Where that install keeps the native binary, relative to the shim.
const NPM_NATIVE: [&str; 3] = ["node_modules", "opencode-ai", "bin"];
/// Where OpenCode 2 (npm package `@opencode/cli`) keeps it. It takes over the
/// same `opencode` command and replaces OpenCode 1.
const NPM_V2_NATIVE: [&str; 4] = ["node_modules", "@opencode", "cli", "bin"];
/// The npm package Cortex installs (ADR 0015): `npm install -g opencode-ai`,
/// the method OpenCode's docs list, which this adapter was verified against.
/// OpenCode 2 is used when it is there, never installed by Cortex.
const NPM_PACKAGE: &str = "opencode-ai";
/// OpenCode exits within a second of its stdin closing.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// The only Agent config key this runtime understands.
const MODEL_KEY: &str = "model";
/// OpenCode 2's TUI with a private server, not the shared background service
/// (see the module docs).
const STANDALONE_FLAG: &str = "--standalone";
const START_REMEDIATION: &str = "Run `opencode` in a terminal in the project directory to check that it starts and can reach its model.";
/// How a terminal session names this CLI when it fails to start.
const TERMINAL_CLI: TerminalCli = TerminalCli {
    name: "OpenCode",
    remediation: START_REMEDIATION,
};
/// The ACP version the adapter speaks.
const PROTOCOL_VERSION: u64 = 1;
/// JSON-RPC "invalid params": what an unknown model is refused with.
const INVALID_PARAMS: i64 = -32602;
/// JSON-RPC "method not found".
const METHOD_NOT_FOUND: i64 = -32601;
/// Shell calls of one turn whose command the adapter keeps track of.
const MAX_EXECUTE_CALLS: usize = 256;
/// The CLI's own variable for its permission rules (its config as JSON).
const PERMISSION_VARIABLE: &str = "OPENCODE_PERMISSION";
/// Edits, commands and web fetches ask instead of running; the adapter then
/// rejects what is asked.
const PERMISSION_POLICY: &str = r#"{"edit":"ask","bash":"ask","webfetch":"ask"}"#;
/// The CLI's own variable for extra config (JSON), which carries the skills.
const CONFIG_VARIABLE: &str = "OPENCODE_CONFIG_CONTENT";
/// Characters of the last stderr line kept to explain a failed startup.
/// How much of the start of an unreadable line is searched for the `id` and
/// `method` of a request.
const TRUNCATED_HEAD_CHARS: usize = 512;
const MAX_STDERR_CHARS: usize = 300;

pub struct OpenCodeRuntime {
    runtime_id: RuntimeId,
    executable: Option<PathBuf>,
    processes: Arc<dyn ProcessPort>,
    locator: Arc<dyn ExecutableLocator>,
    /// What a session's handshake said, once one did.
    cli_version: Arc<Mutex<Option<String>>>,
}

impl OpenCodeRuntime {
    /// `executable` is the configured path; `None` looks `opencode.exe` up in
    /// `PATH` (and in an npm global install) at every start and health check,
    /// through the process environment unless `with_locator` says otherwise.
    pub fn new(processes: Arc<dyn ProcessPort>, executable: Option<PathBuf>) -> Self {
        Self {
            runtime_id: RuntimeId::try_from(RUNTIME_ID.to_owned())
                .expect("the runtime id is a valid slug"),
            executable,
            processes,
            locator: Arc::new(EnvironmentLocator),
            cli_version: Arc::new(Mutex::new(None)),
        }
    }

    /// Finds executables through `locator`: the composition root passes one
    /// that also sees the `PATH` the user has now (ADR 0015).
    pub fn with_locator(mut self, locator: Arc<dyn ExecutableLocator>) -> Self {
        self.locator = locator;
        self
    }

    fn resolve_executable(&self, correlation_id: &CorrelationId) -> Result<PathBuf, CortexError> {
        locate(self.executable.as_deref(), self.locator.as_ref()).map_err(|message| {
            CortexError::new(
                "runtime.not_installed",
                ErrorCategory::Integration,
                message,
                correlation_id,
            )
            .with_remediation(format!(
                "Install OpenCode, or set `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json \
                 to the full path of {EXECUTABLE} (with npm, it is node_modules\\opencode-ai\\bin\\{EXECUTABLE}, \
                 or node_modules\\@opencode\\cli\\bin\\{EXECUTABLE} for OpenCode 2, next to the {NPM_SHIM} shim)."
            ))
        })
    }
}

impl AgentRuntime for OpenCodeRuntime {
    fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    fn contract_version(&self) -> u32 {
        RUNTIME_CONTRACT_VERSION
    }

    fn identity(&self) -> RuntimeIdentity {
        RuntimeIdentity {
            runtime_id: self.runtime_id.clone(),
            display_name: "OpenCode".to_owned(),
            adapter_version: env!("CARGO_PKG_VERSION").to_owned(),
            cli_version: lock(&self.cli_version).clone(),
        }
    }

    /// One prompt at a time (no `interactive_input`): what a structured session
    /// can do is stream its answer, end a turn on request, and say when a
    /// turn is over. A terminal session is the CLI's own TUI instead.
    fn capabilities(&self) -> RuntimeCapabilities {
        RuntimeCapabilities {
            interactive_terminal: true,
            interrupt: true,
            streaming: true,
            turn_completion: true,
            skills: true,
            context_handoff: true,
            ..RuntimeCapabilities::default()
        }
    }

    fn models(&self) -> ModelSupport {
        ModelSupport {
            selectable: true,
            hint: Some(
                "provider/model, as listed by `opencode models`, e.g. opencode/big-pickle"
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
        // OpenCode 2 has no `providers` command. Its `auth list` is asked on a
        // private server: without `--standalone` it starts the background
        // server, which outlives the check.
        let sign_in = match locate(self.executable.as_deref(), self.locator.as_ref()) {
            Ok(executable) if Generation::of(&executable) == Generation::Two => SignInProbe {
                args: &["auth", "list", "--standalone", "--format", "json"],
                read: read_v2_sign_in,
            },
            _ => SignInProbe {
                args: &["providers", "list"],
                read: read_sign_in,
            },
        };
        Some(RuntimeSetup {
            install: InstallMethod::NpmGlobal {
                package: NPM_PACKAGE,
            },
            manual_install: "npm install -g opencode-ai",
            docs_url: "https://opencode.ai/docs/",
            version_args: &["--version"],
            probe_environment: &[("OPENCODE_DISABLE_AUTOUPDATE", "1")],
            sign_in,
            sign_in_command: "opencode auth login",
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
        let model = model_setting(&request.config, correlation_id)?;
        let executable = self.resolve_executable(correlation_id)?;
        let generation = Generation::of(&executable);
        let cwd = request.working_dir.to_string_lossy().into_owned();
        let inherited = env::var(CONFIG_VARIABLE).ok();
        let (args, environment) = match generation {
            Generation::One => (
                vec!["acp".to_owned(), "--cwd".to_owned(), cwd.clone()],
                with_skill_instructions(
                    with_permission_policy(request.environment),
                    &request.skills,
                    inherited.as_deref(),
                ),
            ),
            Generation::Two => (
                vec!["acp".to_owned()],
                with_permission_config(request.environment, &request.skills, inherited.as_deref())
                    .ok_or_else(|| {
                        CortexError::new(
                            "runtime.invalid_config",
                            ErrorCategory::User,
                            format!(
                                "{CONFIG_VARIABLE} is not a JSON object, so it cannot carry the permission rules OpenCode 2 needs"
                            ),
                            correlation_id,
                        )
                        .with_remediation(format!(
                            "Make {CONFIG_VARIABLE} in Cortex's environment a JSON object, or remove it, then restart Cortex."
                        ))
                    })?,
            ),
        };
        let protocol = Arc::new(Protocol::new(
            events,
            model,
            cwd,
            generation,
            Arc::clone(&self.cli_version),
            correlation_id.clone(),
        ));
        let process: Arc<dyn ProcessHandle> = Arc::from(self.processes.spawn(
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
            protocol.clone(),
            correlation_id,
        )?);
        protocol.attach(&process);
        let handshake = protocol.call(
            Call::Initialize,
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                },
            }),
            correlation_id,
        );
        if let Err(error) = handshake {
            // It ended before reading anything (a bad flag, for example):
            // reported like an exit during the handshake, with its reason.
            let exit = process.stop(STOP_GRACE, correlation_id)?;
            return Err(start_failed(protocol.exit_reason(&exit), correlation_id).with_cause(error));
        }
        Ok(Box::new(OpenCodeSession {
            process,
            protocol,
            exchange: Mutex::new(()),
        }))
    }
}

impl OpenCodeRuntime {
    /// The CLI's own TUI in a console (see the module docs): no handshake, so
    /// the session is ready when it draws.
    fn start_terminal(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let model = model_setting(&request.config, correlation_id)?;
        let executable = self.resolve_executable(correlation_id)?;
        let inherited = env::var(CONFIG_VARIABLE).ok();
        let (args, environment) = match Generation::of(&executable) {
            Generation::One => (
                model
                    .map(|model| vec!["--model".to_owned(), model])
                    .unwrap_or_default(),
                with_skill_instructions(
                    with_permission_policy(request.environment),
                    &request.skills,
                    inherited.as_deref(),
                ),
            ),
            Generation::Two => {
                // A terminal asks the person itself: YOLO starts it with `--auto`,
                // which allows what its config does not deny (v1 has no such flag).
                let mut flags = vec![STANDALONE_FLAG.to_owned()];
                if yolo_requested(&request.environment) {
                    flags.push("--auto".to_owned());
                }
                let environment = with_permission_config(
                    request.environment,
                    &request.skills,
                    inherited.as_deref(),
                )
                .ok_or_else(|| config_not_an_object(correlation_id))?;
                (
                    flags,
                    match model {
                        Some(model) => with_model(environment, &model),
                        None => environment,
                    },
                )
            }
        };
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

/// The config variable is not a JSON object, so the rules cannot go in it.
fn config_not_an_object(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.invalid_config",
        ErrorCategory::User,
        format!(
            "{CONFIG_VARIABLE} is not a JSON object, so it cannot carry the permission rules OpenCode 2 needs"
        ),
        correlation_id,
    )
    .with_remediation(format!(
        "Make {CONFIG_VARIABLE} in Cortex's environment a JSON object, or remove it, then restart Cortex."
    ))
}

/// `environment` with `model` as the `model` of its config (OpenCode 2's TUI
/// has no flag for it). The config is the one `with_permission_config` just
/// wrote, so it is a JSON object.
fn with_model(mut environment: Vec<EnvVar>, model: &str) -> Vec<EnvVar> {
    if let Some(var) = environment
        .iter_mut()
        .find(|var| var.name.eq_ignore_ascii_case(CONFIG_VARIABLE))
        && let Ok(Value::Object(mut config)) = serde_json::from_str::<Value>(var.value.expose())
    {
        config.insert("model".to_owned(), Value::from(model));
        var.value = Secret::new(Value::Object(config).to_string());
    }
    environment
}

/// The model the Agent's config chooses, if any; `model` is the only entry
/// the runtime understands.
fn model_setting(
    config: &AgentConfig,
    correlation_id: &CorrelationId,
) -> Result<Option<String>, CortexError> {
    let mut model = None;
    for (key, value) in config.iter() {
        if key != MODEL_KEY || value.trim().is_empty() {
            return Err(CortexError::new(
                "runtime.invalid_config",
                ErrorCategory::User,
                format!("OpenCode does not accept the agent config entry {key:?} = {value:?}"),
                correlation_id,
            )
            .with_remediation(format!(
                "OpenCode agents accept only `{MODEL_KEY}` (provider/model, as listed by `opencode models`, \
                 e.g. \"opencode/big-pickle\"); remove the other entries."
            )));
        }
        model = Some(value.trim().to_owned());
    }
    Ok(model)
}

/// The variables, plus the config `inherited` from Cortex's own environment
/// (if any) with the content files of `skills` added to its `instructions`.
/// Nothing is added without skills, when the request brings that variable
/// itself, or when the inherited value is not a JSON object: the user's own
/// config is extended, never replaced.
fn with_skill_instructions(
    mut environment: Vec<EnvVar>,
    skills: &[SkillRef],
    inherited: Option<&str>,
) -> Vec<EnvVar> {
    let taken = environment
        .iter()
        .any(|var| var.name.eq_ignore_ascii_case(CONFIG_VARIABLE));
    if skills.is_empty() || taken {
        return environment;
    }
    let Some(config) = extended_config(inherited, skills, false) else {
        return environment;
    };
    environment.push(EnvVar {
        name: CONFIG_VARIABLE.to_owned(),
        value: Secret::new(config.to_string()),
    });
    environment
}

/// OpenCode 2's variables: the request's, with the adapter's permission rules
/// in the config, since it reads no `OPENCODE_PERMISSION`. The config is the
/// request's own if it brings one (then without skills, as for OpenCode 1),
/// else the one `inherited` from Cortex's own environment, with the skills.
/// `None` when that config is not a JSON object: without the rules, nothing
/// is launched.
fn with_permission_config(
    mut environment: Vec<EnvVar>,
    skills: &[SkillRef],
    inherited: Option<&str>,
) -> Option<Vec<EnvVar>> {
    let own = environment
        .iter()
        .position(|var| var.name.eq_ignore_ascii_case(CONFIG_VARIABLE))
        .map(|at| environment.remove(at));
    let config = match &own {
        Some(var) => extended_config(Some(var.value.expose()), &[], true)?,
        None => extended_config(inherited, skills, true)?,
    };
    environment.push(EnvVar {
        name: own.map_or_else(|| CONFIG_VARIABLE.to_owned(), |var| var.name),
        value: Secret::new(config.to_string()),
    });
    Some(environment)
}

/// `base` (an OpenCode config as JSON, or none) with the content files of
/// `skills` added to its `instructions` and, with `permissions`, the adapter's
/// rules over its `permission`, as `OPENCODE_PERMISSION` would merge them.
/// `None` when `base` is not a JSON object.
fn extended_config(base: Option<&str>, skills: &[SkillRef], permissions: bool) -> Option<Value> {
    let mut config = match base.map(serde_json::from_str::<Value>) {
        None => json!({}),
        Some(Ok(config @ Value::Object(_))) => config,
        Some(_) => return None,
    };
    if !skills.is_empty() {
        let mut instructions = match config.get("instructions") {
            Some(Value::Array(existing)) => existing.clone(),
            _ => Vec::new(),
        };
        instructions.extend(
            skills
                .iter()
                .map(|skill| Value::from(skill.content_path.display().to_string())),
        );
        config["instructions"] = Value::Array(instructions);
    }
    if permissions {
        let mut permission = match config.get("permission") {
            Some(Value::Object(existing)) => existing.clone(),
            _ => serde_json::Map::new(),
        };
        if let Ok(Value::Object(policy)) = serde_json::from_str::<Value>(PERMISSION_POLICY) {
            permission.extend(policy);
        }
        config["permission"] = Value::Object(permission);
    }
    Some(config)
}

/// The OpenCode a launch is prepared for. OpenCode 2 is recognised by its npm
/// layout; any other executable is launched as OpenCode 1, which an OpenCode 2
/// refuses at once (`--cwd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Generation {
    One,
    Two,
}

impl Generation {
    fn of(executable: &Path) -> Self {
        let layout: PathBuf = NPM_V2_NATIVE.iter().collect();
        if executable
            .parent()
            .is_some_and(|dir| dir.ends_with(&layout))
        {
            Self::Two
        } else {
            Self::One
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::One => "OpenCode 1",
            Self::Two => "OpenCode 2",
        }
    }

    /// The generation a CLI version (`agentInfo.version`) belongs to, when
    /// it is one of the two.
    fn of_version(version: &str) -> Option<Self> {
        match version.split('.').next() {
            Some("1") => Some(Self::One),
            Some("2") => Some(Self::Two),
            _ => None,
        }
    }
}

/// The request's variables, unchanged, plus the adapter's permission rules
/// unless the request brings its own under that name.
fn with_permission_policy(mut environment: Vec<EnvVar>) -> Vec<EnvVar> {
    if !environment
        .iter()
        .any(|var| var.name.eq_ignore_ascii_case(PERMISSION_VARIABLE))
    {
        environment.push(EnvVar {
            name: PERMISSION_VARIABLE.to_owned(),
            value: Secret::new(PERMISSION_POLICY),
        });
    }
    environment
}

/// The executable: the configured file, or the first one `PATH` offers; the
/// error says what was looked for.
fn locate(configured: Option<&Path>, locator: &dyn ExecutableLocator) -> Result<PathBuf, String> {
    if let Some(configured) = configured {
        if !configured.is_file() {
            return Err(format!(
                "The configured OpenCode executable {} does not exist",
                configured.display()
            ));
        }
        let extension = configured.extension().and_then(OsStr::to_str);
        if extension
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
        {
            return Err(format!(
                "The configured OpenCode executable {} is a script, which needs a shell",
                configured.display()
            ));
        }
        return Ok(configured.to_owned());
    }
    find_in_path(&locator.search_path())
        .or_else(|| {
            // npm's default global prefix, when its folder is not in PATH.
            in_known_folder(locator, KnownFolder::RoamingAppData, &["npm"])
                .and_then(|npm| npm_natives(&npm).find(|candidate| candidate.is_file()))
        })
        .ok_or_else(|| {
            format!("OpenCode ({EXECUTABLE}) was not found in PATH or in npm's global folder")
        })
}

/// Where an npm global install in `prefix` keeps the native binary: OpenCode
/// 1's package first, then OpenCode 2's.
fn npm_natives(prefix: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    [NPM_NATIVE.as_slice(), NPM_V2_NATIVE.as_slice()]
        .into_iter()
        .map(move |layout| {
            layout
                .iter()
                .fold(prefix.to_path_buf(), |dir, part| dir.join(part))
                .join(EXECUTABLE)
        })
}

/// `opencode auth list --format json` (OpenCode 2) lists every stored
/// integration: model providers, but also MCP servers (ids `mcp_…`) and tools
/// such as web search, which an entry does not tell from a provider. Nothing
/// but MCP servers is no provider signed in; anything else cannot be read as
/// either. Names are not read.
fn read_v2_sign_in(outcome: &CommandOutcome) -> SignIn {
    if outcome.exit_code != Some(0) {
        return SignIn::Unknown;
    }
    match serde_json::from_str::<Value>(outcome.stdout.trim()) {
        Ok(Value::Array(integrations))
            if integrations.iter().all(|integration| {
                integration["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("mcp_"))
            }) =>
        {
            SignIn::SignedOut
        }
        _ => SignIn::Unknown,
    }
}

/// `opencode providers list` exits 0 either way and ends with `N credentials`
/// (with colour codes even in a pipe): one or more is a provider signed in,
/// none is OpenCode's free models only. Provider names are not read.
/// The names `opencode models` prints, one `provider/model` per line. Any other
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

/// The first `opencode.exe` in the search path; failing that, the native
/// binary an npm global install keeps beside its `opencode.cmd` shim.
fn find_in_path(dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .map(|dir| dir.join(EXECUTABLE))
        .find(|candidate| candidate.is_file())
        .or_else(|| {
            dirs.iter()
                .filter(|dir| dir.join(NPM_SHIM).is_file())
                .flat_map(|dir| npm_natives(dir))
                .find(|candidate| candidate.is_file())
        })
}

fn json_line(value: &Value) -> Vec<u8> {
    let mut line = value.to_string().into_bytes();
    line.push(b'\n');
    line
}

/// What the adapter is waiting for the answer to; ACP answers carry only an id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Initialize,
    NewSession,
    SetModel,
    Prompt,
}

/// The `error` of a JSON-RPC response.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RpcError {
    code: i64,
    message: String,
}

/// What one stdout line means to Cortex.
#[derive(Debug, PartialEq)]
enum Incoming {
    /// The answer to one of the adapter's requests.
    Response {
        id: u64,
        outcome: Result<Value, RpcError>,
    },
    /// A fragment of the agent's answer.
    AgentText {
        session_id: Option<String>,
        text: String,
    },
    /// What a `tool_call`, `tool_call_update` or `plan` update reported.
    /// `command` is the shell command a `tool_call_update` brought for a call
    /// announced before its input was known.
    Activity {
        session_id: Option<String>,
        activities: Vec<RuntimeActivity>,
        command: Option<(String, String)>,
    },
    /// A request of the CLI to the client, which wants an answer with `id`.
    AgentRequest {
        id: Value,
        method: String,
        params: Value,
    },
    /// Not used by Cortex yet.
    Nothing,
    /// Not protocol JSON: kept as it is, so nothing is lost silently.
    Unparsed,
}

fn parse(line: &str) -> Incoming {
    if line.trim().is_empty() {
        return Incoming::Nothing;
    }
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return truncated_request(line).unwrap_or(Incoming::Unparsed);
    };
    if !message.is_object() {
        return Incoming::Unparsed;
    }
    match (message["method"].as_str(), message.get("id")) {
        (Some("session/update"), None) => session_update(&message["params"]),
        (Some(method), Some(id)) => Incoming::AgentRequest {
            id: id.clone(),
            method: method.to_owned(),
            params: message["params"].clone(),
        },
        (Some(_), None) => Incoming::Nothing,
        (None, Some(id)) => match id.as_u64() {
            Some(id) => Incoming::Response {
                id,
                outcome: if message["error"].is_object() {
                    Err(RpcError {
                        code: message["error"]["code"].as_i64().unwrap_or_default(),
                        message: message["error"]["message"]
                            .as_str()
                            .unwrap_or("no reason given")
                            .to_owned(),
                    })
                } else {
                    Ok(message["result"].clone())
                },
            },
            None => Incoming::Nothing,
        },
        (None, None) => Incoming::Unparsed,
    }
}

/// A request of the CLI too long to be read whole (the Process Manager keeps
/// only the start of a very long line), e.g. a permission request carrying a
/// big file: its `id` and `method`, read from the start of the line, so it is
/// still answered (without its parameters, a permission is refused) and the
/// turn does not wait for an answer forever. `None` for anything else.
fn truncated_request(line: &str) -> Option<Incoming> {
    let head: String = line.chars().take(TRUNCATED_HEAD_CHARS).collect();
    if !head.trim_start().starts_with('{') {
        return None;
    }
    let method = value_after(&head, "\"method\":")?
        .strip_prefix('"')?
        .split('"')
        .next()?
        .to_owned();
    let id = value_after(&head, "\"id\":")?;
    let id = match id.strip_prefix('"') {
        Some(text) => Value::String(text.split('"').next()?.to_owned()),
        None => {
            let digits: String = id.chars().take_while(char::is_ascii_digit).collect();
            Value::from(digits.parse::<u64>().ok()?)
        }
    };
    Some(Incoming::AgentRequest {
        id,
        method,
        params: Value::Null,
    })
}

/// What follows `key` in `text`, without leading spaces.
fn value_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.find(key).map(|at| text[at + key.len()..].trim_start())
}

/// A `session/update`: the activity of a tool call or of the plan, else the
/// text of an `agent_message_chunk`; every other update is nothing.
fn session_update(params: &Value) -> Incoming {
    let update = &params["update"];
    let mut command = None;
    let activities = match update["sessionUpdate"].as_str() {
        Some("tool_call") => tool_call(update),
        Some("tool_call_update") => {
            command = update["toolCallId"]
                .as_str()
                .zip(update["rawInput"]["command"].as_str())
                .map(|(call_id, command)| (call_id.to_owned(), command.to_owned()));
            tool_call_update(update)
        }
        Some("plan") => plan(update),
        _ => return agent_text(params),
    };
    if activities.is_empty() && command.is_none() {
        return Incoming::Nothing;
    }
    Incoming::Activity {
        session_id: params["sessionId"].as_str().map(str::to_owned),
        activities,
        command,
    }
}

/// A tool call: its start, and its end too when it is already reported ended.
/// `rawInput` is what the CLI had of the input by then: OpenCode announces a
/// shell call `pending` with an empty input and sends the command in a later
/// `tool_call_update`, which then reports the start again with it.
fn tool_call(update: &Value) -> Vec<RuntimeActivity> {
    let Some(call_id) = update["toolCallId"].as_str() else {
        return Vec::new();
    };
    let Some(tool) = tool_kind(update) else {
        return Vec::new();
    };
    let mut activities = vec![RuntimeActivity::ToolStarted {
        call_id: call_id.to_owned(),
        tool,
        detail: ToolDetail {
            name: update["title"].as_str().map(str::to_owned),
            target: tool_target(update),
        },
    }];
    activities.extend(tool_finished(call_id, update));
    activities
}

/// The kind of a tool call by its ACP `kind`; `None` for the agent thinking,
/// which is not a tool.
fn tool_kind(update: &Value) -> Option<ToolKind> {
    Some(match update["kind"].as_str() {
        Some("read") => ToolKind::Read,
        Some("search") => ToolKind::Search,
        Some("fetch") => ToolKind::Fetch,
        Some("edit" | "delete" | "move") => ToolKind::Edit,
        Some("execute") => ToolKind::Execute {
            command: update["rawInput"]["command"].as_str().map(str::to_owned),
        },
        Some("think") => return None,
        _ => ToolKind::Other,
    })
}

/// What a tool call acts on, as the CLI's input says (a file, a pattern, a URL,
/// a query), else the first location ACP lists. A shell command is the
/// `ToolKind`'s own.
fn tool_target(update: &Value) -> Option<String> {
    let input = &update["rawInput"];
    ["filePath", "path", "pattern", "url", "query"]
        .iter()
        .find_map(|field| input[*field].as_str())
        .or_else(|| update["locations"][0]["path"].as_str())
        .map(str::to_owned)
}

/// The text an ended tool call came back with: its `content` blocks, else its
/// `rawOutput`.
fn tool_output(update: &Value) -> Option<String> {
    let text = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["content"]["text"].as_str())
        .collect::<Vec<_>>()
        .join(
            "
",
        );
    let text = if text.trim().is_empty() {
        update["rawOutput"]["output"]
            .as_str()
            .or_else(|| update["rawOutput"].as_str())
            .unwrap_or_default()
            .to_owned()
    } else {
        text
    };
    (!text.trim().is_empty()).then_some(text)
}

/// The end of a tool call, when the update says it ended; any other status
/// (`pending`, `in_progress`) reports nothing.
fn tool_call_update(update: &Value) -> Vec<RuntimeActivity> {
    let Some(call_id) = update["toolCallId"].as_str() else {
        return Vec::new();
    };
    let mut activities = Vec::new();
    // OpenCode announces a call with an empty input and sends what it acts on in
    // an update: the start is reported again with it (once, see `on_activity`).
    // A shell command has its own way (`session_update`).
    if let Some(target) = tool_target(update)
        && let Some(tool) =
            tool_kind(update).filter(|tool| !matches!(tool, ToolKind::Execute { .. }))
    {
        activities.push(RuntimeActivity::ToolStarted {
            call_id: call_id.to_owned(),
            tool,
            detail: ToolDetail {
                name: update["title"].as_str().map(str::to_owned),
                target: Some(target),
            },
        });
    }
    activities.extend(tool_finished(call_id, update));
    activities
}

fn tool_finished(call_id: &str, update: &Value) -> Option<RuntimeActivity> {
    let succeeded = match update["status"].as_str()? {
        "completed" => true,
        "failed" => false,
        _ => return None,
    };
    Some(RuntimeActivity::ToolFinished {
        call_id: call_id.to_owned(),
        succeeded,
        output: tool_output(update),
    })
}

/// The agent's plan, whole. Nothing when it is not a list or a step has a
/// status ACP does not define.
fn plan(update: &Value) -> Vec<RuntimeActivity> {
    let steps = update["entries"].as_array().and_then(|entries| {
        entries
            .iter()
            .map(|entry| match entry["status"].as_str()? {
                "pending" => Some(PlanStepStatus::Pending),
                "in_progress" => Some(PlanStepStatus::InProgress),
                "completed" => Some(PlanStepStatus::Completed),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
    });
    steps
        .map(|steps| RuntimeActivity::PlanUpdated { steps })
        .into_iter()
        .collect()
}

/// The text of an `agent_message_chunk` update; every other update is nothing.
fn agent_text(params: &Value) -> Incoming {
    let update = &params["update"];
    match (
        update["sessionUpdate"].as_str(),
        update["content"]["type"].as_str(),
        update["content"]["text"].as_str(),
    ) {
        (Some("agent_message_chunk"), Some("text"), Some(text)) => Incoming::AgentText {
            session_id: params["sessionId"].as_str().map(str::to_owned),
            text: text.to_owned(),
        },
        _ => Incoming::Nothing,
    }
}

/// How the response to a prompt ends its turn, and the line to show for a
/// failure the CLI reported. `text` is everything the agent said in the turn.
fn turn_outcome(
    text: String,
    response: Result<Value, RpcError>,
    interrupted: bool,
) -> (Option<String>, TurnOutcome) {
    let failed = |kind, message: String| TurnOutcome::Failed {
        cause: TurnFailure { kind, message },
    };
    match response {
        Ok(result) => match result["stopReason"].as_str() {
            Some("end_turn") => (
                None,
                TurnOutcome::Completed {
                    result: (!text.is_empty()).then_some(text),
                },
            ),
            // OpenCode 2 also cancels the turn itself once a permission
            // request is rejected. Like an interrupt, that needs the user
            // (not a retry), so it is reported as one, saying who ended it.
            Some("cancelled") => (
                None,
                failed(
                    TurnFailureKind::Interrupted,
                    if interrupted {
                        "The turn was interrupted"
                    } else {
                        "OpenCode cancelled the turn itself"
                    }
                    .to_owned(),
                ),
            ),
            reason => (
                None,
                failed(
                    TurnFailureKind::RuntimeError,
                    format!("OpenCode stopped the turn: {}", reason.unwrap_or("unknown")),
                ),
            ),
        },
        Err(error) => (
            Some(format!("Turn failed: {}", error.message)),
            failed(TurnFailureKind::RuntimeError, error.message),
        ),
    }
}

/// The answer to a request of the CLI, and the line telling the user what was
/// denied. Only permission requests are served, and always by rejecting: the
/// reject-once option, else reject-always, else a cancelled outcome. After an
/// interrupt the outcome is cancelled (ACP's rule) and nothing is reported.
fn answer_request(
    id: &Value,
    method: &str,
    params: &Value,
    interrupted: bool,
) -> (Value, Option<String>) {
    if method != "session/request_permission" {
        return (
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": METHOD_NOT_FOUND, "message": "Method not supported"},
            }),
            None,
        );
    }
    let option = (!interrupted)
        .then(|| reject_option(&params["options"]))
        .flatten();
    let outcome = match option {
        Some(option_id) => json!({"outcome": "selected", "optionId": option_id}),
        None => json!({"outcome": "cancelled"}),
    };
    (
        json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}}),
        (!interrupted).then(|| denied_line(&params["toolCall"])),
    )
}

fn reject_option(options: &Value) -> Option<String> {
    let options = options.as_array()?;
    ["reject_once", "reject_always"]
        .into_iter()
        .find_map(|kind| {
            options
                .iter()
                .find(|option| option["kind"] == kind)
                .and_then(|option| option["optionId"].as_str())
                .map(str::to_owned)
        })
}

fn denied_line(tool_call: &Value) -> String {
    let kind = tool_call["kind"].as_str().filter(|kind| !kind.is_empty());
    let title = tool_call["title"]
        .as_str()
        .filter(|title| !title.is_empty());
    match (kind, title) {
        (Some(kind), Some(title)) => format!("Denied {kind}: {title}"),
        (None, Some(title)) => format!("Denied: {title}"),
        (Some(kind), None) => format!("Denied {kind}"),
        (None, None) => "Denied: a request for approval".to_owned(),
    }
}

/// Appends `fragment` to `buffer` and takes out the lines it completed,
/// without their line ends; the unfinished rest stays in `buffer`.
fn take_lines(buffer: &mut String, fragment: &str) -> Vec<String> {
    buffer.push_str(fragment);
    let mut lines = Vec::new();
    while let Some(end) = buffer.find('\n') {
        let rest = buffer.split_off(end + 1);
        buffer.pop();
        if buffer.ends_with('\r') {
            buffer.pop();
        }
        lines.push(std::mem::replace(buffer, rest));
    }
    lines
}

/// Startup progress of a session.
#[derive(Debug, Clone)]
enum Readiness {
    Waiting,
    Ready,
    /// A step of the handshake was refused, with the message to show.
    Refused(String),
    /// The CLI does not accept the configured model, with the message to show.
    UnknownModel(String),
    Exited(ProcessExit),
}

/// The prompt that is running.
struct Turn {
    request_id: u64,
    /// Everything the agent said in the turn.
    text: String,
    /// The unfinished line of it.
    line: String,
    interrupted: bool,
    /// The shell calls of the turn, and whether their command was reported.
    execute_calls: HashMap<String, bool>,
}

struct State {
    readiness: Readiness,
    next_id: u64,
    calls: BTreeMap<u64, Call>,
    session_id: Option<String>,
    turn: Option<Turn>,
    /// The process exited: nothing is written to it anymore.
    ended: bool,
    last_stderr: Option<String>,
}

/// Reads the session's process output, on Process Manager threads, and writes
/// what it asks of the client. It never holds a lock while writing or while
/// reporting an event.
struct Protocol {
    events: Arc<dyn RuntimeEventSink>,
    /// The model to select once the session exists.
    model: Option<String>,
    cwd: String,
    /// The OpenCode the launch was prepared for (arguments, permission rules).
    generation: Generation,
    cli_version: Arc<Mutex<Option<String>>>,
    /// The correlation of the start, for what the observer writes by itself.
    correlation_id: CorrelationId,
    /// The session owns the process: a weak handle, so that the observer the
    /// Process Manager holds does not keep it alive.
    process: OnceLock<Weak<dyn ProcessHandle>>,
    state: Mutex<State>,
    changed: Condvar,
}

impl Protocol {
    fn new(
        events: Arc<dyn RuntimeEventSink>,
        model: Option<String>,
        cwd: String,
        generation: Generation,
        cli_version: Arc<Mutex<Option<String>>>,
        correlation_id: CorrelationId,
    ) -> Self {
        Self {
            events,
            model,
            cwd,
            generation,
            cli_version,
            correlation_id,
            process: OnceLock::new(),
            state: Mutex::new(State {
                readiness: Readiness::Waiting,
                next_id: 1,
                calls: BTreeMap::new(),
                session_id: None,
                turn: None,
                ended: false,
                last_stderr: None,
            }),
            changed: Condvar::new(),
        }
    }

    fn attach(&self, process: &Arc<dyn ProcessHandle>) {
        let _ = self.process.set(Arc::downgrade(process));
    }

    fn write(&self, message: &Value, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let process = self.process.get().and_then(Weak::upgrade).ok_or_else(|| {
            CortexError::new(
                "runtime.send_failed",
                ErrorCategory::Integration,
                "The OpenCode process is gone",
                correlation_id,
            )
        })?;
        process.write_stdin(&json_line(message), correlation_id)
    }

    /// Sends a request whose answer `call` names.
    fn call(
        &self,
        call: Call,
        method: &str,
        params: Value,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let id = lock(&self.state).register(call);
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.write(&request, correlation_id).inspect_err(|_| {
            lock(&self.state).calls.remove(&id);
        })
    }

    /// The next step of the handshake. A failed write means the process is
    /// going away, which its exit then reports.
    fn advance(&self, call: Call, method: &str, params: Value) {
        let _ = self.call(call, method, params, &self.correlation_id);
    }

    /// Records the outcome of the startup unless one is already known.
    fn settle(&self, outcome: Readiness) {
        let mut state = lock(&self.state);
        if matches!(state.readiness, Readiness::Waiting) {
            state.readiness = outcome;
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
        match lock(&self.state).last_stderr.as_deref() {
            Some(stderr) => format!("OpenCode exited during startup (exit code {code}): {stderr}"),
            None => format!("OpenCode exited during startup (exit code {code})"),
        }
    }

    /// Registers the turn an input starts and returns its request id and the
    /// session it belongs to.
    fn begin_turn(&self, correlation_id: &CorrelationId) -> Result<(u64, String), CortexError> {
        let mut state = lock(&self.state);
        if state.ended {
            return Err(send_failed("the session has ended", correlation_id));
        }
        let session_id = match (&state.readiness, &state.session_id) {
            (Readiness::Ready, Some(session_id)) => session_id.clone(),
            _ => return Err(send_failed("the session is not ready", correlation_id)),
        };
        if state.turn.is_some() {
            return Err(turn_in_progress(correlation_id));
        }
        let id = state.register(Call::Prompt);
        state.turn = Some(Turn {
            request_id: id,
            text: String::new(),
            line: String::new(),
            interrupted: false,
            execute_calls: HashMap::new(),
        });
        Ok((id, session_id))
    }

    /// The input could not be written: there is no turn.
    fn abort_turn(&self, id: u64) {
        let mut state = lock(&self.state);
        state.calls.remove(&id);
        if state
            .turn
            .as_ref()
            .is_some_and(|turn| turn.request_id == id)
        {
            state.turn = None;
        }
    }

    /// The session to cancel in, if a prompt runs; `Ok(None)` when none does.
    fn begin_interrupt(&self) -> Result<Option<String>, &'static str> {
        let mut state = lock(&self.state);
        if state.ended {
            return Err("the session has ended");
        }
        let Some(turn) = state.turn.as_mut() else {
            return Ok(None);
        };
        turn.interrupted = true;
        Ok(state.session_id.clone())
    }

    fn on_response(&self, id: u64, outcome: Result<Value, RpcError>) {
        let call = lock(&self.state).calls.remove(&id);
        match call {
            Some(Call::Initialize) => self.initialized(outcome),
            Some(Call::NewSession) => self.session_opened(outcome),
            Some(Call::SetModel) => self.model_set(outcome),
            Some(Call::Prompt) => self.turn_finished(id, outcome),
            None => {}
        }
    }

    fn initialized(&self, outcome: Result<Value, RpcError>) {
        let result = match outcome {
            Ok(result) => result,
            Err(error) => {
                return self.settle(Readiness::Refused(format!(
                    "OpenCode refused its initialization: {}",
                    error.message
                )));
            }
        };
        if result["protocolVersion"].as_u64() != Some(PROTOCOL_VERSION) {
            return self.settle(Readiness::Refused(format!(
                "OpenCode speaks ACP version {}, not {PROTOCOL_VERSION}",
                result["protocolVersion"]
            )));
        }
        if let Some(version) = result["agentInfo"]["version"].as_str() {
            *lock(&self.cli_version) = Some(version.to_owned());
            if Generation::of_version(version).is_some_and(|reported| reported != self.generation) {
                return self.settle(Readiness::Refused(format!(
                    "OpenCode {version} was launched as {}, whose permission rules it does not read",
                    self.generation.name()
                )));
            }
        }
        self.advance(
            Call::NewSession,
            "session/new",
            json!({"cwd": self.cwd, "mcpServers": []}),
        );
    }

    fn session_opened(&self, outcome: Result<Value, RpcError>) {
        let result = match outcome {
            Ok(result) => result,
            Err(error) => {
                return self.settle(Readiness::Refused(format!(
                    "OpenCode could not open a session: {}",
                    error.message
                )));
            }
        };
        let Some(session_id) = result["sessionId"].as_str() else {
            return self.settle(Readiness::Refused(
                "OpenCode opened a session without an id".to_owned(),
            ));
        };
        lock(&self.state).session_id = Some(session_id.to_owned());
        match &self.model {
            Some(model) => self.advance(
                Call::SetModel,
                "session/set_config_option",
                json!({"sessionId": session_id, "configId": MODEL_KEY, "value": model}),
            ),
            None => self.settle(Readiness::Ready),
        }
    }

    fn model_set(&self, outcome: Result<Value, RpcError>) {
        let model = self.model.as_deref().unwrap_or_default();
        match outcome {
            Ok(_) => self.settle(Readiness::Ready),
            Err(error) if error.code == INVALID_PARAMS => {
                self.settle(Readiness::UnknownModel(format!(
                    "OpenCode does not accept the model {model:?}: {}",
                    error.message
                )));
            }
            Err(error) => self.settle(Readiness::Refused(format!(
                "OpenCode could not select the model {model:?}: {}",
                error.message
            ))),
        }
    }

    /// The prompt was answered: the turn is over. The turn is released before
    /// its end is reported, so that a subscriber may send the next input.
    fn turn_finished(&self, id: u64, outcome: Result<Value, RpcError>) {
        let turn = {
            let mut state = lock(&self.state);
            match state.turn.take() {
                Some(turn) if turn.request_id == id => turn,
                other => {
                    state.turn = other;
                    return;
                }
            }
        };
        if !turn.line.is_empty() {
            self.output(OutputStream::Stdout, turn.line);
        }
        let (failure, outcome) = turn_outcome(turn.text, outcome, turn.interrupted);
        if let Some(line) = failure {
            self.output(OutputStream::Stdout, line);
        }
        self.events.on_event(RuntimeEvent::TurnEnded(outcome));
    }

    fn on_agent_text(&self, session_id: Option<&str>, text: &str) {
        let lines = {
            let mut state = lock(&self.state);
            // Only the session the adapter opened is the user's.
            if state.session_id.as_deref() != session_id {
                return;
            }
            match state.turn.as_mut() {
                Some(turn) => {
                    turn.text.push_str(text);
                    take_lines(&mut turn.line, text)
                }
                None => text.lines().map(str::to_owned).collect(),
            }
        };
        for line in lines {
            self.output(OutputStream::Stdout, line);
        }
    }

    /// Tool calls and plans of the opened session, reported as they came. A
    /// call announced without what it acts on (a shell call without its
    /// command, a file tool without its path) is reported started again, once,
    /// when an update brings it, so the Core can tell a test run from another
    /// command and the console can name the file; nothing else is reported twice.
    fn on_activity(
        &self,
        session_id: Option<&str>,
        activities: Vec<RuntimeActivity>,
        command: Option<(String, String)>,
    ) {
        let mut reported = Vec::with_capacity(activities.len() + 1);
        {
            let mut state = lock(&self.state);
            if session_id.is_none() || state.session_id.as_deref() != session_id {
                return;
            }
            let mut calls = state.turn.as_mut().map(|turn| &mut turn.execute_calls);
            if let Some((call_id, command)) = command
                && let Some(calls) = calls.as_deref_mut()
                && calls.get(&call_id) == Some(&false)
            {
                calls.insert(call_id.clone(), true);
                reported.push(RuntimeActivity::ToolStarted {
                    call_id,
                    tool: ToolKind::Execute {
                        command: Some(command),
                    },
                    detail: ToolDetail::default(),
                });
            }
            for activity in activities {
                if let RuntimeActivity::ToolStarted {
                    call_id,
                    tool,
                    detail,
                } = &activity
                    && let Some(calls) = calls.as_deref_mut()
                {
                    let known = match tool {
                        ToolKind::Execute { command } => command.is_some(),
                        _ => detail.target.is_some(),
                    };
                    match calls.get(call_id) {
                        // Announced without what it acts on: reported again with it.
                        Some(false) if known => {
                            calls.insert(call_id.clone(), true);
                        }
                        Some(_) => continue,
                        None if calls.len() < MAX_EXECUTE_CALLS => {
                            calls.insert(call_id.clone(), known);
                        }
                        None => {}
                    }
                }
                reported.push(activity);
            }
        }
        for activity in reported {
            self.events.on_event(RuntimeEvent::Activity(activity));
        }
    }

    fn on_agent_request(&self, id: &Value, method: &str, params: &Value) {
        let interrupted = lock(&self.state)
            .turn
            .as_ref()
            .is_some_and(|turn| turn.interrupted);
        let (answer, denied) = answer_request(id, method, params, interrupted);
        let was_denied = denied.is_some();
        if let Some(line) = denied {
            self.output(OutputStream::Stdout, line);
        }
        // A failed write means the process is going away, which its exit reports.
        let _ = self.write(&answer, &self.correlation_id);
        if was_denied {
            self.events
                .on_event(RuntimeEvent::Activity(RuntimeActivity::PermissionDenied {
                    call_id: params["toolCall"]["toolCallId"].as_str().map(str::to_owned),
                }));
        }
    }
}

impl State {
    fn register(&mut self, call: Call) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.calls.insert(id, call);
        id
    }
}

impl ProcessObserver for Protocol {
    fn on_output(&self, stream: OutputStream, line: &str) {
        if stream == OutputStream::Stderr {
            if !line.trim().is_empty() {
                lock(&self.state).last_stderr = Some(line.chars().take(MAX_STDERR_CHARS).collect());
            }
            self.output(stream, line.to_owned());
            return;
        }
        match parse(line) {
            Incoming::Response { id, outcome } => self.on_response(id, outcome),
            Incoming::AgentText { session_id, text } => {
                self.on_agent_text(session_id.as_deref(), &text);
            }
            Incoming::Activity {
                session_id,
                activities,
                command,
            } => self.on_activity(session_id.as_deref(), activities, command),
            Incoming::AgentRequest { id, method, params } => {
                self.on_agent_request(&id, &method, &params);
            }
            Incoming::Nothing => {}
            Incoming::Unparsed => self.output(stream, line.to_owned()),
        }
    }

    /// A pipes-only runtime: it never has a console.
    fn on_terminal_output(&self, _bytes: &[u8]) {}

    /// The session ended. A turn that was running ends with it, without a
    /// `TurnEnded`: the end of the session says it.
    fn on_exit(&self, exit: &ProcessExit) {
        let rest = {
            let mut state = lock(&self.state);
            state.ended = true;
            state.calls.clear();
            if matches!(state.readiness, Readiness::Waiting) {
                state.readiness = Readiness::Exited(*exit);
            }
            self.changed.notify_all();
            state.turn.take().map(|turn| turn.line)
        };
        if let Some(rest) = rest.filter(|rest| !rest.is_empty()) {
            self.output(OutputStream::Stdout, rest);
        }
        self.events.on_event(RuntimeEvent::Exited(Some(*exit)));
    }
}

struct OpenCodeSession {
    process: Arc<dyn ProcessHandle>,
    protocol: Arc<Protocol>,
    /// Held while a prompt is registered and written, and while a cancel is
    /// decided and written, so the CLI reads them in the order the turn
    /// state saw them: a cancel never overtakes the prompt it cancels, nor
    /// reaches a prompt sent after the one it was meant for.
    exchange: Mutex<()>,
}

impl RuntimeSession for OpenCodeSession {
    fn process_id(&self) -> Option<ProcessId> {
        Some(self.process.process_id().clone())
    }

    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let state = lock(&self.protocol.state);
        let (state, _) = self
            .protocol
            .changed
            .wait_timeout_while(state, timeout, |state| {
                matches!(state.readiness, Readiness::Waiting)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let outcome = state.readiness.clone();
        drop(state);
        let message = match outcome {
            Readiness::Ready => return Ok(()),
            Readiness::Waiting => format!(
                "OpenCode was not ready within {} s (initialization and session)",
                timeout.as_secs()
            ),
            Readiness::Refused(message) => message,
            Readiness::UnknownModel(message) => {
                return Err(CortexError::new(
                    "runtime.invalid_config",
                    ErrorCategory::User,
                    message,
                    correlation_id,
                )
                .with_remediation(format!(
                    "Set the agent's `{MODEL_KEY}` to a model listed by `opencode models` \
                     (provider/model, e.g. \"opencode/big-pickle\")."
                )));
            }
            Readiness::Exited(exit) => self.protocol.exit_reason(&exit),
        };
        Err(start_failed(message, correlation_id))
    }

    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let _exchange = lock(&self.exchange);
        let (id, session_id) = self.protocol.begin_turn(correlation_id)?;
        let request = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [{"type": "text", "text": input}],
            },
        });
        self.protocol
            .write(&request, correlation_id)
            .inspect_err(|_| {
                self.protocol.abort_turn(id);
            })
    }

    /// Cancels the running prompt; the turn then ends with a `TurnEnded` failed
    /// as interrupted, which the observer reports from the prompt's response.
    /// The adapter answers every permission request at once, so none is left
    /// pending for the cancellation to resolve.
    fn interrupt(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let _exchange = lock(&self.exchange);
        let session_id = match self.protocol.begin_interrupt() {
            Ok(Some(session_id)) => session_id,
            Ok(None) => return Ok(()),
            Err(reason) => return Err(interrupt_failed(reason, correlation_id)),
        };
        let cancel = json!({
            "jsonrpc": "2.0",
            "method": "session/cancel",
            "params": {"sessionId": session_id},
        });
        self.protocol
            .write(&cancel, correlation_id)
            .map_err(|error| {
                interrupt_failed("the request could not be written", correlation_id)
                    .with_cause(error)
            })
    }

    fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.process.stop(STOP_GRACE, correlation_id).map(Some)
    }

    fn abort(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.process.stop(ABORT_GRACE, correlation_id).map(Some)
    }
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

fn send_failed(reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.send_failed",
        ErrorCategory::Integration,
        format!("OpenCode cannot take the input: {reason}"),
        correlation_id,
    )
    .with_remediation("Stop the agent and start it again.")
}

fn interrupt_failed(reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.interrupt_failed",
        ErrorCategory::Integration,
        format!("OpenCode did not take the interrupt: {reason}"),
        correlation_id,
    )
    .with_remediation("The turn keeps running; try again, or stop the agent.")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
